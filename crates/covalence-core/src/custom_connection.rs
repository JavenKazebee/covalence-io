//! Custom connections (composition spec §6): a connection whose
//! definition is a project entity. It has an alias, state, actions and
//! `connected` like any other connection, built from other connections
//! through target params, so nothing downstream knows it's custom connection.
//!
//! A custom connection with `params` is a template; one with `template` is an
//! instance of it, with only its identity and its params' bindings
//! (composition spec §1). The app keeps an instance with its template's
//! body filled in ([`CustomConnection::filled`]).
//!
//! Its params and state are cells (dataflow §5): params at
//! `<alias>.params.<name>`, each state leaf at `<alias>.<path>`, keyed by
//! its dotted path, and `connected` at `sys.connections.<id>.connected`,
//! which `target(t)` reads (plugin protocol spec §13.9). A leaf with no
//! `value` is writable, and only the flows the custom connection owns set
//! it (composition spec §6.1). Its actions are `internal`, and each runs
//! a flow the custom connection owns, whose own actions go through the gate as any
//! other (composition spec §6.2).

use std::collections::{BTreeMap, BTreeSet};

use covalence_protocol::plugin::Manifest;
use covalence_protocol::state::PathSegment;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use crate::compose;
use crate::dataflow::{CellDef, Sink};
use crate::flow::{Code, Problem, Report};
use crate::param::ParamDef;
use crate::select::TargetForm;
use crate::source::{Part, Ref, ScopeName, Source};
use crate::state::StatePath;

/// The entity type in the store.
pub const ENTITY: &str = "custom_connection";

/// The plugin a custom connection is listed under with the connections.
pub const PLUGIN: &str = "core.custom";

/// A custom connection, a template or an instance of one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct CustomConnection {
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
    /// Its state at `<alias>.<path>`, by dotted path (composition spec §6.1).
    pub state: BTreeMap<String, StateCell>,
    /// Default: every target param that's bound is connected.
    pub connected: Option<Source<Json>>,
    pub actions: BTreeMap<String, DeclaredAction>,
    /// Events it re-emits at its alias (composition spec §6.3).
    pub events: BTreeMap<String, DeclaredEvent>,
    /// An instance's: one custom connection per item, each a connection (composition spec §6.4).
    pub for_each: Option<compose::ForEach>,
    /// A `forEach` instance's items now, as the app last listed them. Not stored.
    pub items: Vec<compose::Item>,
    /// One item of a `forEach` instance, as [`CustomConnection::connections`] makes
    /// it. Not stored.
    pub item: Option<ItemOf>,
}

/// What makes a custom connection one item of a `forEach` instance (composition
/// spec §6.4): its ID is `<instance>[<key>]`, its alias
/// `<instance's alias>.items[<key>]`, and its state under the instance's.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemOf {
    pub instance: String,
    pub item: compose::Item,
}

/// An event a custom connection re-emits at its alias, `<alias>:<id>`, from events
/// its `from` picks (composition spec §6.3). `params` is in scope in `from`,
/// and `trigger` too in `filter` and `payload`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeclaredEvent {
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

/// One leaf of a custom connection's state (composition spec §6.1): a cell
/// (dataflow §5), or with no `value`, a value the flows it owns set, as a
/// writable variable's (dataflow §6).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateCell {
    /// A stateless source or a reducer: read-only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Source<Json>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<Sink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal: Option<crate::variable::Journaling>,
    /// A state schema node (state spec §1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Json>,
    /// A writable leaf's value when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<Json>,
}

impl StateCell {
    pub fn is_writable(&self) -> bool {
        self.value.is_none()
    }
}

/// First segments a state path can't have: what else is at a custom
/// connection's home (composition spec §6.1).
pub const RESERVED_STATE: &[&str] = &["params", "flows", "items", "parts"];

/// One of a custom connection's actions (composition spec §6.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeclaredAction {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A JSON Schema for the action's params.
    #[serde(default = "empty_object")]
    pub params: Json,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotent: Option<bool>,
    /// The owned flow it runs (composition spec §11.17); one that only
    /// passes the action on has one `action` step.
    pub flow: String,
}

fn empty_object() -> Json {
    serde_json::json!({ "type": "object" })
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
    /// Listed with the connections as `core.custom`; ignored when given.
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
    actions: BTreeMap<String, DeclaredAction>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    events: BTreeMap<String, DeclaredEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    for_each: Option<compose::ForEach>,
}

