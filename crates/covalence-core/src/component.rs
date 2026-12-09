//! Components (composition spec §7): whatever is on a set of controls, at
//! any size. A component lists the controls it covers and embeds the
//! bindings of each; one with `show` is shown on surfaces, a candidate in
//! resolution (surfaces spec §5.2).
//!
//! [`crate::surface::Surfaces`] resolves and draws shown components. Their
//! bindings run one by one, each knowing its component and with an ID of
//! `<component>/<binding>` ([`binding_id`]), so two components' bindings and
//! helper cells never meet.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use serde_json::Value as Json;

use crate::binding::{self, ControlBinding};
use crate::compose;
use crate::custom_connection::{DeclaredAction, DeclaredEvent, StateCell};
use crate::flow::{Code, Problem, Report};
use crate::param::ParamDef;
use crate::select::{ControlView, Controls, Entities, Selector};
use crate::source::Source;
use crate::state::StatePath;
use crate::surface::{self, Cascade, ComponentId, ControlSpec, FieldContext, Level, When};
use covalence_protocol::state::PathSegment;

/// The entity type in the store.
pub const ENTITY: &str = "component";

/// A component (composition spec §7): a plain one, a template (it declares
/// `params`), or an instance of a template (composition spec §1), which has
/// only its own identity, its params' bindings and `show`.
///
/// The app keeps an instance with its template's body filled in
/// ([`Component::instance_of`]), so it's resolved, drawn and checked like
/// any other component. It's stored and sent as an instance: its template
/// gives the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct Component {
    pub id: String,
    pub name: String,
    pub slug: String,
    /// An instance's template.
    pub template: Option<ComponentId>,
    /// A template's params: `params.<name>` in its bindings, helpers and
    /// `show` (composition spec §1). An instance has its template's.
    pub params: BTreeMap<String, ParamDef>,
    /// An instance's bindings of its template's params, as `params` on the wire.
    pub param_bindings: BTreeMap<String, Source<Json>>,
    /// The controls it covers: a shown component's are the surface's.
    pub controls: Vec<ControlSpec>,
    /// One per bound control, embedded (composition spec §7.1).
    pub bindings: Vec<ControlBinding>,
    /// Components on some of its controls, by slug (composition spec §8).
    pub children: BTreeMap<String, Child>,
    /// Its state at `<home>.<path>`, by dotted path, per instance
    /// (composition spec §7.5). An instance has its template's.
    pub state: BTreeMap<String, StateCell>,
    /// Each runs a flow it owns, per instance (composition spec §7.5).
    pub actions: BTreeMap<String, DeclaredAction>,
    /// Events it re-emits at its home (composition spec §7.5).
    pub events: BTreeMap<String, DeclaredEvent>,
    /// Shown on surfaces, and when (composition spec §7.3). Absent, it's
    /// only used inside other components.
    pub show: Option<Show>,
    /// Its children at every depth, as the app keeps them
    /// ([`Component::filled`]). Not stored.
    pub parts: Vec<Part>,
    /// Its children with `forEach`, at every depth (composition spec
    /// §8.2). Not stored.
    pub lists: Vec<List>,
    /// Each list's items and scroll offset now, by the list's ID, as the
    /// app last found them. [`Component::filled`] makes a part of each.
    /// Not stored.
    pub items: BTreeMap<String, ListItems>,
    /// A shown instance's: one shown component per item (composition spec
    /// §4, §7.3).
    pub for_each: Option<compose::ForEach>,
    /// One item of a shown instance with `forEach`, as the app keeps it
    /// ([`Component::filled`]). Not stored.
    pub item: Option<ShownItem>,
    /// A shown instance with `forEach`: a shown component per item, as the
    /// app keeps them ([`Component::filled`]). Not stored.
    pub shown_items: Vec<Component>,
}

/// What makes a shown component one item of a shown instance with
/// `forEach` (composition spec §4): its ID is `<instance>[<key>]`, its slug
/// `<instance's slug>[<key>]`, and its home `component.<slug>.items[<key>]`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownItem {
    /// The instance with `forEach`.
    pub of: ComponentId,
    /// The instance's slug.
    pub slug: String,
    pub item: compose::Item,
}

/// A child (composition spec §8): an instance of a component on some of
/// its container's controls, its params bound in the container's scope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Child {
    /// The component it's an instance of, or the param of its container
    /// that holds it (composition spec §1.2).
    pub template: TemplateRef,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Source<Json>>,
    /// Each of its template's controls, to one of its container's. A
    /// child with `forEach` has none: it takes `over`'s.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub controls: BTreeMap<String, String>,
    /// One child per item of a live list (composition spec §8.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_each: Option<compose::ForEach>,
    /// With `forEach`: its container's controls, one per item, in selector order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<Selector<Controls>>,
    /// With `forEach`: what happens to items beyond `over`'s controls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<Overflow>,
}

/// Items beyond a `forEach` child's controls: left off, or reached by
/// scrolling (composition spec §8.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Overflow {
    #[default]
    Clip,
    Scroll,
}

/// A child with `forEach` on a shown component, at some depth (composition
/// spec §8.2): what its items are made of, and where they go.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    /// `<container's ID>/<slug>`: each item is `<this>[<key>]`.
    pub id: String,
    /// `<container's home>.parts.<slug>`: items under `items`, and `offset`.
    pub home: StatePath,
    /// The instances it's inside, outermost first: each item's chain is
    /// this and its own link.
    pub chain: compose::InstanceChain,
    pub template: ComponentId,
    pub for_each: compose::ForEach,
    /// Its container's `<home>.params`, which `forEach` reads as `params`.
    pub outer: Option<StatePath>,
    /// The shown component's controls, one per item, in order.
    pub over: Vec<String>,
    pub overflow: Overflow,
}

impl List {
    /// An item's chain: the list's, then the item.
    pub fn item_chain(&self, key: &PathSegment) -> compose::InstanceChain {
        let mut chain = self.chain.clone();
        chain.push(compose::Link {
            template: self.template.clone(),
            instance: self.id.clone(),
            key: Some(key.clone()),
        });
        chain
    }

    /// Where the scroll offset is kept: `<home>.offset`.
    pub fn offset_at(&self) -> StatePath {
        self.home.key("offset")
    }

    /// The furthest it scrolls with `count` items: none when they all fit,
    /// or with `overflow: "clip"`.
    pub fn max_offset(&self, count: usize) -> usize {
        match self.overflow {
            Overflow::Clip => 0,
            Overflow::Scroll => count.saturating_sub(self.over.len()),
        }
    }
}

/// A list's items and scroll offset at some moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListItems {
    pub items: Vec<compose::Item>,
    pub offset: usize,
}

/// The component a child is an instance of: by ID, or the one a param of
/// kind `component` holds (composition spec §1.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TemplateRef {
    Id(ComponentId),
    Param { param: String },
}

impl TemplateRef {
    /// The component it names: its ID, or the one `choices` give its param.
    pub fn resolve<'a>(&'a self, choices: &'a BTreeMap<String, ComponentId>) -> Option<&'a str> {
        match self {
            TemplateRef::Id(id) => Some(id),
            TemplateRef::Param { param } => choices.get(param).map(String::as_str),
        }
    }

    pub fn param(&self) -> Option<&str> {
        match self {
            TemplateRef::Id(_) => None,
            TemplateRef::Param { param } => Some(param),
        }
    }
}

impl From<&str> for TemplateRef {
    fn from(id: &str) -> Self {
        TemplateRef::Id(id.to_owned())
    }
}

/// The component each param of kind `component` holds, as `bindings` and
/// the params' defaults give it (composition spec §1.2). A binding that
/// isn't a literal ID chooses nothing; saving refuses it.
pub fn choices(
    defs: &BTreeMap<String, ParamDef>,
    bindings: &BTreeMap<String, Source<Json>>,
) -> BTreeMap<String, ComponentId> {
    defs.iter()
        .filter(|(_, def)| compose::ParamKind::of(def) == compose::ParamKind::Component)
        .filter_map(|(name, def)| {
            let source = bindings.get(name).or(def.default.as_ref())?;
            let id = source.literal()?.as_str()?;
            Some((name.clone(), id.to_owned()))
        })
        .collect()
}

/// A child at some depth, as it runs on its shown component (composition
/// spec §8): where it is, what it's inside, and its template's bindings on
/// the shown component's controls.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// `<container's ID>/<slug>`: the child's instance in journal chains.
    pub id: String,
    pub template: ComponentId,
    /// `<container's home>.parts.<slug>` (composition spec §1.1).
    pub home: StatePath,
    /// The instances it's inside, outermost first, itself last.
    pub chain: compose::InstanceChain,
    /// Its params' sources, evaluated in its container's scope.
    pub bound: Vec<(String, Source<Json>)>,
    /// Its container's `<home>.params`, which its params' sources read as
    /// `params`, when the container has params.
    pub outer: Option<StatePath>,
    /// Its own `<home>.params`, when its template has params.
    pub params_at: Option<StatePath>,
    /// Each of its template's controls, to the shown component's.
    pub controls: BTreeMap<String, String>,
    /// Its template's bindings, on its template's controls.
    pub bindings: Vec<ControlBinding>,
    /// The `forEach` item it is, or is inside: `item`, `index` and `key` in
    /// `trigger` for input on its controls (composition spec §8.2).
    pub item: Option<compose::Item>,
    /// `item`, `index` and `key`, while its own params are bound: an item's.
    pub values: Vec<(String, covalence_protocol::Value)>,
    /// Its container's home, which its params' sources read as `state`,
    /// when the container declares state (composition spec §7.5).
    pub outer_state: Option<StatePath>,
    /// Its template's state, actions and events, per part (composition
    /// spec §7.5).
    pub state: BTreeMap<String, StateCell>,
    pub actions: BTreeMap<String, DeclaredAction>,
    pub events: BTreeMap<String, DeclaredEvent>,
}

