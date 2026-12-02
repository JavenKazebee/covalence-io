//! Composite connections (composition spec §6): a connection whose
//! definition is a project entity. It has an alias, state, actions and
//! `connected` like any other connection, built from other connections
//! through target params, so nothing downstream knows it's composite.
//!
//! A composite with `params` is a template; one with `template` is an
//! instance of it, with only its identity and its params' bindings
//! (composition spec §1). The app keeps an instance with its template's
//! body filled in ([`Composite::filled`]).
//!
//! Its params and state are cells (dataflow §5): params at
//! `<alias>.params.<name>`, each state leaf at `<alias>.<path>`, and
//! `connected` at `sys.connections.<id>.connected`, which `target(t)` reads
//! (plugin protocol spec §13.9). Its actions are `internal`; a `forward`
//! action's own action goes through the gate as any other.

use std::collections::{BTreeMap, BTreeSet};

use covalence_protocol::plugin::Manifest;
use covalence_protocol::state::PathSegment;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use crate::compose;
use crate::dataflow::CellDef;
use crate::flow::{Code, Problem, Report};
use crate::param::ParamDef;
use crate::select::TargetForm;
use crate::source::{Part, Ref, ScopeName, Source};
use crate::state::StatePath;

/// The entity type in the store.
pub const ENTITY: &str = "composite";

/// The plugin a composite is listed under with the connections.
pub const PLUGIN: &str = "core.composite";

/// A composite connection, a template or an instance of one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct Composite {
    pub id: String,
    pub name: String,
    /// Its state root, as a connection's: `<alias>.tally.program`.
    pub alias: String,
    pub enabled: bool,
    /// An instance's template.
    pub template: Option<String>,
    /// A template's params: `params.<name>` in its state, `connected` and
    /// actions. An instance has its template's.
    pub params: BTreeMap<String, ParamDef>,
    /// An instance's bindings of its template's params.
    pub param_bindings: BTreeMap<String, Source<Json>>,
    /// A tree of sources: its state at `<alias>.<path>` (composition spec §6.1).
    pub state: BTreeMap<String, StateNode>,
    /// Default: every target param that's bound is connected.
    pub connected: Option<Source<Json>>,
    pub actions: BTreeMap<String, CompositeAction>,
    /// Events it re-emits at its alias (composition spec §6.3).
    pub events: BTreeMap<String, CompositeEvent>,
    /// An instance's: one composite per item, each a connection (composition spec §6.4).
    pub for_each: Option<compose::ForEach>,
    /// A `forEach` instance's items now, as the app last listed them. Not stored.
    pub items: Vec<compose::Item>,
    /// One item of a `forEach` instance, as [`Composite::connections`] makes
    /// it. Not stored.
    pub item: Option<ItemOf>,
}

/// What makes a composite one item of a `forEach` instance (composition
/// spec §6.4): its ID is `<instance>[<key>]`, its alias
/// `<instance's alias>.items[<key>]`, and its state under the instance's.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemOf {
    pub instance: String,
    pub item: compose::Item,
}

/// An event a composite re-emits at its alias, `<alias>:<id>`, from events
/// its `from` picks (composition spec §6.3). `params` is in scope in `from`,
/// and `trigger` too in `filter` and `payload`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositeEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub from: crate::flow::EventSource,
    pub event: crate::flow::Names,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// Default: the source event's payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<Source<Json>>,
}

/// A node of a composite's state: a source, or more nodes by segment.
#[derive(Clone, Debug, PartialEq)]
pub enum StateNode {
    Leaf(Source<Json>),
    Branch(BTreeMap<String, StateNode>),
}

impl StateNode {
    fn from_json(json: Json) -> Result<StateNode, String> {
        match json {
            Json::Object(map) if !crate::source::looks_like_source(&Json::Object(map.clone())) => {
                let mut out = BTreeMap::new();
                for (k, v) in map {
                    let node = StateNode::from_json(v).map_err(|e| format!("{k}: {e}"))?;
                    out.insert(k, node);
                }
                Ok(StateNode::Branch(out))
            }
            other => Source::from_json(other).map(StateNode::Leaf),
        }
    }

