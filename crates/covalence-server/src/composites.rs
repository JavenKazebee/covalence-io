//! Composite connections over HTTP, and their life in the running core
//! (composition spec §6).
//!
//! `/composites` has every entity type's five routes. A composite's alias
//! is a state root like a connection's: its params and state are cells
//! under it, and `connected` is a cell at `sys.connections.<id>`. Its
//! actions come to [`App::invoke_composite`] from the core, which journals
//! and gates them as `internal`; a `forward` action requests its own action
//! on another target, caused by the composite's.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::RwLock;

use covalence_core::compose;
use covalence_core::composite::{self, Composite};
use covalence_core::core_conn::{CoreCall, CoreResult, error};
use covalence_core::engine::ActionRequest;
use covalence_core::expr::{self, Scope};
use covalence_core::flow::{self, Report};
use covalence_core::gate::Verdict;
use covalence_core::source::Eval;
use covalence_protocol::{ErrorCode, Value};
use serde_json::Value as JsonValue;

use crate::entity::EntityKind;
use crate::{App, SaveError, read};

impl EntityKind for Composite {
    const TYPE: &'static str = composite::ENTITY;
    const NAME: &'static str = "composite";
    const PATH: &'static str = "/composites";
    type Context = ();

    fn parse(json: &JsonValue) -> Result<Composite, Vec<flow::Problem>> {
        Composite::parse(json)
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn id_mut(&mut self) -> &mut String {
        &mut self.id
    }

    fn all(app: &App) -> &RwLock<BTreeMap<String, Composite>> {
        &app.composites
    }

    fn context(_: &App) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }

    /// Composition spec §6, with an alias no other connection has.
    fn check(&mut self, app: &App, _: &()) -> Report {
        let composites = read(&app.composites).clone();
        // A `forEach` instance keeps its items until they're listed again.
        if let Some(old) = composites.get(&self.id) {
            self.items = old.items.clone();
        }
        *self = self.filled(&composites);
        let taken: BTreeSet<String> = app
            .conns()
            .values()
            .map(|c| c.alias.clone())
            .chain(
                composites
                    .values()
                    .filter(|c| c.id != self.id)
                    .map(|c| c.alias.clone()),
            )
            .collect();
        composite::validate(
            self,
            &composite::Context {
                composites: &composites,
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
        let mut all = read(&app.composites).clone();
        all.insert(self.id.clone(), self.clone());
        let instances: Vec<Composite> = all
            .values()
            .filter(|c| c.template.as_deref() == Some(self.id.as_str()))
            .map(|c| c.filled(&all))
            .collect();
        app.run_composite(self);
        for c in instances {
            app.run_composite(&c);
            crate::write(&app.composites).insert(c.id.clone(), c);
        }
        crate::write(&app.composites).insert(self.id.clone(), self.clone());
        app.sync_aliases();
        app.place_composite_flows(
            &[self.id.as_str()]
                .into_iter()
                .chain(self.template.as_deref())
                .collect(),
        );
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
                .replace(&Composite::cell_prefix(conn), Vec::new(), None);
            app.forget_conn_state(conn);
        }
        crate::write(&app.connection_ids_of).remove(id);
        app.sync_aliases();
        // An instance's runs of its template's flows end with it.
        let owners: BTreeSet<String> = read(&app.composites).keys().cloned().collect();
        app.place_composite_flows(&owners.iter().map(String::as_str).collect());
        Ok(())
    }

    /// A template with instances stays until they're deleted (composition
    /// spec §5).
    fn deletable(app: &App, id: &str) -> Result<(), String> {
        let instances: Vec<String> = read(&app.composites)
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
    /// Places again the flows the composites in `owners` own (composition spec §6.2).
    pub(crate) fn place_composite_flows(&self, owners: &BTreeSet<&str>) {
        let flows = read(&self.flows).clone();
        let components = read(&self.components).clone();
        let composites = read(&self.composites).clone();
        crate::flows::place_owned(&self.runtime, owners, &flows, &components, &composites);
    }

    /// Makes the running core match one composite: the params' and state's
    /// cells of each connection it is, itself or its items, and none for
    /// the ones it was and isn't (composition spec §6.4).
    pub(crate) fn run_composite(&self, c: &Composite) {
        let now = c.connections();
        let ids: Vec<String> = now.iter().map(|c| c.id.clone()).collect();
        let before = crate::write(&self.connection_ids_of)
            .insert(c.id.clone(), ids.clone())
            .unwrap_or_default();
        for gone in before.iter().chain([&c.id]).filter(|id| !ids.contains(id)) {
            self.dataflow
                .replace(&compose::param_prefix(gone, None), Vec::new(), None);
            self.dataflow
                .replace(&Composite::cell_prefix(gone), Vec::new(), None);
            self.forget_conn_state(gone);
        }
        for conn in &now {
            let (params, cells) = conn.cells();
            self.dataflow
                .replace(&compose::param_prefix(&conn.id, None), params, None);
            self.dataflow
                .replace(&Composite::cell_prefix(&conn.id), cells, None);
        }
    }

    /// Every composite connection that runs, items of `forEach` instances
    /// included, by ID.
    pub(crate) fn composite_conns(&self) -> BTreeMap<String, Composite> {
        read(&self.composites)
            .values()
            .flat_map(Composite::connections)
            .map(|c| (c.id.clone(), c))
            .collect()
    }

    /// Carries out one of a composite's actions (composition spec §6.2): a
    /// `forward` requests its action on its target, with `params` (the
    /// composite's) and `input` (the action's params) in scope, caused by
    /// the composite's request and made inside its instance.
    pub(crate) async fn invoke_composite(&self, call: CoreCall) -> CoreResult {
        let c = self.composite_conns().remove(&call.conn).ok_or_else(|| {
            error(
                ErrorCode::NotConnected,
                "unknownConnection",
                format!("no composite {}", call.conn),
            )
        })?;
        self.guard_composite_call(&call)?;
        let Some(action) = c.actions.get(&call.action) else {
            return Err(error(
                ErrorCode::InvalidParams,
                "unknownAction",
                format!("{} has no action {:?}", c.alias, call.action),
            ));
        };
        if let Some(flow) = &action.flow {
            return self.run_composite_flow(&c, &call, flow).await;
        }
        let Some(forward) = &action.forward else {
            return Err(error(
                ErrorCode::InvalidParams,
                "invalid",
                "an action has one of `forward` or `flow`",
            ));
        };
        let (conn, params) = {
            let aliases = self.aliases();
            let named = c.named();
            let scope = Scope {
                named: &named,
                input: Some(&call.params),
                ..Scope::new(&self.core.shared().state, &aliases)
            };
            let mut eval = Eval::new(&scope, self.evaluator.as_ref());
            let failed = |what: &str, e: expr::ExprError| {
                error(ErrorCode::ActionFailed, "exprError", format!("{what}: {e}"))
            };
            let target = eval
                .nested(&forward.target)
                .map_err(|e| failed("its target", e))?;
            let named = match &target {
                Some(JsonValue::String(s)) => Some(s.clone()),
                Some(JsonValue::Object(o)) => {
                    o.get("conn").and_then(JsonValue::as_str).map(str::to_owned)
                }
                _ => None,
            }
            .ok_or_else(|| {
                error(
                    ErrorCode::ActionFailed,
                    "no_target",
                    format!("{}'s {:?} has no target", c.alias, call.action),
                )
            })?;
            let conn = aliases.get(&named).cloned().unwrap_or(named);
            let mut params: Vec<(Value, Value)> = Vec::new();
            for (name, s) in &forward.params {
                if let Some(v) = eval.nested(s).map_err(|e| failed(name, e))? {
                    params.push((Value::from(name.as_str()), expr::json_to_value(&v)));
                }
            }
            (conn, params)
        };
        if let Some(wanted) = &forward.constraint {
            let ok = ["plugin", "template"].into_iter().all(|field| {
                wanted
                    .get(field)
                    .and_then(JsonValue::as_str)
                    .is_none_or(|w| {
                        let at = Composite::sys_path(&conn).key(field);
                        self.core
                            .shared()
                            .state
                            .value(&at)
                            .as_ref()
                            .and_then(Value::as_str)
                            == Some(w)
                    })
            });
            if !ok {
                return Err(error(
                    ErrorCode::ActionFailed,
                    "no_target",
                    format!(
                        "{conn} isn't what {}'s {:?} forwards to",
                        c.alias, call.action
                    ),
                ));
            }
        }
        let mut request = ActionRequest::new(
            call.origin,
            conn,
            forward.action.clone(),
            Value::Map(params),
        );
        request.cause = Some(call.requested);
        request.run = call.run;
        request.instance = Some(c.chain()).filter(|chain| !chain.is_empty());
        let outcome = self
            .core
            .request_action(request)
            .await
            .map_err(|e| error(ErrorCode::ActionFailed, "actionFailed", e.to_string()))?;
        match (outcome.verdict, outcome.result) {
            (Verdict::Dispatch, Some(result)) => result,
            // Suppressed in simulate mode, or refused by the gate: the
            // composite's action did what the gate let it.
            _ => Ok(None),
        }
    }

    /// The loop guard for composite actions (composition spec §6.6, flows
    /// spec §8.6): an action whose request descends, through `cause`, from
    /// a request for the same action on the same composite is `loop`, and
    /// one made inside more than [`compose::MAX_DEPTH`] composite actions is
    /// `tooDeep`. A loop through an owned flow is the runtime's to block.
    fn guard_composite_call(
        &self,
        call: &CoreCall,
    ) -> Result<(), covalence_protocol::ProtocolError> {
        use covalence_core::journal::Record;
        const LONGEST: usize = 4096;
        let journal = &self.core.shared().journal;
        let composites = self.composite_ids();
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
                && composites.contains(&r.conn)
            {
                if r.conn == call.conn && r.action == call.action {
                    return Err(error(
                        ErrorCode::ActionFailed,
                        "loop",
                        format!("{:?} on {} ends up invoking itself", call.action, call.conn),
                    ));
                }
                depth += 1;
                if depth >= compose::MAX_DEPTH {
                    return Err(error(
                        ErrorCode::ActionFailed,
                        "tooDeep",
                        format!(
                            "{:?} on {} is made inside more than {} composite actions",
                            call.action,
                            call.conn,
                            compose::MAX_DEPTH
                        ),
                    ));
                }
            }
            next = entry.cause;
        }
        Ok(())
    }

    /// An action that runs an owned flow (composition spec §6.2): a run of
    /// the composite's slot of it, with `input` the action's params and
    /// `trigger` `{kind: "action", conn, call}`, caused by the composite's
    /// request. Its outputs are the result, and a failed run the error.
    async fn run_composite_flow(&self, c: &Composite, call: &CoreCall, flow: &str) -> CoreResult {
        use covalence_core::flow::runtime::{FireOutcome, Owner, RunPhase, owned_slot};
        let slot = owned_slot(flow, &Owner::composite(c));
        let inputs: BTreeMap<String, JsonValue> = match expr::to_json(&call.params) {
            JsonValue::Object(map) => map.into_iter().collect(),
            _ => BTreeMap::new(),
        };
        let payload = Value::Map(vec![
            ("kind".into(), "action".into()),
            ("conn".into(), c.id.as_str().into()),
            ("call".into(), call.call.as_str().into()),
        ]);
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
                    format!("{}'s {:?} didn't start: {reason:?}", c.alias, call.action),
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
                format!("{}'s {:?} was cancelled", c.alias, call.action),
            )),
        }
    }

    /// Every alias, connections' and composites', to its ID.
    pub(crate) fn aliases(&self) -> BTreeMap<String, String> {
        let mut aliases = crate::alias_map(&self.conns());
        for c in read(&self.composites).values().filter(|c| c.runs()) {
            aliases.insert(c.alias.clone(), c.id.clone());
        }
        aliases
    }

    /// Composites that run, as target selectors see them.
    pub(crate) fn composite_views(&self) -> Vec<covalence_core::select::TargetView> {
        self.composite_conns()
            .into_values()
            .map(|c| covalence_core::select::TargetView {
                conn: c.id.clone(),
                plugin: composite::PLUGIN.into(),
                template: c.template.clone(),
            })
            .collect()
    }

    /// Composites that run, as connections' IDs.
    pub(crate) fn composite_ids(&self) -> BTreeSet<String> {
        self.composite_conns().into_keys().collect()
    }
}