impl Part {
    /// `params` and `state` where its own state's sources are evaluated.
    pub fn named(&self) -> Vec<(String, StatePath)> {
        named(self.params_at.as_ref(), &self.home, !self.state.is_empty())
    }
}

/// `params` and `state` in a component's own scope: its `<home>.params`,
/// and its home when it declares state (composition spec §7.5).
fn named(params: Option<&StatePath>, home: &StatePath, state: bool) -> Vec<(String, StatePath)> {
    params
        .map(|p| ("params".to_owned(), p.clone()))
        .into_iter()
        .chain(state.then(|| ("state".to_owned(), home.clone())))
        .collect()
}

/// First segments a component's state path can't have: what else is at its
/// home (composition spec §7.5).
pub const RESERVED_STATE: &[&str] = &["params", "controls", "parts", "flows", "items", "offset"];

/// Where a state leaf is: `<home>.<path>`.
pub fn state_home(home: &StatePath, path: &str) -> StatePath {
    let mut home = home.clone();
    home.path
        .extend(path.split('.').map(|k| PathSegment::Key(k.to_owned())));
    home
}

/// The prefix of a shown component's state cells, its children's included:
/// `component:<id>/`.
pub fn cell_prefix(id: &str) -> String {
    format!("component:{id}/")
}

/// One place a component's state is: a shown component or a child of one.
pub struct StatePlace<'a> {
    /// The shown component's ID, or the child's `<container>/<slug>`.
    pub id: &'a str,
    pub home: StatePath,
    pub state: &'a BTreeMap<String, StateCell>,
    pub named: Vec<(String, StatePath)>,
    pub values: Vec<(String, covalence_protocol::Value)>,
}

impl StatePlace<'_> {
    /// Its computed leaves' cells.
    fn cells(&self) -> Vec<crate::dataflow::CellDef> {
        self.state
            .iter()
            .filter_map(|(path, cell)| {
                let source = cell.value.clone()?;
                Some(crate::dataflow::CellDef {
                    named: self.named.clone(),
                    values: self.values.clone(),
                    journal: crate::dataflow::journal_mode(cell.journal.as_ref()),
                    to: cell.to.clone(),
                    ..crate::dataflow::CellDef::new(
                        format!("{}{}/{path}", cell_prefix(""), self.id),
                        state_home(&self.home, path),
                        source,
                    )
                })
            })
            .collect()
    }

    /// Its writable leaves, where each is.
    pub fn writable(&self) -> Vec<(StatePath, &StateCell)> {
        self.state
            .iter()
            .filter(|(_, c)| c.is_writable())
            .map(|(path, c)| (state_home(&self.home, path), c))
            .collect()
    }

    /// Every leaf's place, computed or writable.
    pub fn leaves(&self) -> Vec<StatePath> {
        self.state
            .keys()
            .map(|path| state_home(&self.home, path))
            .collect()
    }
}

/// A component as it's stored and sent. An instance's `params` are
/// bindings, and a template's are definitions, so both go through here.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wire {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default)]
    slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template: Option<ComponentId>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    params: serde_json::Map<String, Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    controls: Option<Vec<ControlSpec>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bindings: Vec<ControlBinding>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    children: BTreeMap<String, Child>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    state: serde_json::Map<String, Json>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    actions: BTreeMap<String, DeclaredAction>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    events: BTreeMap<String, DeclaredEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show: Option<Show>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    for_each: Option<compose::ForEach>,
}

impl TryFrom<Wire> for Component {
    type Error = String;

    fn try_from(w: Wire) -> Result<Self, String> {
        let instance = w.template.is_some();
        if instance {
            for (field, has) in [
                ("controls", w.controls.is_some()),
                ("bindings", !w.bindings.is_empty()),
                ("children", !w.children.is_empty()),
                ("state", !w.state.is_empty()),
                ("actions", !w.actions.is_empty()),
                ("events", !w.events.is_empty()),
            ] {
                if has {
                    return Err(format!(
                        "an instance takes its {field} from its template; it has only its identity, `params` and `show`"
                    ));
                }
            }
        } else if w.controls.is_none() {
            return Err("missing field `controls`".into());
        } else if w.for_each.is_some() {
            return Err(
                "only an instance has `forEach`: it's one shown component per item of its template"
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
        Ok(Component {
            id: w.id,
            name: w.name,
            slug: w.slug,
            template: w.template,
            params,
            param_bindings,
            controls: w.controls.unwrap_or_default(),
            bindings: w.bindings,
            children: w.children,
            state,
            actions: w.actions,
            events: w.events,
            show: w.show,
            for_each: w.for_each,
            ..Component::default()
        })
    }
}

impl From<Component> for Wire {
    fn from(c: Component) -> Wire {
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
            slug: c.slug,
            template: c.template,
            params,
            controls: (!instance).then_some(c.controls),
            bindings: if instance { Vec::new() } else { c.bindings },
            children: if instance {
                BTreeMap::new()
            } else {
                c.children
            },
            state: if instance {
                serde_json::Map::new()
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
            actions: if instance { BTreeMap::new() } else { c.actions },
            events: if instance { BTreeMap::new() } else { c.events },
            show: c.show,
            for_each: c.for_each,
        }
    }
}

/// Where and when a component is shown (surfaces spec §5.2, §5.3).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Show {
    /// The surfaces it may appear on; every surface when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Selector<Entities>>,
    /// When it's active; `{nav: "main"}` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
    #[serde(default, skip_serializing_if = "Level::is_normal")]
    pub level: Level,
    /// Its order within its level, 0 to 99; 0 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<Source<f64>>,
    /// Whether it sets the whole look of its controls, or only what it
    /// binds (surfaces spec §5.2.1).
    #[serde(default, skip_serializing_if = "Cascade::is_replace")]
    pub cascade: Cascade,
}

/// A binding's ID in the running core: `<component>/<binding>`, so two
/// components' bindings, and their helpers' cells, never meet.
pub fn binding_id(component: &str, binding: &str) -> String {
    format!("{component}/{binding}")
}

/// The component and binding of a binding ID in the running core.
pub fn split_binding_id(id: &str) -> Option<(&str, &str)> {
    id.split_once('/')
}

impl Component {
    /// Reads a component from JSON. A binding's problems name it under
    /// `bindings`.
    pub fn parse(json: &serde_json::Value) -> Result<Component, Vec<Problem>> {
        if let Some(bindings) = json.get("bindings").and_then(serde_json::Value::as_array) {
            for (i, b) in bindings.iter().enumerate() {
                ControlBinding::parse(b).map_err(|problems| {
                    problems
                        .into_iter()
                        .map(|p| prefixed(p, &[key("bindings"), PathSegment::Index(i as i64)]))
                        .collect::<Vec<_>>()
                })?;
            }
        }
        binding::deserialize(json, &[]).map_err(|p| vec![p])
    }

    /// Its `show`, or `show`'s defaults when it isn't shown.
    pub fn shows(&self) -> &Show {
        static NOT_SHOWN: std::sync::LazyLock<Show> = std::sync::LazyLock::new(Show::default);
        self.show.as_ref().unwrap_or(&NOT_SHOWN)
    }

    /// An instance of a template.
    pub fn is_instance(&self) -> bool {
        self.template.is_some()
    }

    /// A template: it declares params, and isn't an instance.
    pub fn is_template(&self) -> bool {
        self.template.is_none() && !self.params.is_empty()
    }

    /// An abstract template: a required param with no default, so it's only
    /// shown through instances (composition spec §1).
    pub fn is_abstract(&self) -> bool {
        self.template.is_none() && self.params.values().any(ParamDef::needs_value)
    }

    /// An instance with its template's body (composition spec §2): the
    /// template's params, controls and bindings, with the instance's
    /// identity, params' bindings and `show`.
    pub fn instance_of(&self, template: &Component) -> Component {
        Component {
            id: self.id.clone(),
            name: self.name.clone(),
            slug: self.slug.clone(),
            template: self.template.clone(),
            params: template.params.clone(),
            param_bindings: self.param_bindings.clone(),
            controls: template.controls.clone(),
            bindings: template.bindings.clone(),
            children: template.children.clone(),
            state: template.state.clone(),
            actions: template.actions.clone(),
            events: template.events.clone(),
            show: self.show.clone(),
            items: self.items.clone(),
            for_each: self.for_each.clone(),
            item: self.item.clone(),
            ..Component::default()
        }
    }