    fn to_json(&self) -> Json {
        match self {
            StateNode::Leaf(s) => s.to_json().expect("a source encodes as JSON"),
            StateNode::Branch(map) => {
                Json::Object(map.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
            }
        }
    }

    /// Each leaf, with its path below the root.
    fn leaves<'s>(
        &'s self,
        here: &mut Vec<String>,
        out: &mut Vec<(Vec<String>, &'s Source<Json>)>,
    ) {
        match self {
            StateNode::Leaf(s) => out.push((here.clone(), s)),
            StateNode::Branch(map) => {
                for (k, v) in map {
                    here.push(k.clone());
                    v.leaves(here, out);
                    here.pop();
                }
            }
        }
    }
}

/// One of a composite's actions (composition spec §6.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositeAction {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A JSON Schema for the action's params.
    #[serde(default = "empty_object")]
    pub params: Json,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotent: Option<bool>,
    /// One action on another target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<Forward>,
    /// Run this owned flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<String>,
}

fn empty_object() -> Json {
    serde_json::json!({ "type": "object" })
}

/// A `forward` action: `params` (the composite's) and `input` (the action's
/// params) are in scope in its target and params.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Forward {
    pub target: Source<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint: Option<Json>,
    pub action: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Source<Json>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wire {
    #[serde(default)]
    id: String,
    name: String,
    alias: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    /// Listed with the connections as `core.composite`; ignored when given.
    #[serde(default, skip_serializing)]
    #[allow(dead_code)]
    plugin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    params: Map<String, Json>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    state: Map<String, Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connected: Option<Json>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    actions: BTreeMap<String, CompositeAction>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    events: BTreeMap<String, CompositeEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    for_each: Option<compose::ForEach>,
}

impl TryFrom<Wire> for Composite {
    type Error = String;

    fn try_from(w: Wire) -> Result<Self, String> {
        let instance = w.template.is_some();
        if instance {
            for (field, has) in [
                ("state", !w.state.is_empty()),
                ("connected", w.connected.is_some()),
                ("actions", !w.actions.is_empty()),
                ("events", !w.events.is_empty()),
            ] {
                if has {
                    return Err(format!(
                        "an instance takes its {field} from its template; it has only its identity and `params`"
                    ));
                }
            }
        }
        if w.for_each.is_some() && !instance {
            return Err(
                "only an instance has `forEach`: one composite per item of its template".into(),
            );
        }
        let mut params = BTreeMap::new();
        let mut param_bindings = BTreeMap::new();
        for (name, json) in w.params {
            if instance {
                let source = Source::from_json(json).map_err(|e| format!("params.{name}: {e}"))?;
                param_bindings.insert(name, source);
            } else {
                let def: ParamDef =
                    serde_json::from_value(json).map_err(|e| format!("params.{name}: {e}"))?;
                params.insert(name, def);
            }
        }
        let mut state = BTreeMap::new();
        for (k, v) in w.state {
            let node = StateNode::from_json(v).map_err(|e| format!("state.{k}: {e}"))?;
            state.insert(k, node);
        }
        let connected = w
            .connected
            .map(Source::from_json)
            .transpose()
            .map_err(|e| format!("connected: {e}"))?;
        Ok(Composite {
            id: w.id,
            name: w.name,
            alias: w.alias,
            enabled: w.enabled.unwrap_or(true),
            template: w.template,
            params,
            param_bindings,
            state,
            connected,
            actions: w.actions,
            events: w.events,
            for_each: w.for_each,
            items: Vec::new(),
            item: None,
        })
    }
}

impl From<Composite> for Wire {
    fn from(c: Composite) -> Wire {
        let instance = c.template.is_some();
        let params = if instance {
            c.param_bindings
                .iter()
                .map(|(k, s)| (k.clone(), s.to_json().expect("a source encodes as JSON")))
                .collect()
        } else {
            c.params
                .iter()
                .map(|(k, d)| {
                    (
                        k.clone(),
                        serde_json::to_value(d).expect("a param encodes as JSON"),
                    )
                })
                .collect()
        };
        Wire {
            id: c.id,
            name: c.name,
            alias: c.alias,
            enabled: (!c.enabled).then_some(false),
            plugin: None,
            template: c.template,
            params,
            state: if instance {
                Map::new()
            } else {
                c.state
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect()
            },
            connected: if instance {
                None
            } else {
                c.connected
                    .map(|s| s.to_json().expect("a source encodes as JSON"))
            },
            actions: if instance { BTreeMap::new() } else { c.actions },
            events: if instance { BTreeMap::new() } else { c.events },
            for_each: c.for_each,
        }
    }
}