/// Re-emits composites' events (composition spec §6.3): each event its
/// `from` picks, of a name it lists and passing its `filter`, is journaled
/// again at the composite's alias, `<alias>:<id>`, with `cause` → the event
/// and the composite's instance. A composite never hears its own events.
pub(crate) fn spawn_events(app: &std::sync::Arc<App>) {
    let weak = std::sync::Arc::downgrade(app);
    let mut feed = app.core.shared().journal.subscribe();
    tokio::spawn(async move {
        loop {
            let entry = match feed.recv().await {
                Ok(entry) => entry,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(
                        "composites missed {n} journal entries; their events may be missing"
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
        let composites: Vec<Composite> = self
            .composite_conns()
            .into_values()
            .filter(|c| !c.events.is_empty() && event.conn.as_deref() != Some(c.id.as_str()))
            .collect();
        if composites.is_empty() {
            return;
        }
        let aliases = self.aliases();
        let roots = self.state_roots();
        let view = event.conn.as_ref().and_then(|conn| {
            let mut views = crate::target_views(&self.conns());
            views.extend(self.composite_views());
            views.into_iter().find(|v| &v.conn == conn)
        });
        let path = covalence_core::text_path::format(
            roots
                .get(&event.path.conn)
                .map_or(event.path.conn.as_str(), String::as_str),
            &event.path.path,
        );
        for c in composites {
            let named = c.named();
            for (id, e) in &c.events {
                if !e.event.contains(&event.event) {
                    continue;
                }
                let scope = Scope {
                    named: &named,
                    ..Scope::new(&self.core.shared().state, &aliases)
                };
                let mut eval = Eval::new(&scope, self.evaluator.as_ref());
                let seen = Seen {
                    instance: entry.instance.as_ref(),
                    owner: None,
                };
                let Some((captures, source)) =
                    source_matches(&e.from, event, &aliases, &mut eval, view.clone(), seen)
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
                        Value::Map(vec![("conn".into(), t.conn.as_str().into())]),
                    ));
                }
                let trigger = Value::Map(trigger);
                let scope = Scope {
                    named: &named,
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
                            tracing::warn!(composite = %c.alias, event = %id, "an event's filter failed: {err}");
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
                            tracing::warn!(composite = %c.alias, event = %id, "an event's payload failed: {err}");
                            continue;
                        }
                    },
                };
                let record = EventRecord {
                    conn: Some(c.id.clone()),
                    ..EventRecord::at(c.home(), id.as_str(), payload)
                };
                let chain = c.chain();
                let new = NewEntry::new(Origin::system(), Record::Event(record))
                    .cause(entry.seq)
                    .instance((!chain.is_empty()).then_some(chain));
                if let Err(err) = self.core.shared().journal.append(new) {
                    tracing::error!(composite = %c.alias, "cannot journal an event: {err}");
                }
            }
        }
    }
}