    /// The component as the app keeps it: an instance with its template's
    /// body (composition spec §2), and its children at every depth as
    /// [`Part`]s (composition spec §8). `components` are the stored ones;
    /// a child whose template is missing or an instance is left out, and
    /// nesting stops at [`compose::MAX_DEPTH`].
    pub fn filled(&self, components: &BTreeMap<ComponentId, Component>) -> Component {
        let mut c = match self.template.as_ref().and_then(|t| components.get(t)) {
            Some(t) if !t.is_instance() => self.instance_of(t),
            _ => self.clone(),
        };
        c.lists.clear();
        c.parts.clear();
        c.shown_items.clear();
        if let (Some(for_each), None) = (&c.for_each, &c.item) {
            // A list of its own, whose items are shown components
            // (composition spec §4, §7.3).
            let list = List {
                id: c.id.clone(),
                home: c.home(),
                chain: Vec::new(),
                template: c.template.clone().unwrap_or_default(),
                for_each: for_each.clone(),
                outer: None,
                over: Vec::new(),
                overflow: Overflow::Clip,
            };
            let now = c.items.get(&c.id).cloned().unwrap_or_default();
            c.shown_items = now
                .items
                .iter()
                .map(|item| {
                    let key = compose::key_text(&item.key);
                    let mut shown = Component {
                        id: format!("{}[{key}]", c.id),
                        slug: format!("{}[{key}]", c.slug),
                        item: Some(ShownItem {
                            of: c.id.clone(),
                            slug: c.slug.clone(),
                            item: item.clone(),
                        }),
                        for_each: None,
                        items: BTreeMap::new(),
                        ..c.clone()
                    };
                    shown.expand_children(components);
                    shown
                })
                .collect();
            c.lists.push(list);
            return c;
        }
        c.expand_children(components);
        c
    }

    /// The shown components it is: itself, or with `forEach`, one per item.
    pub fn shown_all(&self) -> Vec<&Component> {
        if self.for_each.is_some() && self.item.is_none() {
            self.shown_items.iter().collect()
        } else {
            vec![self]
        }
    }

    /// The instances it's made inside: none for a plain component, or its
    /// instance of its template, with the item's key for an item.
    pub fn chain(&self) -> compose::InstanceChain {
        self.template
            .iter()
            .map(|t| compose::Link {
                template: t.clone(),
                instance: self.item.as_ref().map_or(&self.id, |i| &i.of).clone(),
                key: self.item.as_ref().map(|i| i.item.key.clone()),
            })
            .collect()
    }

    /// `item`, `index` and `key` for one item of a shown instance with
    /// `forEach`: in scope in its params and `show`.
    pub fn item_values(&self) -> Vec<(String, covalence_protocol::Value)> {
        self.item
            .as_ref()
            .map(|i| i.item.values())
            .unwrap_or_default()
    }

    /// Its children at every depth as parts, and lists (composition spec §8).
    fn expand_children(&mut self, components: &BTreeMap<ComponentId, Component>) {
        let c = self;
        let chain = c.chain();
        let controls: BTreeMap<String, String> = c
            .controls
            .iter()
            .map(|s| (s.id.clone(), s.id.clone()))
            .collect();
        let mut out = Expanded::default();
        expand(
            &Container {
                id: &c.id,
                home: &c.home(),
                params: c.params_at(),
                choices: choices(&c.params, &c.param_bindings),
                views: c.controls.iter().map(ControlView::from).collect(),
                controls: &controls,
                chain: &chain,
                item: None,
                state: !c.state.is_empty(),
            },
            &c.children,
            components,
            &c.items,
            &mut out,
        );
        c.parts = out.parts;
        c.lists = out.lists;
    }

    /// The `forEach` item input on `control` is made inside, if any: the
    /// deepest child's there (composition spec §8.2).
    pub fn item_at(&self, control: &str) -> Option<&compose::Item> {
        self.parts
            .iter()
            .filter(|p| p.controls.values().any(|c| c == control))
            .max_by_key(|p| p.chain.len())
            .and_then(|p| p.item.as_ref())
    }

    /// The instances input on `control` is made inside (composition spec
    /// §5, §7.2): the deepest child on it, or the component itself when it's
    /// an instance.
    pub fn chain_at(&self, control: &str) -> Option<compose::InstanceChain> {
        let deepest = self
            .parts
            .iter()
            .filter(|p| p.controls.values().any(|c| c == control))
            .max_by_key(|p| p.chain.len());
        match deepest {
            Some(part) => Some(part.chain.clone()),
            None => Some(self.chain()).filter(|c| !c.is_empty()),
        }
    }

    /// Its home in the state tree: `component.<slug>` (composition spec §1.1).
    /// One item of a shown instance with `forEach` is at
    /// `component.<slug>.items[<key>]` (composition spec §1.1).
    pub fn home(&self) -> StatePath {
        let root = crate::source::Root::Component.as_str();
        match &self.item {
            None => StatePath::new(root, vec![PathSegment::Key(self.slug.clone())]),
            Some(i) => StatePath::new(root, vec![PathSegment::Key(i.slug.clone())])
                .key("items")
                .child(i.item.key.clone()),
        }
    }

    /// Where its bindings, helpers and `show` find `params`: `<home>.params`,
    /// when it has params.
    pub fn params_at(&self) -> Option<StatePath> {
        (!self.params.is_empty()).then(|| self.home().key("params"))
    }

    /// `params` and `state` where its own state's sources and its owned
    /// flows are evaluated (composition spec §7.5).
    pub fn named(&self) -> Vec<(String, StatePath)> {
        named(
            self.params_at().as_ref(),
            &self.home(),
            !self.state.is_empty(),
        )
    }

    /// Its writable leaves' paths, which the flows it owns set.
    pub fn writable(&self) -> BTreeSet<String> {
        writable(&self.state)
    }

    /// Where its state is while it's shown (composition spec §7.5): its own,
    /// then each child's that declares any. None for a component that isn't
    /// shown, or a shown instance with `forEach`, which is its items.
    pub fn state_places(&self) -> Vec<StatePlace<'_>> {
        if self.show.is_none()
            || self.is_abstract()
            || (self.for_each.is_some() && self.item.is_none())
        {
            return Vec::new();
        }
        let own = (!self.state.is_empty()).then(|| StatePlace {
            id: &self.id,
            home: self.home(),
            state: &self.state,
            named: self.named(),
            values: self.item_values(),
        });
        own.into_iter()
            .chain(
                self.parts
                    .iter()
                    .filter(|p| !p.state.is_empty())
                    .map(|p| StatePlace {
                        id: &p.id,
                        home: p.home.clone(),
                        state: &p.state,
                        named: p.named(),
                        values: p.values.clone(),
                    }),
            )
            .collect()
    }

    /// Its computed state's cells, and its children's (prefix [`cell_prefix`]).
    pub fn state_cells(&self) -> Vec<crate::dataflow::CellDef> {
        self.state_places()
            .iter()
            .flat_map(StatePlace::cells)
            .collect()
    }

    /// Its own actions and the ones its kind takes (composition spec §7.5,
    /// core actions spec §3), as a manifest.
    pub fn manifest(&self) -> covalence_protocol::plugin::Manifest {
        let kind = crate::select::TargetKind::Component;
        let builtin = crate::core_conn::kind_manifest(kind)
            .map(|m| {
                m.actions
                    .iter()
                    .map(|a| serde_json::to_value(a).expect("an action encodes as JSON"))
                    .collect()
            })
            .unwrap_or_default();
        crate::custom_connection::declared_manifest(
            kind.as_str(),
            &self.name,
            &self.actions,
            &self.events,
            builtin,
        )
    }

    /// The cells its params are while it's shown (composition spec §1): one
    /// per param that's bound or has a default, at `<home>.params.<name>`.
    /// None for a component that isn't shown, or an abstract template,
    /// which is only shown through its instances.
    /// Its children's params are cells too, at `<child's home>.params`,
    /// reading their container's as `params` (composition spec §8).
    pub fn param_cells(&self) -> Vec<crate::dataflow::CellDef> {
        // A shown instance with `forEach` is shown through its items.
        if self.show.is_none()
            || self.is_abstract()
            || (self.for_each.is_some() && self.item.is_none())
        {
            return Vec::new();
        }
        let mut cells = compose::param_cells(
            &compose::param_prefix(&self.id, None),
            &self.home(),
            &compose::bound(&self.params, &self.param_bindings),
            &self.item_values(),
        );
        for part in &self.parts {
            let named: Vec<(String, StatePath)> = part
                .outer
                .iter()
                .map(|p| ("params".to_owned(), p.clone()))
                .chain(
                    part.outer_state
                        .iter()
                        .map(|h| ("state".to_owned(), h.clone())),
                )
                .collect();
            cells.extend(
                compose::param_cells(
                    &compose::param_prefix(&part.id, None),
                    &part.home,
                    &part.bound,
                    &part.values,
                )
                .into_iter()
                .map(|c| crate::dataflow::CellDef {
                    named: named.clone(),
                    ..c
                }),
            );
        }
        cells
    }