impl Composite {
    pub fn parse(json: &Json) -> Result<Composite, Vec<Problem>> {
        serde_json::from_value(json.clone())
            .map_err(|e| vec![Problem::new(Vec::new(), Code::Invalid, e.to_string())])
    }

    pub fn is_instance(&self) -> bool {
        self.template.is_some()
    }

    /// A required param with no default: only used through instances.
    pub fn is_abstract(&self) -> bool {
        self.template.is_none() && self.params.values().any(ParamDef::needs_value)
    }

    /// Whether it acts as a connection: enabled, and not an abstract template.
    /// A `forEach` instance runs as its items.
    pub fn runs(&self) -> bool {
        self.enabled && !self.is_abstract()
    }

    /// A `forEach` instance, whose items are the connections.
    pub fn is_list(&self) -> bool {
        self.for_each.is_some() && self.item.is_none()
    }

    /// The connections it is: itself, or with `forEach`, one per item now
    /// (composition spec §6.4). None when it doesn't run.
    pub fn connections(&self) -> Vec<Composite> {
        if !self.runs() {
            return Vec::new();
        }
        if !self.is_list() {
            return vec![self.clone()];
        }
        self.items
            .iter()
            .map(|item| {
                let key = compose::key_text(&item.key);
                Composite {
                    id: format!("{}[{key}]", self.id),
                    alias: format!("{}.items[{key}]", self.alias),
                    for_each: None,
                    items: Vec::new(),
                    item: Some(ItemOf {
                        instance: self.id.clone(),
                        item: item.clone(),
                    }),
                    ..self.clone()
                }
            })
            .collect()
    }

    /// Where an item's state is, under its instance's: `{conn, path}`.
    pub fn at(&self) -> (String, Vec<PathSegment>) {
        let home = self.home();
        (home.conn, home.path)
    }

    /// An instance with its template's body (composition spec §2).
    pub fn filled(&self, composites: &BTreeMap<String, Composite>) -> Composite {
        match self.template.as_ref().and_then(|t| composites.get(t)) {
            Some(t) if !t.is_instance() => Composite {
                params: t.params.clone(),
                state: t.state.clone(),
                connected: t.connected.clone(),
                actions: t.actions.clone(),
                events: t.events.clone(),
                ..self.clone()
            },
            _ => self.clone(),
        }
    }

    /// Its home: its state root, or an item's `<instance>.items[<key>]`.
    pub fn home(&self) -> StatePath {
        match &self.item {
            None => StatePath::root(self.id.clone()),
            Some(i) => StatePath::root(i.instance.clone())
                .key("items")
                .child(i.item.key.clone()),
        }
    }

    /// The instance its actions and state are made inside: none for a
    /// composite that isn't an instance.
    pub fn chain(&self) -> compose::InstanceChain {
        self.template
            .iter()
            .map(|t| compose::Link {
                template: t.clone(),
                instance: self.item.as_ref().map_or(&self.id, |i| &i.instance).clone(),
                key: self.item.as_ref().map(|i| i.item.key.clone()),
            })
            .collect()
    }

    /// `params` where its sources are evaluated: `<alias>.params`.
    pub fn named(&self) -> Vec<(String, StatePath)> {
        vec![("params".to_owned(), self.home().key("params"))]
    }

    /// The prefix of its cells' IDs.
    pub fn cell_prefix(id: &str) -> String {
        format!("composite:{id}/")
    }

    /// `sys.connections.<id>`.
    pub fn sys_path(id: &str) -> StatePath {
        StatePath::new(
            "sys",
            vec![
                PathSegment::Key("connections".into()),
                PathSegment::Key(id.to_owned()),
            ],
        )
    }

