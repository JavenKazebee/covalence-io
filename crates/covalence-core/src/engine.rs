//! The core: ties the journal, state tree, output gate and host together.
//!
//! An action goes `action.requested` → gate (`action.dispatched` or
//! `action.suppressed`) → `action.invoke` → `action.result`. Both the gate's
//! verdict and the result point their `cause` at the request, so `why` on the
//! result reaches whatever caused the request.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock, RwLockReadGuard};
use std::time::Instant;

use covalence_protocol::action::ActionInvoke;
use covalence_protocol::connection::ConnMode;
use covalence_protocol::plugin::Effect;
use covalence_protocol::{ErrorCode, ProtocolError, Value};

use crate::Shared;
use crate::core_conn::{self, CORE, CoreActions, CoreCall, TargetInfo};
use crate::gate::{GateInput, OutputGate, Verdict};
use crate::host::{Host, HostConfig};
use crate::journal::{
    ActionRequestedRecord, ActionResultRecord, JournalError, NewEntry, Origin, Record, Seq,
};
use crate::select::Target;
use crate::state::ConnId;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("unknown connection {0}")]
    UnknownConnection(ConnId),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

#[derive(Clone, Debug)]
pub struct ActionRequest {
    pub origin: Origin,
    /// The entry that caused this request, if any.
    pub cause: Option<Seq>,
    pub run: Option<String>,
    /// The instances it was made inside (composition spec §5).
    pub instance: Option<crate::compose::InstanceChain>,
    pub target: Target,
    pub action: String,
    pub params: Value,
    /// Milliseconds.
    pub deadline: Option<u32>,
    /// The term the request was made under; defaults to the current term.
    pub term: Option<u32>,
}

impl ActionRequest {
    /// A request of a connection's action.
    pub fn new(
        origin: Origin,
        conn: impl Into<ConnId>,
        action: impl Into<String>,
        params: Value,
    ) -> Self {
        ActionRequest::to(origin, Target::conn(conn), action, params)
    }

    /// A request of an action of any kind of target.
    pub fn to(origin: Origin, target: Target, action: impl Into<String>, params: Value) -> Self {
        ActionRequest {
            origin,
            cause: None,
            run: None,
            instance: None,
            target,
            action: action.into(),
            params,
            deadline: None,
            term: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActionOutcome {
    pub call: String,
    /// The `action.requested` entry.
    pub requested: Seq,
    pub verdict: Verdict,
    /// The `action.result` entry, if the action was dispatched.
    pub result_seq: Option<Seq>,
    /// What the host answered, if the action was dispatched.
    pub result: Option<Result<Option<Value>, ProtocolError>>,
}

/// Carries out action requests: the [`Core`], or a stand-in in tests. The
/// flow runtime requests actions through this.
pub trait Actions: Send + Sync + 'static {
    fn request_action(
        &self,
        req: ActionRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ActionOutcome, CoreError>> + Send + '_>>;

    /// The JSON Schema for an action's params, from its plugin's manifest, so
    /// params computed by expressions can be checked before the request
    /// (flow spec §8.3). `None` when it isn't known; the plugin still checks.
    fn params_schema<'a>(
        &'a self,
        _conn: &'a str,
        _action: &'a str,
    ) -> Pin<Box<dyn Future<Output = Option<serde_json::Value>> + Send + 'a>> {
        Box::pin(async { None })
    }

    /// A surface, component or flow, if there's one by that ID, so a target
    /// that follows state is checked before it's requested (plugin protocol
    /// spec §13.9).
    fn describe(&self, target: &Target) -> Option<TargetInfo> {
        let _ = target;
        None
    }
}

impl Actions for Core {
    fn request_action(
        &self,
        req: ActionRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ActionOutcome, CoreError>> + Send + '_>> {
        Box::pin(Core::request_action(self, req))
    }

    fn describe(&self, target: &Target) -> Option<TargetInfo> {
        self.core_actions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()?
            .describe(target)
    }
}

pub struct Core {
    shared: Shared,
    gate: RwLock<OutputGate>,
    host: Host,
    /// Carries out `core` actions, once the server has set it.
    core_actions: RwLock<Option<Arc<dyn CoreActions>>>,
}

impl Core {
    /// Starts the core and its plugin host. Must be called inside a tokio runtime.
    pub fn start(shared: Shared, host: HostConfig) -> Self {
        let host = Host::start(host, shared.clone());
        Core {
            shared,
            gate: RwLock::new(OutputGate::default()),
            host,
            core_actions: RwLock::new(None),
        }
    }

    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    pub fn gate(&self) -> RwLockReadGuard<'_, OutputGate> {
        self.gate.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Sets what carries out `core` actions (core actions §1).
    pub fn set_core_actions(&self, actions: Arc<dyn CoreActions>) {
        *self.core_actions.write().unwrap_or_else(|e| e.into_inner()) = Some(actions);
    }