    /// Its bindings as the running core has them: on this component, with
    /// IDs of `<component>/<binding>`, and its `params` in scope.
    /// Its children's bindings are on its controls, each with an ID of
    /// `<child's ID>/<binding>` and its child's `params` (composition spec §8).
    pub fn runtime_bindings(&self) -> Vec<ControlBinding> {
        let params = self.params_at();
        // An item's helpers live under its home (composition spec §4).
        let state = (!self.state.is_empty()).then(|| self.home());
        let own = self.bindings.iter().map(|b| ControlBinding {
            id: binding_id(&self.id, &b.id),
            component: self.id.clone(),
            params: params.clone(),
            state: state.clone(),
            part: self.item.as_ref().map(|_| (self.home(), b.control.clone())),
            ..b.clone()
        });
        let parts = self.parts.iter().flat_map(|part| {
            part.bindings.iter().filter_map(move |b| {
                Some(ControlBinding {
                    id: binding_id(&part.id, &b.id),
                    component: self.id.clone(),
                    params: part.params_at.clone(),
                    state: (!part.state.is_empty()).then(|| part.home.clone()),
                    part: Some((part.home.clone(), b.control.clone())),
                    control: part.controls.get(&b.control)?.clone(),
                    ..b.clone()
                })
            })
        });
        own.chain(parts).collect()
    }

    pub fn control(&self, id: &str) -> Option<&ControlSpec> {
        self.controls.iter().find(|c| c.id == id)
    }
}

/// The paths of the writable leaves of `state`.
pub fn writable(state: &BTreeMap<String, StateCell>) -> BTreeSet<String> {
    state
        .iter()
        .filter(|(_, c)| c.is_writable())
        .map(|(k, _)| k.clone())
        .collect()
}

/// The component a target names (plugin protocol spec §13.9): a shown one,
/// an item of one (`<id>[<key>]`) or a child (`<id>/<slug>…`), with what
/// it declares, as the app keeps them. A child is its part.
pub enum Named<'a> {
    Shown(&'a Component),
    Part(&'a Component, &'a Part),
}

impl<'a> Named<'a> {
    pub fn find(id: &str, components: &'a BTreeMap<ComponentId, Component>) -> Option<Self> {
        if let Some(c) = components.get(id) {
            return Some(Named::Shown(c));
        }
        let base = id.split(['/', '[']).next()?;
        let c = components.get(base)?;
        for shown in c.shown_all() {
            if shown.id == id {
                return Some(Named::Shown(shown));
            }
            if let Some(p) = shown.parts.iter().find(|p| p.id == id) {
                return Some(Named::Part(shown, p));
            }
        }
        None
    }

    /// The template it's an instance of, if any.
    pub fn template(&self) -> Option<&'a str> {
        match self {
            Named::Shown(c) => c.template.as_deref(),
            Named::Part(_, p) => Some(&p.template),
        }
    }

    pub fn actions(&self) -> &'a BTreeMap<String, DeclaredAction> {
        match self {
            Named::Shown(c) => &c.actions,
            Named::Part(_, p) => &p.actions,
        }
    }
}

/// Where a child is placed: its container, as the shown component sees it.
struct Container<'a> {
    id: &'a str,
    home: &'a StatePath,
    params: Option<StatePath>,
    /// The components its params of kind `component` hold.
    choices: BTreeMap<String, ComponentId>,
    /// Its own controls, as a selector sees them: for `over`.
    views: Vec<ControlView>,
    /// The container's controls, to the shown component's.
    controls: &'a BTreeMap<String, String>,
    chain: &'a compose::InstanceChain,
    /// The `forEach` item it is, or is inside.
    item: Option<&'a compose::Item>,
    /// It declares state, which its children's params read as `state`.
    state: bool,
}

#[derive(Default)]
struct Expanded {
    parts: Vec<Part>,
    lists: Vec<List>,
}

/// The container's controls a `forEach` child's `over` picks, in order.
/// Expressions aren't resolved: saving refuses them.
fn over_ids(child: &Child, views: &[ControlView]) -> Vec<String> {
    child
        .over
        .as_ref()
        .and_then(|o| o.resolve(views, None).ok())
        .unwrap_or_default()
}

/// Adds `children` of `container`, and theirs, to `out`, depth first. A
/// child with `forEach` is a list, with a part per item in `items`.
fn expand(
    container: &Container<'_>,
    children: &BTreeMap<String, Child>,
    components: &BTreeMap<ComponentId, Component>,
    items: &BTreeMap<String, ListItems>,
    out: &mut Expanded,
) {
    if container.chain.len() >= compose::MAX_DEPTH {
        return;
    }
    for (slug, child) in children {
        let Some(template) = child
            .template
            .resolve(&container.choices)
            .and_then(|t| components.get(t))
            .filter(|t| !t.is_instance())
        else {
            continue;
        };
        let id = format!("{}/{slug}", container.id);
        let home = container.home.key("parts").key(slug);
        if let Some(for_each) = &child.for_each {
            expand_list(
                container, child, for_each, template, id, home, components, items, out,
            );
            continue;
        }
        let mut chain = container.chain.clone();
        chain.push(compose::Link {
            template: template.id.clone(),
            instance: id.clone(),
            key: None,
        });
        let controls: BTreeMap<String, String> = child
            .controls
            .iter()
            .filter_map(|(its, to)| Some((its.clone(), container.controls.get(to)?.clone())))
            .collect();
        let params_at = (!template.params.is_empty()).then(|| home.key("params"));
        out.parts.push(Part {
            id: id.clone(),
            template: template.id.clone(),
            home: home.clone(),
            chain: chain.clone(),
            bound: compose::bound(&template.params, &child.params),
            outer: container.params.clone(),
            params_at: params_at.clone(),
            controls: controls.clone(),
            bindings: template.bindings.clone(),
            item: container.item.cloned(),
            values: Vec::new(),
            outer_state: container.state.then(|| container.home.clone()),
            state: template.state.clone(),
            actions: template.actions.clone(),
            events: template.events.clone(),
        });
        expand(
            &Container {
                id: &id,
                home: &home,
                params: params_at,
                choices: choices(&template.params, &child.params),
                views: template.controls.iter().map(ControlView::from).collect(),
                controls: &controls,
                chain: &chain,
                item: container.item,
                state: !template.state.is_empty(),
            },
            &template.children,
            components,
            items,
            out,
        );
    }
}

/// A child with `forEach` (composition spec §8.2): a list, and a part per
/// item, at `<home>.items[<key>]`. Every item is an instance; those from
/// the scroll offset on take `over`'s controls in turn, and the rest have
/// none.
#[allow(clippy::too_many_arguments)]
fn expand_list(
    container: &Container<'_>,
    child: &Child,
    for_each: &compose::ForEach,
    template: &Component,
    id: String,
    home: StatePath,
    components: &BTreeMap<ComponentId, Component>,
    items: &BTreeMap<String, ListItems>,
    out: &mut Expanded,
) {
    let Some(spec) = template.controls.first() else {
        return;
    };
    let over: Vec<String> = over_ids(child, &container.views)
        .iter()
        .filter_map(|c| container.controls.get(c).cloned())
        .collect();
    let list = List {
        id: id.clone(),
        home: home.clone(),
        chain: container.chain.clone(),
        template: template.id.clone(),
        for_each: for_each.clone(),
        outer: container.params.clone(),
        over,
        overflow: child.overflow.unwrap_or_default(),
    };
    let now = items.get(&id).cloned().unwrap_or_default();
    let offset = now.offset.min(list.max_offset(now.items.len()));
    for (index, item) in now.items.iter().enumerate() {
        let item_id = format!("{id}[{}]", compose::key_text(&item.key));
        let item_home = home.key("items").child(item.key.clone());
        let mut chain = container.chain.clone();
        chain.push(compose::Link {
            template: template.id.clone(),
            instance: id.clone(),
            key: Some(item.key.clone()),
        });
        let controls: BTreeMap<String, String> = index
            .checked_sub(offset)
            .and_then(|at| list.over.get(at))
            .map(|c| BTreeMap::from([(spec.id.clone(), c.clone())]))
            .unwrap_or_default();
        let params_at = (!template.params.is_empty()).then(|| item_home.key("params"));
        out.parts.push(Part {
            id: item_id.clone(),
            template: template.id.clone(),
            home: item_home.clone(),
            chain: chain.clone(),
            bound: compose::bound(&template.params, &child.params),
            outer: container.params.clone(),
            params_at: params_at.clone(),
            controls: controls.clone(),
            bindings: template.bindings.clone(),
            item: Some(item.clone()),
            values: item.values(),
            outer_state: container.state.then(|| container.home.clone()),
            state: template.state.clone(),
            actions: template.actions.clone(),
            events: template.events.clone(),
        });
        expand(
            &Container {
                id: &item_id,
                home: &item_home,
                params: params_at,
                choices: choices(&template.params, &child.params),
                views: template.controls.iter().map(ControlView::from).collect(),
                controls: &controls,
                chain: &chain,
                item: Some(item),
                state: !template.state.is_empty(),
            },
            &template.children,
            components,
            items,
            out,
        );
    }
    out.lists.push(list);
}

/// What a component is checked against.
pub struct Context<'a> {
    /// Slugs other components have.
    pub taken_slugs: &'a BTreeSet<String>,
    /// Every surface's ID, for `show.on`.
    pub surfaces: &'a BTreeSet<String>,
    /// Every connection's ID, for its bindings.
    pub conns: &'a BTreeSet<crate::state::ConnId>,
    /// Compiles expressions.
    pub evaluator: &'a dyn crate::expr::Evaluator,
    /// The other shown components, for `ambiguousOrder`.
    pub others: &'a BTreeMap<ComponentId, Component>,
    /// Every component, instances with their templates' bodies: for an
    /// instance's template, and a template's instances.
    pub components: &'a BTreeMap<ComponentId, Component>,
    /// Every flow, by ID: an action's owned flow (composition spec §7.5).
    pub flows: &'a BTreeMap<String, crate::flow::Flow>,
}