impl TryFrom<Wire> for CustomConnection {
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
                "only an instance has `forEach`: one custom connection per item of its template"
                    .into(),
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
            if !v.is_object() {
                return Err(format!(
                    "state.{k}: a state leaf is a cell, {{value: …}}, or writable, {{schema, initial}}"
                ));
            }
            let cell: StateCell = serde_json::from_value(v).map_err(|e| {
                format!("state.{k}: {e}; state is keyed by dotted path, {{\"tally.program\": {{value: …}}}}")
            })?;
            state.insert(k, cell);
        }
        let connected = w
            .connected
            .map(Source::from_json)
            .transpose()
            .map_err(|e| format!("connected: {e}"))?;
        Ok(CustomConnection {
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

impl From<CustomConnection> for Wire {
    fn from(c: CustomConnection) -> Wire {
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
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            serde_json::to_value(v).expect("a state leaf encodes as JSON"),
                        )
                    })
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

impl CustomConnection {
    pub fn parse(json: &Json) -> Result<CustomConnection, Vec<Problem>> {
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
    pub fn connections(&self) -> Vec<CustomConnection> {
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
                CustomConnection {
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
    pub fn filled(
        &self,
        custom_connections: &BTreeMap<String, CustomConnection>,
    ) -> CustomConnection {
        match self
            .template
            .as_ref()
            .and_then(|t| custom_connections.get(t))
        {
            Some(t) if !t.is_instance() => CustomConnection {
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
    /// custom connection that isn't an instance.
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

    /// `params` and `state` where its sources are evaluated:
    /// `<alias>.params` and `<alias>` (dataflow §8).
    pub fn named(&self) -> Vec<(String, StatePath)> {
        vec![
            ("params".to_owned(), self.home().key("params")),
            ("state".to_owned(), self.home()),
        ]
    }

    /// Where a state leaf is: `<home>.<path>`.
    pub fn state_home(&self, path: &str) -> StatePath {
        let mut home = self.home();
        home.path
            .extend(path.split('.').map(|k| PathSegment::Key(k.to_owned())));
        home
    }

    /// Its writable leaves' paths, which the flows it owns set.
    pub fn writable(&self) -> BTreeSet<String> {
        self.state
            .iter()
            .filter(|(_, c)| c.is_writable())
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// The prefix of its cells' IDs.
    pub fn cell_prefix(id: &str) -> String {
        format!("custom_connection:{id}/")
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
    /// leaves' and `connected` (prefix [`CustomConnection::cell_prefix`]). None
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
        let prefix = CustomConnection::cell_prefix(&self.id);
        let named = self.named();
        let mut cells: Vec<CellDef> = self
            .state
            .iter()
            .filter_map(|(path, cell)| {
                let source = cell.value.clone()?;
                Some(CellDef {
                    named: named.clone(),
                    journal: crate::dataflow::journal_mode(cell.journal.as_ref()),
                    to: cell.to.clone(),
                    ..CellDef::new(format!("{prefix}{path}"), self.state_home(path), source)
                })
            })
            .collect();
        cells.push(CellDef {
            named,
            ..CellDef::new(
                format!("{prefix}connected"),
                CustomConnection::sys_path(&self.id).key("connected"),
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
        declared_manifest(PLUGIN, &self.name, &self.actions, &self.events, Vec::new())
    }
}

/// Declared actions and events as a manifest's, so steps and the editor
/// type them as any connection's: each action `internal`. `builtin` are
/// actions the kind takes itself, first (core actions spec §3).
pub fn declared_manifest(
    id: &str,
    name: &str,
    actions: &BTreeMap<String, DeclaredAction>,
    events: &BTreeMap<String, DeclaredEvent>,
    builtin: Vec<Json>,
) -> Manifest {
    let actions: Vec<Json> = builtin
        .into_iter()
        .chain(actions.iter().map(|(id, a)| {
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
        }))
        .collect();
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": name,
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
        "events": events
            .iter()
            .map(|(id, e)| serde_json::json!({ "id": id, "name": e.name.clone().unwrap_or_else(|| id.clone()) }))
            .collect::<Vec<_>>(),
        "state": {}
    }))
    .expect("declared actions make a manifest")
}

/// What a custom connection is checked against.
pub struct Context<'a> {
    /// Every custom connection, instances with their templates' bodies.
    pub custom_connections: &'a BTreeMap<String, CustomConnection>,
    /// Every connection's ID, for literal targets.
    pub conns: &'a BTreeSet<String>,
    /// Aliases other connections and custom connections have.
    pub taken_aliases: &'a BTreeSet<String>,
    /// Whether an alias may be one: a name, not a reserved root or global.
    pub valid_alias: &'a dyn Fn(&str) -> bool,
    /// Every flow, by ID: an action's owned flow.
    pub flows: &'a BTreeMap<String, crate::flow::Flow>,
    pub evaluator: &'a dyn crate::expr::Evaluator,
}

/// Checks a custom connection (composition spec §6): its params, its state's
/// segments and sources, `connected`, and its actions; an instance's
/// template and bindings; and a template's change against its instances.
pub fn validate(c: &CustomConnection, ctx: &Context<'_>) -> Report {
    let mut errors = Vec::new();
    if c.name.trim().is_empty() {
        errors.push(Problem::new(
            vec![key("name")],
            Code::Invalid,
            "a custom connection needs a name",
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
        match ctx.custom_connections.get(id) {
            _ if id == &c.id => errors.push(Problem::new(
                vec![key("template")],
                Code::RecursiveTemplate,
                "a custom connection can't be an instance of itself",
            )),
            None => errors.push(Problem::new(
                vec![key("template")],
                Code::UnknownTemplate,
                format!("no custom connection {id:?}"),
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
                            // only: custom connections don't contain custom connections
                            // (composition spec §6.4).
                            let mut here = vec![key("forEach"), key("targets")];
                            targets.each_form(&mut here, &mut |at, form| {
                                let custom_connection = match form {
                                    TargetForm::Template { .. } => true,
                                    TargetForm::Plugin { plugin } => plugin == PLUGIN,
                                };
                                if custom_connection {
                                    errors.push(Problem::new(
                                        at.clone(),
                                        Code::Unsupported,
                                        "a custom connection's forEach picks plugins' connections, not custom connections",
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
                "a custom connection's params hold values and targets",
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
    errors.extend(declared_problems(
        &Declares {
            id: &c.id,
            what: "custom connection",
            params: &c.params,
            state: &c.state,
            actions: &c.actions,
            events: &c.events,
            reserved: RESERVED_STATE,
            controls: false,
        },
        &Checks {
            conns: ctx.conns,
            flows: ctx.flows,
            evaluator: ctx.evaluator,
        },
    ));
    if let Some(s) = &c.connected {
        let checks = Checks {
            conns: ctx.conns,
            flows: ctx.flows,
            evaluator: ctx.evaluator,
        };
        sources(
            s,
            &mut vec![key("connected")],
            &c.params,
            &checks,
            &mut errors,
        );
    }
    if !c.id.is_empty() {
        let instances = ctx
            .custom_connections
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

/// What declares state, actions and events, a custom connection or a
/// component (composition spec §6.1–§6.3, §7.5): checked by the same rules.
pub struct Declares<'a> {
    pub id: &'a str,
    /// "custom connection" or "component", in messages.
    pub what: &'static str,
    pub params: &'a BTreeMap<String, ParamDef>,
    pub state: &'a BTreeMap<String, StateCell>,
    pub actions: &'a BTreeMap<String, DeclaredAction>,
    pub events: &'a BTreeMap<String, DeclaredEvent>,
    /// First segments a state path can't have: what else is at its home.
    pub reserved: &'a [&'a str],
    /// It has controls of its own, which an event's `from` may name.
    pub controls: bool,
}

/// What declared state, actions and events are checked against.
pub struct Checks<'a> {
    /// Every connection's ID, for literal targets.
    pub conns: &'a BTreeSet<String>,
    /// Every flow, by ID: an action's owned flow.
    pub flows: &'a BTreeMap<String, crate::flow::Flow>,
    pub evaluator: &'a dyn crate::expr::Evaluator,
}

/// Its state leaves, actions and events (composition spec §6.1–§6.3, §7.5).
pub fn declared_problems(d: &Declares<'_>, ctx: &Checks<'_>) -> Vec<Problem> {
    let mut errors = Vec::new();
    for (path, cell) in d.state {
        state_problems(d, path, cell, ctx, &mut errors);
    }
    for (id, action) in d.actions {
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
        errors.extend(flow_action_problems(
            d,
            action,
            &action.flow,
            &join(&at, "flow"),
            ctx,
        ));
    }
    for (id, event) in d.events {
        let at = vec![key("events"), key(id)];
        if !crate::flow::is_identifier(id) {
            errors.push(Problem::new(
                at.clone(),
                Code::BadId,
                format!("event {id:?} isn't a name"),
            ));
        }
        if matches!(event.from, crate::flow::EventSource::Owner { .. }) && !d.controls {
            errors.push(Problem::new(
                join(&at, "from"),
                Code::NotInScope,
                format!(
                    "a {} has no controls: name the target or path its events come from",
                    d.what
                ),
            ));
        }
        if let crate::flow::EventSource::Target { target } = &event.from {
            let mut own = false;
            target.each_id(&mut Vec::new(), &mut |_, t| {
                own |= t.as_conn().map(String::as_str) == Some(d.id)
            });
            if own {
                errors.push(Problem::new(
                    join(&at, "from"),
                    Code::Invalid,
                    format!("a {} can't re-emit its own events", d.what),
                ));
            }
        }
        if let Some(e) = &event.filter
            && let Err(e) = ctx.evaluator.check(e)
        {
            errors.push(Problem::new(
                join(&at, "filter"),
                Code::ExprSyntax,
                e.message,
            ));
        }
        if let Some(p) = &event.payload {
            sources(p, &mut join(&at, "payload"), d.params, ctx, &mut errors);
        }
    }
    errors
}

/// One state leaf (composition spec §6.1): its path is names, not under
/// what else is at the home nor inside another leaf, and it's a cell or
/// writable as a variable is (dataflow §6).
fn state_problems(
    d: &Declares<'_>,
    path: &str,
    cell: &StateCell,
    ctx: &Checks<'_>,
    errors: &mut Vec<Problem>,
) {
    let at = vec![key("state"), key(path)];
    let segments: Vec<&str> = path.split('.').collect();
    if let Some(bad) = segments.iter().find(|k| !crate::flow::is_identifier(k)) {
        errors.push(Problem::new(
            at.clone(),
            Code::BadId,
            format!("{bad:?} isn't a name: a state path is names joined by `.`"),
        ));
    } else if d.reserved.contains(&segments[0]) {
        errors.push(Problem::new(
            at.clone(),
            Code::Invalid,
            format!(
                "`{}` is where a {}'s {} are: name its state something else",
                segments[0], d.what, segments[0]
            ),
        ));
    }
    if let Some(outer) = d.state.keys().find(|k| {
        path.strip_prefix(k.as_str())
            .is_some_and(|r| r.starts_with('.'))
    }) {
        errors.push(Problem::new(
            at.clone(),
            Code::Invalid,
            format!("{outer:?} is a value, so nothing can be inside it"),
        ));
    }
    match &cell.value {
        Some(value) => {
            if cell.initial.is_some() {
                errors.push(Problem::new(
                    join(&at, "initial"),
                    Code::Invalid,
                    "a computed value has no initial value: `value` gives it one",
                ));
            }
            sources(value, &mut join(&at, "value"), d.params, ctx, errors);
        }
        None if !cell.to.is_empty() => errors.push(Problem::new(
            join(&at, "to"),
            Code::Unsupported,
            "sinks send a computed value; give it a `value`",
        )),
        None => {}
    }
    if let (Some(initial), Some(schema)) = (&cell.initial, &cell.schema)
        && !crate::dataflow::fits(Some(initial), schema)
    {
        errors.push(Problem::new(
            join(&at, "initial"),
            Code::BadValue,
            "the initial value doesn't fit the schema's type",
        ));
    }
    for (i, sink) in cell.to.iter().enumerate() {
        let mut here = join(&at, "to");
        here.push(PathSegment::Index(i as i64));
        match sink {
            Sink::Set { .. } => errors.push(Problem::new(
                join(&here, "set"),
                Code::Unsupported,
                format!(
                    "a {}'s state sends to actions; a flow it owns can set a variable",
                    d.what
                ),
            )),
            Sink::Action { action } => {
                let here = join(&here, "action");
                if let Some(conn) = action.target.literal().and_then(|t| t.as_conn())
                    && !ctx.conns.contains(conn)
                {
                    errors.push(Problem::new(
                        join(&here, "target"),
                        Code::UnknownConnection,
                        format!("no connection {conn:?}"),
                    ));
                }
                sources(
                    &action.target,
                    &mut join(&here, "target"),
                    d.params,
                    ctx,
                    errors,
                );
                for (field, v) in [("action", &action.action), ("param", &action.param)] {
                    if v.trim().is_empty() {
                        errors.push(Problem::new(
                            join(&here, field),
                            Code::Invalid,
                            format!("name the {field}"),
                        ));
                    }
                }
                for (name, s) in &action.params {
                    let mut p = join(&here, "params");
                    p.push(key(name));
                    sources(s, &mut p, d.params, ctx, errors);
                }
            }
        }
    }
}

/// An action that runs an owned flow (composition spec §6.2, §7.5): the
/// flow is its owner's, has an `action` trigger, its `inputs` take the
/// action's params, and its `outputs` give the action's result (`badAction`).
fn flow_action_problems(
    d: &Declares<'_>,
    action: &DeclaredAction,
    id: &str,
    at: &[PathSegment],
    ctx: &Checks<'_>,
) -> Vec<Problem> {
    let bad = |message: String| vec![Problem::new(at.to_vec(), Code::BadAction, message)];
    let Some(flow) = ctx.flows.get(id) else {
        return vec![Problem::new(
            at.to_vec(),
            Code::UnknownFlow,
            format!("no flow {id:?}"),
        )];
    };
    if flow.owner.as_deref() != Some(d.id) {
        return bad(format!("{:?} isn't a flow this {} owns", flow.name, d.what));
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
/// scope: `params`, checked against `defs`.
fn sources<T>(
    source: &Source<T>,
    here: &mut Vec<PathSegment>,
    defs: &BTreeMap<String, ParamDef>,
    ctx: &Checks<'_>,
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
