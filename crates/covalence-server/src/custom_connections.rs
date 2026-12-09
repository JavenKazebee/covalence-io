//! Custom connections over HTTP, and their life in the running core
//! (composition spec §6).
//!
//! `/custom-connections` has every entity type's five routes. A custom connection's alias
//! is a state root like a connection's: its params and state are cells
//! under it, and `connected` is a cell at `sys.connections.<id>`. Its
//! actions come to [`App::invoke_custom_connection`] from the core, which journals
//! and gates them as `internal`, and each runs a flow the custom connection owns.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::RwLock;

use covalence_core::compose;
use covalence_core::core_conn::{CoreCall, CoreResult, error};
use covalence_core::custom_connection::{self, CustomConnection};
use covalence_core::expr::{self, Scope};
use covalence_core::flow::{self, Report};
use covalence_core::source::Eval;
use covalence_core::state::StatePath;
use covalence_protocol::{ErrorCode, Value};
use serde_json::Value as JsonValue;

use crate::entity::EntityKind;
use crate::{App, SaveError, read};

impl EntityKind for CustomConnection {
    const TYPE: &'static str = custom_connection::ENTITY;
    const NAME: &'static str = "custom connection";
    const KEY: &'static str = "customConnection";
    const PATH: &'static str = "/custom-connections";
    type Context = ();

    fn parse(json: &JsonValue) -> Result<CustomConnection, Vec<flow::Problem>> {
        CustomConnection::parse(json)
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn id_mut(&mut self) -> &mut String {
        &mut self.id
    }

    fn all(app: &App) -> &RwLock<BTreeMap<String, CustomConnection>> {
        &app.custom_connections
    }

    fn context(_: &App) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }

    /// Composition spec §6, with an alias no other connection has.
    fn check(&mut self, app: &App, _: &()) -> Report {
        let custom_connections = read(&app.custom_connections).clone();
        // A `forEach` instance keeps its items until they're listed again.
        if let Some(old) = custom_connections.get(&self.id) {
            self.items = old.items.clone();
            self.part_items = old.part_items.clone();
        }
        *self = self.filled(&custom_connections);
        let taken: BTreeSet<String> = app
            .conns()
            .values()
            .map(|c| c.alias.clone())
            .chain(
                custom_connections
                    .values()
                    .filter(|c| c.id != self.id)
                    .map(|c| c.alias.clone()),
            )
            .collect();
        custom_connection::validate(
            self,
            &custom_connection::Context {
                custom_connections: &custom_connections,
                conns: &app.conns().keys().cloned().collect(),
                taken_aliases: &taken,
                valid_alias: &crate::is_valid_alias,
                flows: &read(&app.flows),
                evaluator: app.evaluator.as_ref(),
            },
        )
    }

    /// Its cells, its alias and what `sys.connections` says of it; its
    /// instances take a template's new body.
    fn apply(&self, app: &App) -> Result<(), SaveError> {
        let mut all = read(&app.custom_connections).clone();
        all.insert(self.id.clone(), self.clone());
        let instances: Vec<CustomConnection> = all
            .values()
            .filter(|c| c.template.as_deref() == Some(self.id.as_str()))
            .map(|c| c.filled(&all))
            .collect();
        for c in &instances {
            all.insert(c.id.clone(), c.clone());
        }
        crate::write(&app.custom_connections).insert(self.id.clone(), self.clone());
        for c in &instances {
            crate::write(&app.custom_connections).insert(c.id.clone(), c.clone());
        }
        app.run_custom_connection(self);
        for c in &instances {
            app.run_custom_connection(c);
        }
        // Those with a part of it, at any depth, take its new body
        // (composition spec §6.8).
        let containers: Vec<&CustomConnection> = all
            .values()
            .filter(|c| c.id != self.id && !instances.iter().any(|i| i.id == c.id))
            .filter(|c| {
                c.nodes(&all)
                    .iter()
                    .any(|n| n.part.is_some() && n.template.as_deref() == Some(self.id.as_str()))
            })
            .collect();
        for c in containers {
            app.run_custom_connection(c);
        }
        app.sync_aliases();
        // Its parts run their templates' flows too (composition spec §6.8).
        let owners: BTreeSet<String> = read(&app.custom_connections).keys().cloned().collect();
        app.place_custom_connection_flows(&owners.iter().map(String::as_str).collect());
        Ok(())
    }

