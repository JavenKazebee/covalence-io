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
        Ok(())
    }

    fn unapply(id: &str, app: &App) -> Result<(), SaveError> {
        app.dataflow
            .replace(&compose::param_prefix(id, None), Vec::new(), None);
        app.dataflow
            .replace(&Composite::cell_prefix(id), Vec::new(), None);
        app.forget_conn_state(id);
        app.sync_aliases();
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
    /// Makes the running core match one composite: its params' and state's cells.
    fn run_composite(&self, c: &Composite) {
        let (params, cells) = c.cells();
        self.dataflow
            .replace(&compose::param_prefix(&c.id, None), params, None);
        self.dataflow
            .replace(&Composite::cell_prefix(&c.id), cells, None);
        if !c.runs() {
            self.forget_conn_state(&c.id);
        }
    }

    /// Carries out one of a composite's actions (composition spec §6.2): a
    /// `forward` requests its action on its target, with `params` (the
    /// composite's) and `input` (the action's params) in scope, caused by
    /// the composite's request and made inside its instance.
    pub(crate) async fn invoke_composite(&self, call: CoreCall) -> CoreResult {
        let c = read(&self.composites)
            .get(&call.conn)
            .cloned()
            .filter(Composite::runs)
            .ok_or_else(|| {
                error(
                    ErrorCode::NotConnected,
                    "unknownConnection",
                    format!("no composite {}", call.conn),
                )
            })?;
        let Some(action) = c.actions.get(&call.action) else {
            return Err(error(
                ErrorCode::InvalidParams,
                "unknownAction",
                format!("{} has no action {:?}", c.alias, call.action),
            ));
        };
        let Some(forward) = &action.forward else {
            return Err(error(
                ErrorCode::InvalidParams,
                "unsupported",
                "an action that runs an owned flow isn't built yet",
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

    /// Every alias, connections' and composites', to its ID.
    pub(crate) fn aliases(&self) -> BTreeMap<String, String> {
        let mut aliases = crate::alias_map(&self.conns());
        for c in read(&self.composites).values().filter(|c| c.runs()) {
            aliases.insert(c.alias.clone(), c.id.clone());
        }
        aliases
    }

    /// Composites that run, as connections' IDs.
    pub(crate) fn composite_ids(&self) -> BTreeSet<String> {
        read(&self.composites)
            .values()
            .filter(|c| c.runs())
            .map(|c| c.id.clone())
            .collect()
    }
}