/// Checks a component: its own fields ([`surface::validate_fields`]), each
/// binding as bindings spec §2.1 checks one, under `bindings`, with unique
/// IDs and at most one per control, and its params as a template's or an
/// instance's (composition spec §5). An instance is checked with its
/// template's body filled in ([`Component::instance_of`]); its bindings
/// were checked with the template.
pub fn validate(component: &Component, ctx: &Context<'_>) -> Report {
    let none = BTreeMap::new();
    let report = surface::validate_fields(
        component,
        &FieldContext {
            taken_slugs: ctx.taken_slugs,
            surfaces: ctx.surfaces,
            evaluator: ctx.evaluator,
            others: if component.show.is_some() {
                ctx.others
            } else {
                &none
            },
        },
    );
    let mut errors = report.errors;
    let mut warnings = report.warnings;
    if component.is_instance() {
        errors.extend(instance_problems(component, ctx));
        return Report { errors, warnings };
    }
    errors.extend(template_problems(component, ctx));
    errors.extend(children_problems(component, ctx));
    errors.extend(crate::custom_connection::declared_problems(
        &crate::custom_connection::Declares {
            id: &component.id,
            what: "component",
            params: &component.params,
            state: &component.state,
            actions: &component.actions,
            events: &component.events,
            reserved: RESERVED_STATE,
            controls: true,
        },
        &crate::custom_connection::Checks {
            conns: ctx.conns,
            flows: ctx.flows,
            evaluator: ctx.evaluator,
        },
    ));
    let components = BTreeMap::from([(component.id.clone(), component.clone())]);
    let mut ids = BTreeSet::new();
    for (i, b) in component.bindings.iter().enumerate() {
        let at = [key("bindings"), PathSegment::Index(i as i64)];
        if b.id.is_empty() {
            errors.push(prefixed(
                Problem::new(vec![key("id")], Code::Invalid, "a binding needs an id"),
                &at,
            ));
        } else if !ids.insert(b.id.as_str()) {
            errors.push(prefixed(
                Problem::new(
                    vec![key("id")],
                    Code::Invalid,
                    format!("{:?} is the ID of another binding", b.id),
                ),
                &at,
            ));
        }
        let taken: BTreeSet<(ComponentId, String)> = component
            .bindings
            .iter()
            .take(i)
            .map(|o| (component.id.clone(), o.control.clone()))
            .collect();
        let placed = ControlBinding {
            component: component.id.clone(),
            ..b.clone()
        };
        let report = binding::validate(
            &placed,
            &binding::Context {
                components: &components,
                conns: ctx.conns,
                taken: &taken,
                evaluator: ctx.evaluator,
            },
        );
        errors.extend(report.errors.into_iter().map(|p| prefixed(p, &at)));
        warnings.extend(report.warnings.into_iter().map(|p| prefixed(p, &at)));
    }
    Report { errors, warnings }
}

/// An instance (composition spec §1, §7.3): its template is a component
/// that isn't an instance, its bindings fit the template's params, and it's
/// shown, since a child is written inside its container.
fn instance_problems(component: &Component, ctx: &Context<'_>) -> Vec<Problem> {
    let mut errors = Vec::new();
    let id = component.template.as_deref().unwrap_or_default();
    let at = vec![key("template")];
    match ctx.components.get(id) {
        _ if id == component.id => errors.push(Problem::new(
            at,
            Code::RecursiveTemplate,
            "a component can't be an instance of itself",
        )),
        None => errors.push(Problem::new(
            at,
            Code::UnknownTemplate,
            format!("no component {id:?}"),
        )),
        Some(template) if template.is_instance() => errors.push(Problem::new(
            at,
            Code::TemplateIsInstance,
            format!(
                "{:?} is itself an instance; use its template, {:?}",
                template.name,
                template.template.as_deref().unwrap_or_default()
            ),
        )),
        Some(template) => {
            errors.extend(compose::check_bindings(
                &template.params,
                &component.param_bindings,
                component.for_each.is_some(),
            ));
            if let Some(for_each) = &component.for_each {
                errors.extend(shown_list_problems(for_each, template, ctx));
            }
            errors.extend(choice_problems(
                template,
                &component.param_bindings,
                ctx.components,
                ctx.evaluator,
                0,
            ));
            for (name, source) in &component.param_bindings {
                let mut here = vec![key("params"), key(name)];
                source.walk(&mut here, &mut |at, part| {
                    if let crate::source::Part::Expr(e) = part
                        && let Err(e) = ctx.evaluator.check(e)
                    {
                        errors.push(Problem::new(at.clone(), Code::ExprSyntax, e.message));
                    }
                });
            }
        }
    }
    if component.show.is_none() {
        errors.push(Problem::new(
            vec![key("show")],
            Code::Invalid,
            "an instance of a component is shown: one inside another component is a child, written in its container",
        ));
    }
    errors
}

/// A shown instance with `forEach` (composition spec §4): its list is
/// `items` of expressions that compile or targets that exist, and its
/// template has no child with `forEach` of its own.
fn shown_list_problems(
    for_each: &compose::ForEach,
    template: &Component,
    ctx: &Context<'_>,
) -> Vec<Problem> {
    let evaluator = ctx.evaluator;
    let mut errors = Vec::new();
    match &for_each.from {
        compose::ItemsFrom::Items(items) => {
            items.walk(
                &mut vec![key("forEach"), key("items")],
                &mut |at, part| match part {
                    crate::source::Part::Expr(e) => {
                        if let Err(e) = evaluator.check(e) {
                            errors.push(Problem::new(at.clone(), Code::ExprSyntax, e.message));
                        }
                    }
                    crate::source::Part::Ref(crate::source::Ref::Scope { scope, .. }) => {
                        errors.push(Problem::new(
                            at.clone(),
                            Code::NotInScope,
                            format!(
                                "{:?} isn't in scope where a shown component's list is",
                                scope.as_str()
                            ),
                        ));
                    }
                    _ => {}
                },
            );
        }
        compose::ItemsFrom::Targets(targets) => errors.extend(compose::targets_problems(
            targets,
            &|conn| ctx.conns.contains(conn),
            ctx.evaluator,
        )),
    }
    if let Some(k) = &for_each.key
        && let Err(e) = evaluator.check(k)
    {
        errors.push(Problem::new(
            vec![key("forEach"), key("key")],
            Code::ExprSyntax,
            e.message,
        ));
    }
    if template.children.values().any(|c| c.for_each.is_some()) {
        errors.push(Problem::new(
            vec![key("forEach")],
            Code::Unsupported,
            format!(
                "{:?} has a child with forEach, and lists inside a shown component's items aren't built yet",
                template.name
            ),
        ));
    }
    errors
}