    /// A `forEach` instance lists its items (composition spec §6.4).
    fn stored(app: &App) -> Result<(), SaveError> {
        app.sync_lists(None)
    }

    fn unapply(id: &str, app: &App) -> Result<(), SaveError> {
        // With its items, if it had any.
        let gone = read(&app.connection_ids_of)
            .get(id)
            .cloned()
            .unwrap_or_default();
        for conn in gone.iter().map(String::as_str).chain([id]) {
            app.dataflow
                .replace(&compose::param_prefix(conn, None), Vec::new(), None);
            app.dataflow
                .replace(&CustomConnection::cell_prefix(conn), Vec::new(), None);
            app.forget_conn_state(conn);
        }
        crate::write(&app.connection_ids_of).remove(id);
        app.sync_aliases();
        // An instance's runs of its template's flows end with it.
        let owners: BTreeSet<String> = read(&app.custom_connections).keys().cloned().collect();
        app.place_custom_connection_flows(&owners.iter().map(String::as_str).collect());
        Ok(())
    }

    /// A template with instances stays until they're deleted (composition
    /// spec §5).
    fn deletable(app: &App, id: &str) -> Result<(), String> {
        let instances: Vec<String> = read(&app.custom_connections)
            .values()
            .filter(|c| c.template.as_deref() == Some(id))
            .map(|c| format!("{:?}", c.name))
            .collect();
        if instances.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "it's the template of {}; delete {} first",
                instances.join(", "),
                if instances.len() == 1 { "it" } else { "them" }
            ))
        }
    }
}

impl App {
    /// Places again the flows the custom connections in `owners` own (composition spec §6.2).
    pub(crate) fn place_custom_connection_flows(&self, owners: &BTreeSet<&str>) {
        let flows = read(&self.flows).clone();
        let components = read(&self.components).clone();
        let custom_connections = read(&self.custom_connections).clone();
        crate::flows::place_owned(
            &self.runtime,
            owners,
            &flows,
            &components,
            &custom_connections,
        );
    }

    /// Makes the running core match one custom connection: the params' and state's
    /// cells of each connection it is, itself or its items, and none for
    /// the ones it was and isn't (composition spec §6.4).
    pub(crate) fn run_custom_connection(&self, c: &CustomConnection) {
        let now = c.connections(&read(&self.custom_connections));
        let ids: Vec<String> = now.iter().map(|c| c.id.clone()).collect();
        let before = crate::write(&self.connection_ids_of)
            .insert(c.id.clone(), ids.clone())
            .unwrap_or_default();
        for gone in before.iter().chain([&c.id]).filter(|id| !ids.contains(id)) {
            self.dataflow
                .replace(&compose::param_prefix(gone, None), Vec::new(), None);
            self.dataflow
                .replace(&CustomConnection::cell_prefix(gone), Vec::new(), None);
            crate::write(&self.writable_of).remove(gone);
            self.forget_conn_state(gone);
        }
        for conn in &now {
            let (params, cells) = conn.cells();
            self.dataflow
                .replace(&compose::param_prefix(&conn.id, None), params, None);
            self.dataflow
                .replace(&CustomConnection::cell_prefix(&conn.id), cells, None);
            let before = crate::write(&self.writable_of)
                .remove(&conn.id)
                .unwrap_or_default();
            let now = sync_writable(self.core.shared(), conn, &before);
            crate::write(&self.writable_of).insert(conn.id.clone(), now);
        }
    }

    /// Every custom connection that runs, items of `forEach` instances
    /// and parts included, by ID.
    pub(crate) fn custom_connection_conns(&self) -> BTreeMap<String, CustomConnection> {
        let all = read(&self.custom_connections);
        all.values()
            .flat_map(|c| c.connections(&all))
            .map(|c| (c.id.clone(), c))
            .collect()
    }