    /// Its params' cells (prefix [`compose::param_prefix`]), and its state
    /// leaves' and `connected` (prefix [`Composite::cell_prefix`]). None
    /// for one that doesn't run.
    pub fn cells(&self) -> (Vec<CellDef>, Vec<CellDef>) {
        if !self.runs() || self.is_list() {
            return (Vec::new(), Vec::new());
        }
        let values = self
            .item
            .as_ref()
            .map(|i| i.item.values())
            .unwrap_or_default();
        let params = compose::param_cells(
            &compose::param_prefix(&self.id, None),
            &self.home(),
            &compose::bound(&self.params, &self.param_bindings),
            &values,
        );
        let prefix = Composite::cell_prefix(&self.id);
        let named = self.named();
        let mut leaves = Vec::new();
        for (k, node) in &self.state {
            node.leaves(&mut vec![k.clone()], &mut leaves);
        }
        let mut cells: Vec<CellDef> = leaves
            .into_iter()
            .map(|(path, source)| {
                let mut home = self.home();
                home.path
                    .extend(path.iter().map(|k| PathSegment::Key(k.clone())));
                CellDef {
                    named: named.clone(),
                    ..CellDef::new(format!("{prefix}{}", path.join(".")), home, source.clone())
                }
            })
            .collect();
        cells.push(CellDef {
            named,
            ..CellDef::new(
                format!("{prefix}connected"),
                Composite::sys_path(&self.id).key("connected"),
                self.connected_source(),
            )
        });
        (params, cells)
    }

    /// `connected`, or by default whether every target param that's bound
    /// is connected (composition spec §6.1).
    fn connected_source(&self) -> Source<Json> {
        if let Some(s) = &self.connected {
            return s.clone();
        }
        let targets: Vec<String> = self
            .params
            .iter()
            .filter(|(_, d)| d.schema.get("kind").and_then(Json::as_str) == Some("target"))
            .map(|(name, _)| {
                format!("(params.{name} === undefined || target(params.{name}).connected)")
            })
            .collect();
        if targets.is_empty() {
            Source::Literal(Json::Bool(true))
        } else {
            Source::Expr {
                expr: targets.join(" && "),
                fallback: None,
            }
        }
    }

    /// Its actions as a manifest's, so steps and the editor type them as
    /// any connection's: each `internal`.
    pub fn manifest(&self) -> Manifest {
        let actions: Vec<Json> = self
            .actions
            .iter()
            .map(|(id, a)| {
                let mut def = serde_json::json!({
                    "id": id,
                    "name": a.name.clone().unwrap_or_else(|| id.clone()),
                    "params": a.params,
                    "effect": "internal",
                    "durationHint": "short",
                });
                if let Some(r) = &a.result {
                    def["result"] = r.clone();
                }
                if let Some(i) = a.idempotent {
                    def["idempotent"] = Json::Bool(i);
                }
                def
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "id": PLUGIN,
            "name": self.name,
            "version": "0.0.0",
            "protocol": "^0.1",
            "sdk": "builtin",
            "runtime": "deno",
            "license": "MIT",
            "authors": ["Covalence IO contributors"],
            "categories": ["core"],
            "config": { "schema": { "type": "object" }, "version": 1 },
            "permissions": { "net": [], "serial": false, "udpBroadcast": false, "env": [] },
            "connections": "single",
            "actions": actions,
            "events": self
                .events
                .iter()
                .map(|(id, e)| serde_json::json!({ "id": id, "name": e.name.clone().unwrap_or_else(|| id.clone()) }))
                .collect::<Vec<_>>(),
            "state": {}
        }))
        .expect("a composite's manifest is a manifest")
    }
}

/// What a composite is checked against.
pub struct Context<'a> {
    /// Every composite, instances with their templates' bodies.
    pub composites: &'a BTreeMap<String, Composite>,
    /// Every connection's ID, for literal targets.
    pub conns: &'a BTreeSet<String>,
    /// Aliases other connections and composites have.
    pub taken_aliases: &'a BTreeSet<String>,
    /// Whether an alias may be one: a name, not a reserved root or global.
    pub valid_alias: &'a dyn Fn(&str) -> bool,
    /// Every flow, by ID: an action's owned flow.
    pub flows: &'a BTreeMap<String, crate::flow::Flow>,
    pub evaluator: &'a dyn crate::expr::Evaluator,
}