/// Its children (composition spec §8): each names a component that isn't
/// an instance and fits where it's placed ([`child_problems`]), each
/// control is covered once, by a binding or a child (`duplicateControl`),
/// and the component doesn't contain itself (`recursiveTemplate`) or nest
/// more than 16 deep (`tooDeep`).
fn children_problems(component: &Component, ctx: &Context<'_>) -> Vec<Problem> {
    let mut errors = Vec::new();
    for (slug, child) in &component.children {
        let at = [key("children"), key(slug)];
        // The rest of its list is checked with its fit (`list_problems`).
        if let Some(compose::ForEach {
            from: compose::ItemsFrom::Targets(targets),
            ..
        }) = &child.for_each
        {
            for mut p in
                compose::targets_problems(targets, &|conn| ctx.conns.contains(conn), ctx.evaluator)
            {
                p.path = at.iter().cloned().chain(p.path).collect();
                errors.push(p);
            }
        }
        if !crate::flow::is_identifier(slug) {
            errors.push(Problem::new(
                at.to_vec(),
                Code::BadId,
                format!("child {slug:?} isn't a name"),
            ));
        }
        let here = [key("children"), key(slug), key("template")];
        let id = match &child.template {
            TemplateRef::Id(id) => id.as_str(),
            TemplateRef::Param { param } => {
                // What the param holds is checked where it's bound, and its
                // default below (composition spec §1.2).
                match component.params.get(param) {
                    Some(def) if compose::ParamKind::of(def) == compose::ParamKind::Component => {}
                    Some(_) => errors.push(Problem::new(
                        here.to_vec(),
                        Code::Invalid,
                        format!("param {param:?} doesn't hold a component: declare it with `kind: \"component\"`"),
                    )),
                    None => errors.push(Problem::new(
                        here.to_vec(),
                        Code::UnknownParam,
                        format!("the component has no param {param:?}"),
                    )),
                }
                continue;
            }
        };
        match ctx.components.get(id) {
            _ if id == component.id => errors.push(Problem::new(
                here.to_vec(),
                Code::RecursiveTemplate,
                "a component can't contain itself",
            )),
            None => errors.push(Problem::new(
                here.to_vec(),
                Code::UnknownTemplate,
                format!("no component {id:?}"),
            )),
            Some(t) if t.is_instance() => errors.push(Problem::new(
                here.to_vec(),
                Code::TemplateIsInstance,
                format!(
                    "{:?} is itself an instance; use its template, {:?}",
                    t.name,
                    t.template.as_deref().unwrap_or_default()
                ),
            )),
            Some(t) => errors.extend(
                child_problems(child, t, component, ctx.evaluator, ctx.components)
                    .into_iter()
                    .map(|p| prefixed(p, &at)),
            ),
        }
    }
    // The components its params hold by default fit where they're used.
    errors.extend(choice_problems(
        component,
        &BTreeMap::new(),
        ctx.components,
        ctx.evaluator,
        0,
    ));
    // Each control once (composition spec §7.1).
    let mut covered: BTreeMap<String, String> = component
        .bindings
        .iter()
        .map(|b| (b.control.clone(), format!("binding {:?}", b.id)))
        .collect();
    let views: Vec<ControlView> = component.controls.iter().map(ControlView::from).collect();
    for (slug, child) in &component.children {
        // A child with forEach owns every control of `over` (composition spec §8.2).
        let over: Vec<(Vec<PathSegment>, String)> = if child.for_each.is_some() {
            over_ids(child, &views)
                .into_iter()
                .map(|to| (vec![key("children"), key(slug), key("over")], to))
                .collect()
        } else {
            child
                .controls
                .iter()
                .map(|(its, to)| {
                    (
                        vec![key("children"), key(slug), key("controls"), key(its)],
                        to.clone(),
                    )
                })
                .collect()
        };
        for (at, to) in over {
            if let Some(by) = covered.get(&to) {
                errors.push(Problem::new(
                    at,
                    Code::DuplicateControl,
                    format!("{to} is already covered, by {by}"),
                ));
            } else {
                covered.insert(to, format!("child {slug:?}"));
            }
        }
    }
    if !component.id.is_empty() && !component.children.is_empty() {
        // Through params too: a child's template's default, and what a
        // child binds its template's params of kind `component` to
        // (composition spec §1.2).
        let get = |id: &str| {
            if id == component.id {
                Some(component)
            } else {
                ctx.components.get(id)
            }
        };
        let edges = |id: &str| -> Vec<String> {
            let Some(c) = get(id) else {
                return Vec::new();
            };
            let defaults = choices(&c.params, &BTreeMap::new());
            c.children
                .values()
                .flat_map(|ch| {
                    let t = ch.template.resolve(&defaults).map(str::to_owned);
                    let bound: Vec<String> = t
                        .as_deref()
                        .and_then(get)
                        .map(|t| choices(&t.params, &ch.params).into_values().collect())
                        .unwrap_or_default();
                    t.into_iter().chain(bound)
                })
                .collect()
        };
        if let Err((code, trail)) = compose::check_nesting(&component.id, &edges) {
            let names: Vec<String> = trail
                .iter()
                .map(|id| {
                    let name = if id == &component.id {
                        &component.name
                    } else {
                        ctx.components.get(id).map_or(id, |c| &c.name)
                    };
                    format!("{name:?}")
                })
                .collect();
            let message = if code == Code::TooDeep {
                format!(
                    "children nest at most {} deep: {}",
                    compose::MAX_DEPTH,
                    names.join(" → ")
                )
            } else {
                format!("it would contain itself: {}", names.join(" → "))
            };
            errors.push(Problem::new(vec![key("children")], code, message));
        }
    }
    errors
}

/// Whether a child fits where it's placed (composition spec §8), with
/// problems relative to the child: its params fit its template's, read in
/// its container's scope, and each of its template's controls is mapped
/// to one of the container's with the capabilities it needs.
pub fn child_problems(
    child: &Child,
    template: &Component,
    container: &Component,
    evaluator: &dyn crate::expr::Evaluator,
    components: &BTreeMap<ComponentId, Component>,
) -> Vec<Problem> {
    fit(child, template, container, evaluator, components, 0)
}

/// [`child_problems`], `depth` levels down from where the check started.
fn fit(
    child: &Child,
    template: &Component,
    container: &Component,
    evaluator: &dyn crate::expr::Evaluator,
    components: &BTreeMap<ComponentId, Component>,
    depth: usize,
) -> Vec<Problem> {
    let mut errors = compose::check_bindings_in(
        &template.params,
        &child.params,
        child.for_each.is_some(),
        Some(&container.params),
    );
    for (name, source) in &child.params {
        let mut here = vec![key("params"), key(name)];
        source.walk(&mut here, &mut |at, part| {
            if let crate::source::Part::Expr(e) = part
                && let Err(e) = evaluator.check(e)
            {
                errors.push(Problem::new(at.clone(), Code::ExprSyntax, e.message));
            }
        });
    }
    if let Some(for_each) = &child.for_each {
        errors.extend(list_problems(
            child, for_each, template, container, evaluator,
        ));
        errors.extend(choice_problems(
            template,
            &child.params,
            components,
            evaluator,
            depth,
        ));
        return errors;
    }
    for (field, has) in [
        ("over", child.over.is_some()),
        ("overflow", child.overflow.is_some()),
    ] {
        if has {
            errors.push(Problem::new(
                vec![key(field)],
                Code::Invalid,
                format!("`{field}` goes with `forEach`"),
            ));
        }
    }
    for spec in &template.controls {
        let Some(to) = child.controls.get(&spec.id) else {
            errors.push(Problem::new(
                vec![key("controls")],
                Code::UnmappedControl,
                format!("{:?}'s control {:?} isn't mapped", template.name, spec.id),
            ));
            continue;
        };
        let at = vec![key("controls"), key(&spec.id)];
        let Some(theirs) = container.control(to) else {
            errors.push(Problem::new(
                at,
                Code::UnknownControl,
                format!("the component doesn't list a control {to:?}"),
            ));
            continue;
        };
        let inputs = spec.inputs.iter().filter(|k| !theirs.inputs.contains(k));
        let outputs = spec.outputs.iter().filter(|k| !theirs.outputs.contains(k));
        let missing: Vec<String> = inputs
            .map(|k| format!("{k:?}").to_lowercase())
            .chain(outputs.map(|k| format!("{k:?}").to_lowercase()))
            .collect();
        if !missing.is_empty() {
            errors.push(Problem::new(
                at,
                Code::DoesNotFit,
                format!(
                    "{:?}'s {:?} needs {}, and {to} doesn't give {}",
                    template.name,
                    spec.id,
                    missing.join(", "),
                    if missing.len() == 1 { "it" } else { "them" }
                ),
            ));
        }
    }
    for its in child.controls.keys() {
        if template.control(its).is_none() {
            errors.push(Problem::new(
                vec![key("controls"), key(its)],
                Code::UnknownControl,
                format!("{:?} has no control {its:?}", template.name),
            ));
        }
    }
    errors.extend(choice_problems(
        template,
        &child.params,
        components,
        evaluator,
        depth,
    ));
    errors
}

/// A child with `forEach` (composition spec §8.2): its template has one
/// control, which every control `over` picks can take, and its list and
/// key are expressions that compile. Problems are relative to the child.
fn list_problems(
    child: &Child,
    for_each: &compose::ForEach,
    template: &Component,
    container: &Component,
    evaluator: &dyn crate::expr::Evaluator,
) -> Vec<Problem> {
    let mut errors = Vec::new();
    let mut syntax = |at: Vec<PathSegment>, e: &str| {
        if let Err(e) = evaluator.check(e) {
            errors.push(Problem::new(at, Code::ExprSyntax, e.message));
        }
    };
    match &for_each.from {
        compose::ItemsFrom::Items(items) => {
            items.walk(&mut vec![key("forEach"), key("items")], &mut |at, part| {
                if let crate::source::Part::Expr(e) = part {
                    syntax(at.clone(), e);
                }
            });
        }
        compose::ItemsFrom::Targets(_) => {}
    }
    if let Some(k) = &for_each.key {
        syntax(vec![key("forEach"), key("key")], k);
    }
    if let compose::ItemsFrom::Items(items) = &for_each.from {
        items.walk(&mut vec![key("forEach"), key("items")], &mut |at, part| {
            if let crate::source::Part::Ref(crate::source::Ref::Scope { scope, path }) = part
                && let Some((code, message)) =
                    crate::binding::scope_problem(*scope, path, &container.params)
            {
                errors.push(Problem::new(at.clone(), code, message));
            }
        });
    }
    if !child.controls.is_empty() {
        errors.push(Problem::new(
            vec![key("controls")],
            Code::Invalid,
            "a child with forEach takes the controls `over` picks, not `controls`",
        ));
    }
    let [spec] = template.controls.as_slice() else {
        errors.push(Problem::new(
            vec![key("template")],
            Code::BadInstance,
            format!(
                "a child with forEach puts one control on each item, and {:?} has {}",
                template.name,
                template.controls.len()
            ),
        ));
        return errors;
    };
    let Some(over) = &child.over else {
        errors.push(Problem::new(
            vec![key("over")],
            Code::Invalid,
            "a child with forEach needs `over`: the controls its items take",
        ));
        return errors;
    };
    if !over.exprs().is_empty() {
        errors.push(Problem::new(
            vec![key("over")],
            Code::Unsupported,
            "`over` names its controls: expressions in it aren't resolved",
        ));
    }
    for (path, issue) in over.problems(&|id| container.control(id).is_some()) {
        let mut at = vec![key("over")];
        at.extend(path);
        let (code, message) = match issue {
            crate::select::Issue::Unknown(m) => (Code::UnknownControl, m),
            crate::select::Issue::Bad(m) => (Code::Invalid, m),
        };
        errors.push(Problem::new(at, code, message));
    }
    let views: Vec<ControlView> = container.controls.iter().map(ControlView::from).collect();
    let picked = over_ids(child, &views);
    if picked.is_empty() {
        errors.push(Problem::new(
            vec![key("over")],
            Code::Invalid,
            "`over` picks none of the component's controls",
        ));
    }
    for to in &picked {
        let Some(theirs) = container.control(to) else {
            continue;
        };
        let missing: Vec<String> = spec
            .inputs
            .iter()
            .filter(|k| !theirs.inputs.contains(k))
            .map(|k| format!("{k:?}").to_lowercase())
            .chain(
                spec.outputs
                    .iter()
                    .filter(|k| !theirs.outputs.contains(k))
                    .map(|k| format!("{k:?}").to_lowercase()),
            )
            .collect();
        if !missing.is_empty() {
            errors.push(Problem::new(
                vec![key("over")],
                Code::DoesNotFit,
                format!(
                    "{:?}'s {:?} needs {}, and {to} doesn't give {}",
                    template.name,
                    spec.id,
                    missing.join(", "),
                    if missing.len() == 1 { "it" } else { "them" }
                ),
            ));
        }
    }
    errors
}