    /// Carries out one of a custom connection's actions (composition spec §6.2) by
    /// running the flow it owns for it.
    pub(crate) async fn invoke_custom_connection(&self, call: CoreCall) -> CoreResult {
        let c = call
            .target
            .as_conn()
            .and_then(|conn| self.custom_connection_conns().remove(conn))
            .ok_or_else(|| {
                error(
                    ErrorCode::NotConnected,
                    "unknownConnection",
                    format!("no custom connection {}", call.target),
                )
            })?;
        self.guard_custom_connection_call(&call)?;
        let Some(action) = c.actions.get(&call.action) else {
            return Err(error(
                ErrorCode::InvalidParams,
                "unknownAction",
                format!("{} has no action {:?}", c.alias, call.action),
            ));
        };
        let flow = action.flow.clone();
        let owner = covalence_core::flow::runtime::Owner::custom_connection(&c);
        let payload = Value::Map(vec![
            ("kind".into(), "action".into()),
            ("conn".into(), c.id.as_str().into()),
            ("call".into(), call.call.as_str().into()),
        ]);
        self.run_owned_action(&owner, &c.alias, payload, &call, &flow)
            .await
    }

    /// Carries out one of a component's own actions (composition spec
    /// §7.5) by running the flow it owns for that instance: a shown
    /// component, an item of one, or a child by its identity. `None` when
    /// it declares no such action, which may be one its kind takes.
    pub(crate) async fn invoke_component(&self, call: &CoreCall) -> Option<CoreResult> {
        use covalence_core::component::Named;
        use covalence_core::flow::runtime::Owner;
        let (owner, flow, name) = {
            let components = read(&self.components);
            let named = Named::find(&call.target.id, &components)?;
            let action = named.actions().get(&call.action)?;
            let (owner, name) = match named {
                Named::Shown(c) => (Owner::of(c), c.name.clone()),
                Named::Part(c, p) => (Owner::part(c, p), p.id.clone()),
            };
            (owner, action.flow.clone(), name)
        };
        if let Err(e) = self.guard_custom_connection_call(call) {
            return Some(Err(e));
        }
        let payload = Value::Map(vec![
            ("kind".into(), "action".into()),
            ("component".into(), call.target.id.as_str().into()),
            ("call".into(), call.call.as_str().into()),
        ]);
        Some(
            self.run_owned_action(&owner, &name, payload, call, &flow)
                .await,
        )
    }

    /// The loop guard for declared actions, a custom connection's or a
    /// component's (composition spec §6.6, §7.5, flows spec §8.6): an
    /// action whose request descends, through `cause`, from a request for
    /// the same action on the same target is `loop`, and one made inside
    /// more than [`compose::MAX_DEPTH`] such actions is `tooDeep`. A loop
    /// through an owned flow is the runtime's to block.
    fn guard_custom_connection_call(
        &self,
        call: &CoreCall,
    ) -> Result<(), covalence_protocol::ProtocolError> {
        use covalence_core::journal::Record;
        const LONGEST: usize = 4096;
        let journal = &self.core.shared().journal;
        let custom_connections = self.custom_connection_ids();
        let mut next = journal
            .get(call.requested)
            .ok()
            .flatten()
            .and_then(|e| e.cause);
        let mut depth = 0;
        for _ in 0..LONGEST {
            let Some(seq) = next else { break };
            let Ok(Some(entry)) = journal.get(seq) else {
                break;
            };
            if let Record::ActionRequested(r) = &entry.record
                && (r.target.kind == covalence_core::select::TargetKind::Component
                    || r.target
                        .as_conn()
                        .is_some_and(|c| custom_connections.contains(c)))
            {
                if r.target == call.target && r.action == call.action {
                    return Err(error(
                        ErrorCode::ActionFailed,
                        "loop",
                        format!(
                            "{:?} on {} ends up invoking itself",
                            call.action, call.target
                        ),
                    ));
                }
                depth += 1;
                if depth >= compose::MAX_DEPTH {
                    return Err(error(
                        ErrorCode::ActionFailed,
                        "tooDeep",
                        format!(
                            "{:?} on {} is made inside more than {} custom connection actions",
                            call.action,
                            call.target,
                            compose::MAX_DEPTH
                        ),
                    ));
                }
            }
            next = entry.cause;
        }
        Ok(())
    }