/// Checks a composite (composition spec §6): its params, its state's
/// segments and sources, `connected`, and its actions; an instance's
/// template and bindings; and a template's change against its instances.
pub fn validate(c: &Composite, ctx: &Context<'_>) -> Report {
    let mut errors = Vec::new();
    if c.name.trim().is_empty() {
        errors.push(Problem::new(
            vec![key("name")],
            Code::Invalid,
            "a composite needs a name",
        ));
    }
    if !(ctx.valid_alias)(&c.alias) {
        errors.push(Problem::new(
            vec![key("alias")],
            Code::Invalid,
            format!(
                "{:?} isn't a valid alias: a name, not a reserved root or one expressions use",
                c.alias
            ),
        ));
    } else if ctx.taken_aliases.contains(&c.alias) {
        errors.push(Problem::new(
            vec![key("alias")],
            Code::DuplicateId,
            format!("alias {:?} is taken", c.alias),
        ));
    }
    if let Some(id) = &c.template {
        match ctx.composites.get(id) {
            _ if id == &c.id => errors.push(Problem::new(
                vec![key("template")],
                Code::RecursiveTemplate,
                "a composite can't be an instance of itself",
            )),
            None => errors.push(Problem::new(
                vec![key("template")],
                Code::UnknownTemplate,
                format!("no composite {id:?}"),
            )),
            Some(t) if t.is_instance() => errors.push(Problem::new(
                vec![key("template")],
                Code::TemplateIsInstance,
                format!("{:?} is itself an instance; use its template", t.name),
            )),
            Some(t) => {
                errors.extend(compose::check_bindings(
                    &t.params,
                    &c.param_bindings,
                    c.for_each.is_some(),
                ));
                if let Some(f) = &c.for_each {
                    match &f.from {
                        compose::ItemsFrom::Items(items) => {
                            syntax(
                                items,
                                &mut vec![key("forEach"), key("items")],
                                ctx,
                                &mut errors,
                            );
                        }
                        compose::ItemsFrom::Targets(targets) => {
                            errors.extend(compose::targets_problems(
                                targets,
                                &|conn| ctx.conns.contains(conn),
                                ctx.evaluator,
                            ));
                            // Its items are made of plugins' connections
                            // only: composites don't contain composites
                            // (composition spec §6.4).
                            let mut here = vec![key("forEach"), key("targets")];
                            targets.each_form(&mut here, &mut |at, form| {
                                let composite = match form {
                                    TargetForm::Template { .. } => true,
                                    TargetForm::Plugin { plugin } => plugin == PLUGIN,
                                };
                                if composite {
                                    errors.push(Problem::new(
                                        at.clone(),
                                        Code::Unsupported,
                                        "a composite's forEach picks plugins' connections, not composites",
                                    ));
                                }
                            });
                        }
                    }
                    if let Some(k) = &f.key
                        && let Err(e) = ctx.evaluator.check(k)
                    {
                        errors.push(Problem::new(
                            vec![key("forEach"), key("key")],
                            Code::ExprSyntax,
                            e.message,
                        ));
                    }
                }
                for (name, s) in &c.param_bindings {
                    syntax(s, &mut vec![key("params"), key(name)], ctx, &mut errors);
                }
            }
        }
        return Report {
            errors,
            warnings: Vec::new(),
        };
    }
    for (name, def) in &c.params {
        let at = vec![key("params"), key(name)];
        if !crate::flow::is_identifier(name) {
            errors.push(Problem::new(
                at.clone(),
                Code::BadId,
                format!("param {name:?} isn't a name"),
            ));
        }
        if compose::ParamKind::of(def) != compose::ParamKind::Value {
            errors.push(Problem::new(
                at.clone(),
                Code::Unsupported,
                "a composite's params hold values and targets",
            ));
        } else if let Some(value) = def.default.as_ref().and_then(Source::literal) {
            for m in crate::schema::check(&def.schema(), value) {
                let mut path = at.clone();
                path.push(key("default"));
                path.extend(m.path);
                errors.push(Problem::new(path, Code::BadValue, m.message));
            }
        }
    }
    let mut leaves = Vec::new();
    for (k, node) in &c.state {
        if k == "params" {
            errors.push(Problem::new(
                vec![key("state"), key(k)],
                Code::Invalid,
                "`params` is where a composite's params are: name its state something else",
            ));
        }
        node.leaves(&mut vec![k.clone()], &mut leaves);
    }
    for (path, source) in leaves {
        let mut at = vec![key("state")];
        at.extend(path.iter().map(|k| key(k)));
        if let Some(bad) = path.iter().find(|k| !crate::flow::is_identifier(k)) {
            errors.push(Problem::new(
                at.clone(),
                Code::BadId,
                format!("{bad:?} isn't a name"),
            ));
        }
        sources(source, &mut at, &c.params, false, ctx, &mut errors);
    }
    if let Some(s) = &c.connected {
        sources(
            s,
            &mut vec![key("connected")],
            &c.params,
            false,
            ctx,
            &mut errors,
        );
    }
    for (id, action) in &c.actions {
        let at = vec![key("actions"), key(id)];
        if !crate::flow::is_identifier(id) {
            errors.push(Problem::new(
                at.clone(),
                Code::BadId,
                format!("action {id:?} isn't a name"),
            ));
        }
        if action.params.get("type").and_then(Json::as_str) != Some("object") {
            errors.push(Problem::new(
                join(&at, "params"),
                Code::Invalid,
                "an action's params are an object schema",
            ));
        }
        match (&action.forward, &action.flow) {
            (Some(f), None) => {
                let mut here = join(&at, "forward");
                here.push(key("target"));
                sources(&f.target, &mut here, &c.params, true, ctx, &mut errors);
                match f.target.literal() {
                    Some(t) => {
                        let conn = t.get("conn").and_then(Json::as_str).or(t.as_str());
                        match conn {
                            Some(conn) if conn == c.id => errors.push(Problem::new(
                                here.clone(),
                                Code::Invalid,
                                "an action can't forward to its own composite",
                            )),
                            Some(conn)
                                if !ctx.conns.contains(conn)
                                    && !ctx.composites.contains_key(conn)
                                    && conn != crate::core_conn::CORE =>
                            {
                                errors.push(Problem::new(
                                    here.clone(),
                                    Code::UnknownTarget,
                                    format!("no connection {conn:?}"),
                                ));
                            }
                            Some(_) => {}
                            None => errors.push(Problem::new(
                                here.clone(),
                                Code::Invalid,
                                "a target is {conn: <connection ID>}",
                            )),
                        }
                    }
                    None if f.constraint.is_none() => errors.push(Problem::new(
                        join(&join(&at, "forward"), "constraint"),
                        Code::Invalid,
                        "a target that follows state needs a constraint: {plugin} or {template}",
                    )),
                    None => {}
                }
                for (name, s) in &f.params {
                    let mut here = join(&join(&at, "forward"), "params");
                    here.push(key(name));
                    sources(s, &mut here, &c.params, true, ctx, &mut errors);
                }
            }
            (None, Some(flow)) => errors.extend(flow_action_problems(
                c,
                action,
                flow,
                &join(&at, "flow"),
                ctx,
            )),
            _ => errors.push(Problem::new(
                at.clone(),
                Code::Invalid,
                "an action has one of `forward` or `flow`",
            )),
        }
    }
    for (id, event) in &c.events {
        let at = vec![key("events"), key(id)];
        if !crate::flow::is_identifier(id) {
            errors.push(Problem::new(
                at.clone(),
                Code::BadId,
                format!("event {id:?} isn't a name"),
            ));
        }
        if matches!(event.from, crate::flow::EventSource::Owner { .. }) {
            errors.push(Problem::new(
                join(&at, "from"),
                Code::NotInScope,
                "a composite has no controls: name the target or path its events come from",
            ));
        }
        if let crate::flow::EventSource::Target { target } = &event.from {
            let mut own = false;
            target.each_id(&mut Vec::new(), &mut |_, t| own |= t.conn == c.id);
            if own {
                errors.push(Problem::new(
                    join(&at, "from"),
                    Code::Invalid,
                    "a composite can't re-emit its own events",
                ));
            }
        }
        for (field, e) in [("filter", event.filter.as_deref())] {
            if let Some(e) = e
                && let Err(e) = ctx.evaluator.check(e)
            {
                errors.push(Problem::new(join(&at, field), Code::ExprSyntax, e.message));
            }
        }
        if let Some(p) = &event.payload {
            sources(
                p,
                &mut join(&at, "payload"),
                &c.params,
                true,
                ctx,
                &mut errors,
            );
        }
    }
    if !c.id.is_empty() {
        let instances = ctx
            .composites
            .values()
            .filter(|i| i.template.as_deref() == Some(c.id.as_str()));
        let broken = compose::broken_instances(
            &c.params,
            instances.map(|i| (i.name.as_str(), &i.param_bindings, false)),
        );
        if !broken.is_empty() {
            let list: Vec<String> = broken
                .iter()
                .map(|(name, why)| format!("{name:?} ({})", why.join("; ")))
                .collect();
            errors.push(Problem::new(
                vec![key("params")],
                Code::BadInstance,
                format!("this change would break {}", list.join(", ")),
            ));
        }
    }
    Report {
        errors,
        warnings: Vec::new(),
    }
}