/// Whether the components `template`'s params hold, as `bindings` and
/// its defaults choose them, fit the children that use them (composition
/// spec §1.2): each is a component that isn't an instance, and fits each
/// child whose `template` is its param, at every depth. Problems are at
/// `params.<name>`, with `badInstance` for one that doesn't fit.
fn choice_problems(
    template: &Component,
    bindings: &BTreeMap<String, Source<Json>>,
    components: &BTreeMap<ComponentId, Component>,
    evaluator: &dyn crate::expr::Evaluator,
    depth: usize,
) -> Vec<Problem> {
    let mut out = Vec::new();
    if depth >= compose::MAX_DEPTH {
        return out;
    }
    for (param, id) in choices(&template.params, bindings) {
        let at = vec![key("params"), key(&param)];
        if id == template.id {
            // `recursiveTemplate`, from the nesting check.
            continue;
        }
        let chosen = match components.get(&id) {
            None => {
                out.push(Problem::new(
                    at,
                    Code::UnknownTemplate,
                    format!("no component {id:?}"),
                ));
                continue;
            }
            Some(c) if c.is_instance() => {
                out.push(Problem::new(
                    at,
                    Code::TemplateIsInstance,
                    format!(
                        "{:?} is itself an instance; use its template, {:?}",
                        c.name,
                        c.template.as_deref().unwrap_or_default()
                    ),
                ));
                continue;
            }
            Some(c) => c,
        };
        for (slug, child) in &template.children {
            if child.template.param() != Some(param.as_str()) {
                continue;
            }
            for p in fit(child, chosen, template, evaluator, components, depth + 1) {
                out.push(Problem::new(
                    at.clone(),
                    Code::BadInstance,
                    format!(
                        "{:?} doesn't fit child {slug:?}: {}",
                        chosen.name, p.message
                    ),
                ));
            }
        }
    }
    out
}

/// Where `id` is the component a param holds (composition spec §1.2): a
/// template's default, an instance's binding or a child's, each named.
pub fn chosen_in(id: &str, components: &BTreeMap<ComponentId, Component>) -> Vec<String> {
    let holds = |defs: &BTreeMap<String, ParamDef>, name: &str, source: &Source<Json>| {
        defs.get(name)
            .is_some_and(|d| compose::ParamKind::of(d) == compose::ParamKind::Component)
            && source.literal().and_then(Json::as_str) == Some(id)
    };
    let defs_of = |t: &str| components.get(t).map(|t| &t.params);
    let mut out = Vec::new();
    for c in components.values() {
        if let Some(t) = &c.template {
            for (name, source) in &c.param_bindings {
                if defs_of(t).is_some_and(|d| holds(d, name, source)) {
                    out.push(format!("{name:?} of {:?}", c.name));
                }
            }
            continue;
        }
        for (name, def) in &c.params {
            if def
                .default
                .as_ref()
                .is_some_and(|s| holds(&c.params, name, s))
            {
                out.push(format!("the default of {name:?} in {:?}", c.name));
            }
        }
        for (slug, child) in &c.children {
            let Some(defs) = child
                .template
                .resolve(&choices(&c.params, &c.param_bindings))
                .and_then(defs_of)
            else {
                continue;
            };
            for (name, source) in &child.params {
                if holds(defs, name, source) {
                    out.push(format!("{name:?} of {slug:?} in {:?}", c.name));
                }
            }
        }
    }
    out
}

/// Every component with a child of `template`, by name, with the child's
/// slug: they're its instances too (composition spec §5).
pub fn containers_of<'a>(
    template: &str,
    components: &'a BTreeMap<ComponentId, Component>,
) -> impl Iterator<Item = (&'a Component, &'a str, &'a Child)> {
    components
        .values()
        .filter(|c| !c.is_instance())
        .flat_map(move |c| {
            c.children
                .iter()
                .filter(move |(_, ch)| matches!(&ch.template, TemplateRef::Id(t) if t == template))
                .map(move |(slug, ch)| (c, slug.as_str(), ch))
        })
}

/// A template's params (composition spec §1): names, defaults that fit,
/// a shown template that can be shown by itself, and a change that every
/// instance still fits (`badInstance`).
fn template_problems(component: &Component, ctx: &Context<'_>) -> Vec<Problem> {
    let mut errors = Vec::new();
    for (name, def) in &component.params {
        let at = vec![key("params"), key(name)];
        if !crate::flow::is_identifier(name) {
            errors.push(Problem::new(
                at.clone(),
                Code::BadId,
                format!("param {name:?} isn't a name"),
            ));
        }
        match compose::ParamKind::of(def) {
            compose::ParamKind::Value => {}
            compose::ParamKind::Component => {
                // Which component it holds by default is checked with the
                // children that use it (composition spec §1.2).
                if def
                    .default
                    .as_ref()
                    .is_some_and(|d| !matches!(d.literal(), Some(Json::String(_))))
                {
                    let mut path = at.clone();
                    path.push(key("default"));
                    errors.push(Problem::new(
                        path,
                        Code::TemplateNotLiteral,
                        format!("{name:?} holds a component: its default is the component's ID, which doesn't follow state"),
                    ));
                }
                continue;
            }
            compose::ParamKind::Flow => {
                errors.push(Problem::new(
                    at.clone(),
                    Code::Unsupported,
                    "a component's params hold a value or a component; nothing in a component names a flow",
                ));
                continue;
            }
        }
        if let Some(value) = def.default.as_ref().and_then(Source::literal) {
            for m in crate::schema::check(&def.schema(), value) {
                let mut path = at.clone();
                path.push(key("default"));
                path.extend(m.path);
                errors.push(Problem::new(path, Code::BadValue, m.message));
            }
        }
    }
    if component.show.is_some()
        && let Some((name, _)) = component.params.iter().find(|(_, d)| d.needs_value())
    {
        errors.push(Problem::new(
            vec![key("show")],
            Code::UnboundParam,
            format!(
                "{name:?} is required and has no default, so this template is only shown through its instances: remove `show`, or give it a default"
            ),
        ));
    }
    if !component.id.is_empty() {
        let instances = ctx
            .components
            .values()
            .filter(|c| c.template.as_deref() == Some(component.id.as_str()));
        let mut broken = compose::broken_instances(
            &component.params,
            instances
                .clone()
                .map(|c| (c.name.as_str(), &c.param_bindings, false)),
        );
        for c in instances {
            let why: Vec<String> = choice_problems(
                component,
                &c.param_bindings,
                ctx.components,
                ctx.evaluator,
                0,
            )
            .into_iter()
            .map(|p| p.message)
            .collect();
            if !why.is_empty() {
                broken.push((c.name.clone(), why));
            }
        }
        // Children are instances too, and must still fit (composition spec §8).
        for (container, slug, child) in containers_of(&component.id, ctx.components) {
            if container.id == component.id {
                continue;
            }
            let why: Vec<String> =
                child_problems(child, component, container, ctx.evaluator, ctx.components)
                    .into_iter()
                    .map(|p| p.message)
                    .collect();
            if !why.is_empty() {
                broken.push((format!("{slug}, in {}", container.name), why));
            }
        }
        // Where a param holds it, it must still fit (composition spec §1.2).
        let mut all = ctx.components.clone();
        all.insert(component.id.clone(), component.clone());
        let none = BTreeMap::new();
        for t in all.values().filter(|t| {
            !t.is_instance()
                && t.id != component.id
                && t.children.values().any(|c| c.template.param().is_some())
        }) {
            let uses = std::iter::once((format!("the default in {}", t.name), &none))
                .chain(
                    all.values()
                        .filter(|i| i.template.as_deref() == Some(t.id.as_str()))
                        .map(|i| (i.name.clone(), &i.param_bindings)),
                )
                .chain(
                    containers_of(&t.id, &all)
                        .map(|(c, slug, ch)| (format!("{slug}, in {}", c.name), &ch.params)),
                );
            for (name, bindings) in uses {
                if !choices(&t.params, bindings)
                    .values()
                    .any(|id| id == &component.id)
                {
                    continue;
                }
                let why: Vec<String> = choice_problems(t, bindings, &all, ctx.evaluator, 0)
                    .into_iter()
                    .map(|p| p.message)
                    .collect();
                if !why.is_empty() {
                    broken.push((name, why));
                }
            }
        }
        if !broken.is_empty() {
            let list: Vec<String> = broken
                .iter()
                .map(|(name, why)| format!("{name:?} ({})", why.join("; ")))
                .collect();
            errors.push(Problem::new(
                vec![key("params")],
                Code::BadInstance,
                format!(
                    "this change would break {} instance{}: {}",
                    broken.len(),
                    if broken.len() == 1 { "" } else { "s" },
                    list.join(", ")
                ),
            ));
        }
    }
    errors
}