    /// An action that runs an owned flow (composition spec §6.2, §7.5): a
    /// run of the owner's slot of it, with `input` the action's params and
    /// `trigger` `payload`, `{kind: "action", conn | component, call}`,
    /// caused by the action's request. Its outputs are the result, and a
    /// failed run the error. `who` names the owner in messages.
    async fn run_owned_action(
        &self,
        owner: &covalence_core::flow::runtime::Owner,
        who: &str,
        payload: Value,
        call: &CoreCall,
        flow: &str,
    ) -> CoreResult {
        use covalence_core::flow::runtime::{FireOutcome, RunPhase, owned_slot};
        let slot = owned_slot(flow, owner);
        let inputs: BTreeMap<String, JsonValue> = match expr::to_json(&call.params) {
            JsonValue::Object(map) => map.into_iter().collect(),
            _ => BTreeMap::new(),
        };
        let fired = self
            .runtime
            .fire_action(&slot, call.origin.clone(), inputs, call.requested, payload)
            .map_err(|e| error(ErrorCode::ActionFailed, "actionFailed", e.to_string()))?;
        let run = match fired.outcome {
            FireOutcome::Started(run) | FireOutcome::Queued(run) => run,
            FireOutcome::Blocked(reason) => {
                return Err(error(
                    ErrorCode::ActionFailed,
                    "busy",
                    format!("{who}'s {:?} didn't start: {reason:?}", call.action),
                ));
            }
        };
        let info = self.runtime.finished(&run).await.ok_or_else(|| {
            error(
                ErrorCode::Internal,
                "internal",
                format!("run {run} finished out of sight"),
            )
        })?;
        match info.status {
            RunPhase::Ok => Ok(Some(expr::json_to_value(
                &info.outputs.unwrap_or_else(|| serde_json::json!({})),
            ))),
            // The gate suppressed a step, in simulate mode or by a lock: the
            // action did what the gate let it, as a plugin's would
            // (composition spec §6.2).
            RunPhase::Failed if info.error.as_ref().is_some_and(|e| e.code == "suppressed") => {
                Ok(None)
            }
            RunPhase::Failed => {
                let e = info.error;
                let (code, message) = e
                    .map(|e| (e.code, e.message))
                    .unwrap_or_else(|| ("failed".into(), "its flow failed".into()));
                Err(error(ErrorCode::ActionFailed, &code, message))
            }
            _ => Err(error(
                ErrorCode::ActionFailed,
                "cancelled",
                format!("{who}'s {:?} was cancelled", call.action),
            )),
        }
    }

    /// Every alias, connections' and custom connections', to its ID.
    pub(crate) fn aliases(&self) -> BTreeMap<String, String> {
        let mut aliases = crate::alias_map(&self.conns());
        for c in read(&self.custom_connections).values().filter(|c| c.runs()) {
            aliases.insert(c.alias.clone(), c.id.clone());
        }
        aliases
    }

    /// Custom connections that run, as target selectors see them.
    pub(crate) fn custom_connection_views(&self) -> Vec<covalence_core::select::TargetView> {
        self.custom_connection_conns()
            .into_values()
            .map(|c| covalence_core::select::TargetView {
                kind: covalence_core::select::TargetKind::Connection,
                id: c.id.clone(),
                plugin: custom_connection::PLUGIN.into(),
                template: c.template.clone(),
            })
            .collect()
    }

    /// Custom connections that run, as connections' IDs.
    pub(crate) fn custom_connection_ids(&self) -> BTreeSet<String> {
        self.custom_connection_conns().into_keys().collect()
    }
}

/// Re-emits custom connections' events (composition spec §6.3): each event its
/// `from` picks, of a name it lists and passing its `filter`, is journaled
/// again at the custom connection's alias, `<alias>:<id>`, with `cause` → the event
/// and the custom connection's instance. A custom connection never hears its own events.
pub(crate) fn spawn_events(app: &std::sync::Arc<App>) {
    let weak = std::sync::Arc::downgrade(app);
    let mut feed = app.core.shared().journal.subscribe();
    tokio::spawn(async move {
        loop {
            let entry = match feed.recv().await {
                Ok(entry) => entry,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(
                        "custom connections missed {n} journal entries; their events may be missing"
                    );
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            };
            let covalence_core::journal::Record::Event(event) = &entry.record else {
                continue;
            };
            let Some(app) = weak.upgrade() else {
                return;
            };
            app.reemit(&entry, event);
        }
    });
}