    pub fn set_simulate(&self, simulate: bool) {
        self.gate
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .simulate = simulate;
    }

    /// Journals the request, passes it through the output gate and, if it is
    /// dispatched, invokes it and journals the result.
    pub async fn request_action(&self, req: ActionRequest) -> Result<ActionOutcome, CoreError> {
        let journal = &self.shared.journal;
        // A surface's, component's or flow's actions are built in and say
        // what they change in their manifest (core actions spec §4); a
        // custom connection's are carried out in-process too, and are
        // `internal` (composition spec §6.2). `core` always exists and is
        // always connected, with no actions.
        let handler = self
            .core_actions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let (in_process, conn_mode, effect) = match req.target.as_conn() {
            None => {
                let effect = core_conn::action_def(req.target.kind, &req.action)
                    .map_or(Effect::Internal, |a| a.effect());
                (true, ConnMode::Live, effect)
            }
            Some(conn) if conn == CORE => (true, ConnMode::Live, Effect::Internal),
            Some(conn) if handler.as_ref().is_some_and(|h| h.handles(conn)) => {
                (true, ConnMode::Live, Effect::Internal)
            }
            Some(conn) => {
                let mode = self
                    .host
                    .conn_mode(conn)
                    .ok_or_else(|| CoreError::UnknownConnection(conn.clone()))?;
                (
                    false,
                    mode,
                    self.host.action_effect(conn, &req.action).await,
                )
            }
        };
        let origin = req.origin.clone();
        let term = req.term.unwrap_or_else(|| journal.term());
        let call = ulid::Ulid::generate().to_string();
        let requested = journal
            .append(
                NewEntry::new(
                    req.origin,
                    Record::ActionRequested(ActionRequestedRecord {
                        call: call.clone(),
                        target: req.target.clone(),
                        action: req.action.clone(),
                        params: req.params.clone(),
                        deadline: req.deadline,
                    }),
                )
                .cause(req.cause)
                .run(req.run.clone())
                .instance(req.instance.clone()),
            )?
            .seq;
        let input = GateInput {
            call: &call,
            requested,
            run: req.run.as_deref(),
            conn_mode,
            effect,
            term,
        };
        let verdict = self.gate().pass(journal, &input)?.0;
        let mut outcome = ActionOutcome {
            call: call.clone(),
            requested,
            verdict,
            result_seq: None,
            result: None,
        };
        if verdict != Verdict::Dispatch {
            return Ok(outcome);
        }

        let invoke = ActionInvoke {
            call: call.clone(),
            run: req.run.clone(),
            term,
            action: req.action,
            params: req.params,
            deadline: req.deadline,
        };
        let started = Instant::now();
        let result = if in_process {
            match handler {
                Some(handler) => {
                    handler
                        .invoke(CoreCall {
                            target: req.target.clone(),
                            call: call.clone(),
                            origin,
                            run: req.run.clone(),
                            requested,
                            action: invoke.action,
                            params: invoke.params,
                        })
                        .await
                }
                None => Err(ProtocolError::new(
                    ErrorCode::NotConnected,
                    "core actions aren't available yet",
                )),
            }
        } else {
            let conn = req.target.as_conn().expect("a plugin's connection");
            self.host
                .invoke(conn, &invoke, Some(requested))
                .await
                .map(|r| r.result)
        };
        let duration_ms = started.elapsed().as_millis() as u64;
        let (ok, value, error) = match &result {
            Ok(value) => (true, value.clone(), None),
            Err(e) => (false, None, Some(e.clone())),
        };
        let entry = journal.append(
            NewEntry::new(
                result_origin(&req.target),
                Record::ActionResult(ActionResultRecord {
                    call,
                    ok,
                    result: value,
                    error,
                    duration_ms,
                }),
            )
            .cause(requested)
            .run(req.run),
        )?;
        outcome.result_seq = Some(entry.seq);
        outcome.result = Some(result);
        Ok(outcome)
    }

    /// Stops the plugin host.
    pub async fn shutdown(self) {
        self.host.shutdown().await;
    }
}

/// Whose answer an `action.result` is: the connection's, or the core's for
/// a surface's, component's or flow's own action.
fn result_origin(target: &Target) -> Origin {
    match target.as_conn() {
        Some(conn) => Origin::conn(conn.clone()),
        None => Origin::conn(CORE),
    }
}