/// An action that runs an owned flow (composition spec §6.2): the flow is
/// the composite's, has an `action` trigger, its `inputs` take the action's
/// params, and its `outputs` give the action's result (`badAction`).
fn flow_action_problems(
    c: &Composite,
    action: &CompositeAction,
    id: &str,
    at: &[PathSegment],
    ctx: &Context<'_>,
) -> Vec<Problem> {
    let bad = |message: String| vec![Problem::new(at.to_vec(), Code::BadAction, message)];
    let Some(flow) = ctx.flows.get(id) else {
        return vec![Problem::new(
            at.to_vec(),
            Code::UnknownFlow,
            format!("no flow {id:?}"),
        )];
    };
    if flow.owner.as_deref() != Some(c.id.as_str()) {
        return bad(format!("{:?} isn't a flow this composite owns", flow.name));
    }
    if !flow
        .triggers
        .iter()
        .any(|t| matches!(t, crate::flow::Trigger::Action {}))
    {
        return bad(format!("{:?} has no `action` trigger", flow.name));
    }
    let mut out = Vec::new();
    let props = action.params.get("properties").and_then(Json::as_object);
    let required: BTreeSet<&str> = action
        .params
        .get("required")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .collect();
    for name in props.into_iter().flat_map(|p| p.keys()) {
        if !flow.inputs.contains_key(name) {
            out.extend(bad(format!(
                "{:?} has no input {name:?} for the action's param",
                flow.name
            )));
        }
    }
    for (name, def) in &flow.inputs {
        if def.needs_value() && !required.contains(name.as_str()) {
            out.extend(bad(format!(
                "{:?} needs input {name:?}, which the action's params don't require",
                flow.name
            )));
        }
    }
    let wanted = action
        .result
        .as_ref()
        .and_then(|r| r.get("properties"))
        .and_then(Json::as_object);
    for name in wanted.into_iter().flat_map(|p| p.keys()) {
        if !flow.outputs.contains_key(name) {
            out.extend(bad(format!(
                "{:?} has no output {name:?} for the action's result",
                flow.name
            )));
        }
    }
    out
}