impl App {
    fn reemit(
        &self,
        entry: &covalence_core::journal::Entry,
        event: &covalence_core::journal::EventRecord,
    ) {
        use covalence_core::flow::runtime::{Seen, source_matches};
        use covalence_core::journal::{EventRecord, NewEntry, Origin, Record};
        let emitters: Vec<Emitter> = self
            .emitters()
            .into_iter()
            .filter(|e| {
                let own = match e.target.as_conn() {
                    Some(conn) => event.conn.as_ref() == Some(conn),
                    None => event.target.as_ref() == Some(&e.target),
                };
                !own
            })
            .collect();
        if emitters.is_empty() {
            return;
        }
        let aliases = self.aliases();
        let roots = self.state_roots();
        let view = event.conn.as_ref().and_then(|conn| {
            let mut views = crate::target_views(&self.conns());
            views.extend(self.custom_connection_views());
            views.into_iter().find(|v| &v.id == conn)
        });
        let path = covalence_core::text_path::format(
            roots
                .get(&event.path.conn)
                .map_or(event.path.conn.as_str(), String::as_str),
            &event.path.path,
        );
        for c in emitters {
            let named = &c.named;
            for (id, e) in &c.events {
                if !e.event.contains(&event.event) {
                    continue;
                }
                let from = match &c.owner {
                    Some(owner) => owner.source(&e.from),
                    None => e.from.clone(),
                };
                let scope = Scope {
                    named,
                    ..Scope::new(&self.core.shared().state, &aliases)
                };
                let mut eval = Eval::new(&scope, self.evaluator.as_ref());
                let seen = Seen {
                    instance: entry.instance.as_ref(),
                    owner: c.owner.as_ref().map(|o| o.component.as_str()),
                };
                let Some((captures, source)) =
                    source_matches(&from, event, &aliases, &mut eval, view.clone(), seen)
                else {
                    continue;
                };
                let mut trigger: Vec<(Value, Value)> = vec![
                    ("path".into(), path.as_str().into()),
                    ("event".into(), event.event.as_str().into()),
                ];
                if let Some(p) = &event.payload {
                    trigger.push(("payload".into(), p.clone()));
                }
                if let Some(c) = captures {
                    trigger.push((
                        "captures".into(),
                        Value::Array(c.into_iter().map(Value::from).collect()),
                    ));
                }
                if let Some(t) = source {
                    trigger.push((
                        "source".into(),
                        covalence_core::expr::json_to_value(&t.to_json()),
                    ));
                }
                let trigger = Value::Map(trigger);
                let scope = Scope {
                    named,
                    trigger: Some(&trigger),
                    ..Scope::new(&self.core.shared().state, &aliases)
                };
                if let Some(filter) = &e.filter {
                    let evaluation =
                        expr::Evaluator::evaluate(self.evaluator.as_ref(), filter, &scope);
                    match evaluation.value {
                        Ok(v) if expr::truthy(v.as_ref()) => {}
                        Ok(_) => continue,
                        Err(err) => {
                            tracing::warn!(target = %c.target, event = %id, "an event's filter failed: {err}");
                            continue;
                        }
                    }
                }
                let payload = match &e.payload {
                    None => event.payload.clone(),
                    Some(source) => match Eval::new(&scope, self.evaluator.as_ref()).nested(source)
                    {
                        Ok(v) => v.map(|v| expr::json_to_value(&v)),
                        Err(err) => {
                            tracing::warn!(target = %c.target, event = %id, "an event's payload failed: {err}");
                            continue;
                        }
                    },
                };
                let record = EventRecord {
                    conn: c.target.as_conn().cloned(),
                    target: c.target.as_conn().is_none().then(|| c.target.clone()),
                    ..EventRecord::at(c.home.clone(), id.as_str(), payload)
                };
                let chain = c.chain.clone();
                let new = NewEntry::new(Origin::system(), Record::Event(record))
                    .cause(entry.seq)
                    .instance((!chain.is_empty()).then_some(chain));
                if let Err(err) = self.core.shared().journal.append(new) {
                    tracing::error!(target = %c.target, "cannot journal an event: {err}");
                }
            }
        }
    }
}