fn key(k: &str) -> PathSegment {
    PathSegment::Key(k.to_owned())
}

fn prefixed(mut p: Problem, base: &[PathSegment]) -> Problem {
    let mut path = base.to_vec();
    path.append(&mut p.path);
    p.path = path;
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::QuickJs;
    use serde_json::json;

    fn component(json: serde_json::Value) -> Component {
        Component::parse(&json).unwrap()
    }

    fn codes(report: &Report) -> Vec<(serde_json::Value, String)> {
        report
            .errors
            .iter()
            .map(|p| {
                (
                    serde_json::to_value(&p.path).unwrap(),
                    serde_json::to_value(p.code)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_owned(),
                )
            })
            .collect()
    }

    fn check(c: &Component) -> Report {
        let evaluator = QuickJs::default();
        validate(
            c,
            &Context {
                taken_slugs: &BTreeSet::new(),
                surfaces: &BTreeSet::new(),
                conns: &BTreeSet::new(),
                evaluator: &evaluator,
                others: &BTreeMap::new(),
                components: &BTreeMap::new(),
                flows: &BTreeMap::new(),
            },
        )
    }

    #[test]
    fn a_component_holds_its_bindings_and_shows_as_a_layer() {
        let c = component(json!({
            "id": "C", "name": "Cameras", "slug": "cams",
            "controls": [{ "id": "k0", "outputs": ["image"] }],
            "bindings": [{ "id": "b", "control": "k0", "props": { "label": "Hi" } }],
            "show": { "level": "over", "cascade": "through" }
        }));
        assert_eq!(
            (c.shows().level, c.shows().cascade),
            (Level::Over, Cascade::Through)
        );
        let runtime = c.runtime_bindings();
        assert_eq!(
            (runtime[0].id.as_str(), runtime[0].component.as_str()),
            ("C/b", "C")
        );
        assert_eq!(split_binding_id("C/b"), Some(("C", "b")));
        // Stored without the component it's in.
        assert!(
            serde_json::to_value(&c).unwrap()["bindings"][0]
                .get("component")
                .is_none()
        );
        assert!(check(&c).is_ok(), "{:?}", check(&c).errors);

        let used = Component { show: None, ..c };
        assert_eq!(used.shows(), &Show::default());
    }

    #[test]
    fn problems_name_show_and_bindings() {
        let c = component(json!({
            "id": "C", "name": "Cameras", "slug": "cams",
            "controls": [{ "id": "k0" }],
            "bindings": [
                { "id": "b", "control": "k0", "props": { "label": "Hi" } },
                { "id": "b", "control": "k9", "props": {} }
            ],
            "show": { "when": { "nav": "pop over" } }
        }));
        assert_eq!(
            codes(&check(&c)),
            [
                (json!(["show", "when", "nav"]), "invalid".into()),
                (json!(["bindings", 0, "props", "label"]), "noOutput".into()),
                (json!(["bindings", 1, "id"]), "invalid".into()),
                (json!(["bindings", 1, "control"]), "unknownControl".into()),
            ]
        );
        let bad = Component::parse(&json!({ "name": "x", "controls": [],
            "bindings": [{ "id": "b", "control": "k0", "props": { "glow": 1 } }] }));
        assert_eq!(
            serde_json::to_value(&bad.unwrap_err()[0].path).unwrap(),
            json!(["bindings", 0, "props", "glow"])
        );
    }

    #[test]
    fn an_instance_is_its_identity_params_and_show_over_its_template() {
        let template = component(json!({
            "id": "T", "name": "Camera page", "slug": "cameraPage",
            "controls": [{ "id": "k0", "outputs": ["image"] }],
            "params": { "camera": { "type": "string", "default": "Cam A" } },
            "bindings": [{ "id": "b", "control": "k0",
                "props": { "label": { "ref": { "scope": "params", "path": ["camera"] } } } }],
        }));
        assert!(template.is_template() && !template.is_abstract());
        assert!(check(&template).is_ok(), "{:?}", check(&template).errors);
        // Not shown, so it has no param cells.
        assert!(template.param_cells().is_empty());

        let stored = json!({
            "id": "B", "name": "Cam B", "slug": "camB", "template": "T",
            "params": { "camera": "Cam B" }, "show": {},
        });
        let instance = component(stored.clone()).instance_of(&template);
        assert_eq!(instance.controls, template.controls);
        assert_eq!(serde_json::to_value(&instance).unwrap(), stored);
        let runtime = instance.runtime_bindings();
        assert_eq!(runtime[0].id, "B/b");
        assert_eq!(
            runtime[0].named(),
            [("params".to_owned(), instance.home().key("params"))]
        );
        let cells = instance.param_cells();
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].home, instance.home().key("params").key("camera"));

        let bad = Component::parse(&json!({
            "name": "x", "template": "T", "controls": [], "show": {},
        }));
        assert!(bad.is_err());
    }

    #[test]
    fn show_names_its_own_params() {
        let c = component(json!({
            "id": "C", "name": "Cam", "slug": "cam", "controls": [],
            "params": { "camera": { "type": "string", "default": "Cam A" } },
            "show": { "when": { "while": { "ref": { "scope": "params", "path": ["cam"] } } } },
        }));
        assert_eq!(
            codes(&check(&c)),
            [(
                json!(["show", "when", "while", "ref"]),
                "unknownParam".into()
            )]
        );
        let plain = component(json!({
            "id": "P", "name": "Plain", "slug": "plain", "controls": [],
            "show": { "rank": { "ref": { "scope": "params", "path": ["n"] } } },
        }));
        assert_eq!(
            codes(&check(&plain)),
            [(json!(["show", "rank", "ref"]), "notInScope".into())]
        );
    }

    #[test]
    fn a_child_made_of_a_param_is_checked_against_what_the_param_holds() {
        let evaluator = QuickJs::default();
        let dial = component(json!({
            "id": "D", "name": "Dial", "slug": "dial",
            "controls": [{ "id": "key", "inputs": ["relative"] }],
        }));
        let components = BTreeMap::from([("D".to_owned(), dial)]);
        let strip = |params: serde_json::Value, template: serde_json::Value| {
            component(json!({
                "id": "S", "name": "Strip", "slug": "strip",
                "controls": [{ "id": "rec", "inputs": ["momentary"] }],
                "params": params,
                "children": { "rec": { "template": template, "controls": { "key": "rec" } } },
            }))
        };
        let check = |c: &Component| {
            codes(&validate(
                c,
                &Context {
                    taken_slugs: &BTreeSet::new(),
                    surfaces: &BTreeSet::new(),
                    conns: &BTreeSet::new(),
                    evaluator: &evaluator,
                    others: &BTreeMap::new(),
                    components: &components,
                    flows: &BTreeMap::new(),
                },
            ))
        };
        let held = json!({ "param": "recordKey" });
        assert_eq!(
            check(&strip(json!({}), held.clone())),
            [(
                json!(["children", "rec", "template"]),
                "unknownParam".into()
            )]
        );
        assert_eq!(
            check(&strip(
                json!({ "recordKey": { "type": "string" } }),
                held.clone()
            )),
            [(json!(["children", "rec", "template"]), "invalid".into())]
        );
        // Its default must fit, and be an ID.
        assert_eq!(
            check(&strip(
                json!({ "recordKey": { "kind": "component", "default": "D" } }),
                held.clone()
            )),
            [(json!(["params", "recordKey"]), "badInstance".into())]
        );
        assert_eq!(
            check(&strip(
                json!({ "recordKey": { "kind": "component", "default": "X" } }),
                held.clone()
            )),
            [(json!(["params", "recordKey"]), "unknownTemplate".into())]
        );
        assert_eq!(
            check(&strip(
                json!({ "recordKey": { "kind": "component", "default": { "expr": "'D'" } } }),
                held.clone()
            )),
            [(
                json!(["params", "recordKey", "default"]),
                "templateNotLiteral".into()
            )]
        );
        // With no default, it's checked where it's bound.
        assert!(
            check(&strip(
                json!({ "recordKey": { "kind": "component", "required": true } }),
                held.clone()
            ))
            .is_empty()
        );
        let flow = strip(json!({ "then": { "kind": "flow" } }), json!("D"));
        assert!(check(&flow).contains(&(json!(["params", "then"]), "unsupported".into())));
    }
}