/// A source's expressions compile, and its `{scope}` refs name what's in
/// scope: `params`, checked against `defs`. In an action, `input` is the
/// action's params, as a name in expressions.
fn sources(
    source: &Source<Json>,
    here: &mut Vec<PathSegment>,
    defs: &BTreeMap<String, ParamDef>,
    _in_action: bool,
    ctx: &Context<'_>,
    errors: &mut Vec<Problem>,
) {
    source.walk(here, &mut |at, part| match part {
        Part::Expr(e) => {
            if let Err(e) = ctx.evaluator.check(e) {
                errors.push(Problem::new(at.clone(), Code::ExprSyntax, e.message));
            }
        }
        Part::Ref(Ref::Scope { scope, path }) => match scope {
            ScopeName::Params => {
                if let Some((code, message)) = crate::binding::scope_problem(*scope, path, defs) {
                    errors.push(Problem::new(at.clone(), code, message));
                }
            }
            other => errors.push(Problem::new(
                at.clone(),
                Code::NotInScope,
                format!("{:?} isn't in scope here", other.as_str()),
            )),
        },
        _ => {}
    });
}

/// A binding's expressions compile.
fn syntax(
    source: &Source<Json>,
    here: &mut Vec<PathSegment>,
    ctx: &Context<'_>,
    errors: &mut Vec<Problem>,
) {
    source.walk(here, &mut |at, part| {
        if let Part::Expr(e) = part
            && let Err(e) = ctx.evaluator.check(e)
        {
            errors.push(Problem::new(at.clone(), Code::ExprSyntax, e.message));
        }
    });
}

fn key(k: &str) -> PathSegment {
    PathSegment::Key(k.to_owned())
}

fn join(at: &[PathSegment], k: &str) -> Vec<PathSegment> {
    let mut out = at.to_vec();
    out.push(key(k));
    out
}