/// What re-emits events (composition spec §6.3, §7.5): a custom connection
/// that runs, or a shown component or child of one that declares events.
struct Emitter {
    target: covalence_core::select::Target,
    home: StatePath,
    chain: compose::InstanceChain,
    /// `params` and `state` in its events' sources.
    named: Vec<(String, StatePath)>,
    events: BTreeMap<String, custom_connection::DeclaredEvent>,
    /// A component's: its `{controls}` are its own, on the shown component.
    owner: Option<covalence_core::flow::runtime::Owner>,
}

impl App {
    fn emitters(&self) -> Vec<Emitter> {
        use covalence_core::flow::runtime::Owner;
        use covalence_core::select::{Target, TargetKind};
        let mut out: Vec<Emitter> = self
            .custom_connection_conns()
            .into_values()
            .filter(|c| !c.events.is_empty())
            .map(|c| Emitter {
                target: Target::conn(c.id.clone()),
                home: c.home(),
                chain: c.chain(),
                named: c.named(),
                events: c.events.clone(),
                owner: None,
            })
            .collect();
        let components = read(&self.components);
        for shown in components
            .values()
            .filter(|c| c.show.is_some() && !c.is_abstract())
            .flat_map(|c| c.shown_all())
        {
            if !shown.events.is_empty() {
                out.push(Emitter {
                    target: Target::new(TargetKind::Component, shown.id.clone()),
                    home: shown.home(),
                    chain: shown.chain(),
                    named: shown.named(),
                    events: shown.events.clone(),
                    owner: Some(Owner::of(shown)),
                });
            }
            for part in shown.parts.iter().filter(|p| !p.events.is_empty()) {
                out.push(Emitter {
                    target: Target::new(TargetKind::Component, part.id.clone()),
                    home: part.home.clone(),
                    chain: part.chain.clone(),
                    named: part.named(),
                    events: part.events.clone(),
                    owner: Some(Owner::part(shown, part)),
                });
            }
        }
        out
    }
}

/// Gives a connection's writable state its values (composition spec §6.1)
/// with [`sync_leaves`]. Returns its writable paths.
pub(crate) fn sync_writable(
    shared: &covalence_core::Shared,
    conn: &CustomConnection,
    before: &BTreeSet<String>,
) -> BTreeSet<String> {
    let writable: Vec<_> = conn
        .state
        .iter()
        .filter(|(_, c)| c.is_writable())
        .map(|(path, c)| (conn.state_home(path), c))
        .collect();
    let leaves: BTreeSet<StatePath> = conn.state.keys().map(|p| conn.state_home(p)).collect();
    let before: BTreeSet<StatePath> = before.iter().map(|p| conn.state_home(p)).collect();
    sync_leaves(shared, &writable, &leaves, &before);
    conn.writable()
}

/// Gives writable state its values (composition spec §6.1, §7.5): a leaf
/// keeps a value that still fits its schema, as a cell does through an
/// edit (dataflow §5.4), or else gets its `initial`, and a place that was
/// writable in `before` and is no leaf in `leaves` now is cleared. Returns
/// the writable places.
pub(crate) fn sync_leaves(
    shared: &covalence_core::Shared,
    writable: &[(StatePath, &covalence_core::custom_connection::StateCell)],
    leaves: &BTreeSet<StatePath>,
    before: &BTreeSet<StatePath>,
) -> BTreeSet<StatePath> {
    let now: BTreeSet<StatePath> = writable.iter().map(|(p, _)| p.clone()).collect();
    for gone in before.difference(&now) {
        if !leaves.contains(gone) {
            crate::variables::clear(shared, gone);
        }
    }
    for (home, cell) in writable {
        let current = shared
            .state
            .value(home)
            .map(|v| covalence_core::expr::to_json(&v));
        let fits = cell
            .schema
            .as_ref()
            .is_none_or(|s| covalence_core::dataflow::fits(current.as_ref(), s));
        if current.is_some() && fits {
            continue;
        }
        match &cell.initial {
            Some(initial) => crate::variables::patch(
                shared,
                home,
                covalence_core::expr::json_to_value(initial),
                None,
            ),
            None => crate::variables::clear(shared, home),
        }
    }
    now
}
