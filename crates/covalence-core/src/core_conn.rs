//! The core connection (core actions spec §1) and the actions Covalence
//! itself carries out: each is an action of the kind it acts on, a surface,
//! a component or a flow, which is the target (core actions spec §2). `core`
//! keeps its place, with no actions, for what's system-wide.
//!
//! They run in-process: [`crate::Core`] journals and gates them like any
//! other action and hands them to the [`CoreActions`] the server sets, which
//! owns surfaces, components and flows.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use covalence_protocol::plugin::{ActionDef, Manifest};
use covalence_protocol::{ErrorCode, ProtocolError, Value};

use crate::journal::{Origin, Seq};
use crate::select::{Target, TargetKind};

/// The core connection's ID and alias. Reserved: no connection can take it.
pub const CORE: &str = "core";

/// A manifest with these actions, served like a plugin's.
fn manifest_with(id: &str, name: &str, actions: Vec<ActionDef>) -> Manifest {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": name,
        "version": env!("CARGO_PKG_VERSION"),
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
        "events": [],
        "state": {}
    }))
    .expect("a built-in manifest is a manifest")
}

/// The core connection's manifest, served like a plugin's (core actions §1).
/// It has no actions: Covalence's own are its kinds' (core actions §3).
pub fn manifest() -> &'static Manifest {
    static MANIFEST: OnceLock<Manifest> = OnceLock::new();
    MANIFEST.get_or_init(|| manifest_with(CORE, "Covalence", Vec::new()))
}

/// The actions a surface, a component or a flow takes itself (core actions
/// spec §3), as a manifest whose ID is the kind's name, for typing steps and
/// serving the editor. `None` for a connection, whose actions are its
/// plugin's or its template's.
pub fn kind_manifest(kind: TargetKind) -> Option<&'static Manifest> {
    static MANIFESTS: OnceLock<BTreeMap<TargetKind, Manifest>> = OnceLock::new();
    MANIFESTS
        .get_or_init(|| {
            let by_kind: BTreeMap<String, Vec<ActionDef>> =
                serde_json::from_str(include_str!("core_conn/actions.json"))
                    .expect("the kinds' actions parse");
            by_kind
                .into_iter()
                .map(|(kind, actions)| {
                    let k = TargetKind::from_key(&kind).expect("a kind's name");
                    let name = match k {
                        TargetKind::Surface => "Surface",
                        TargetKind::Component => "Component",
                        TargetKind::Flow => "Flow",
                        TargetKind::Connection => {
                            unreachable!("connections' actions are their own")
                        }
                    };
                    (k, manifest_with(k.as_str(), name, actions))
                })
                .collect()
        })
        .get(&kind)
}

/// A built-in action's definition: a kind's own.
pub fn action_def(kind: TargetKind, action: &str) -> Option<&'static ActionDef> {
    kind_manifest(kind)?.actions.iter().find(|a| a.id == action)
}

/// One action carried out in-process, dispatched by the gate.
#[derive(Clone, Debug)]
pub struct CoreCall {
    /// A surface, a component or a flow, or a custom connection
    /// (composition spec §6).
    pub target: Target,
    /// The call's ID, as `action.requested` has it.
    pub call: String,
    /// Whose request it was: a run, the API, a user.
    pub origin: Origin,
    pub run: Option<String>,
    /// The `action.requested` entry: what the action's own changes are caused by.
    pub requested: Seq,
    pub action: String,
    pub params: Value,
}

pub type CoreResult = Result<Option<Value>, ProtocolError>;

/// What the core knows of a target that isn't a plugin's connection, to
/// check it against a constraint before an action is requested.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TargetInfo {
    /// The template it's an instance of (composition spec §6.5).
    pub template: Option<String>,
}

/// Carries out the actions that run in-process: the server, which owns
/// surfaces, components and flows, and the custom connections it keeps
/// (composition spec §6).
pub trait CoreActions: Send + Sync + 'static {
    fn invoke(&self, call: CoreCall) -> Pin<Box<dyn Future<Output = CoreResult> + Send + '_>>;

    /// A surface, component or flow, if there's one by that ID.
    fn describe(&self, target: &Target) -> Option<TargetInfo> {
        let _ = target;
        None
    }

    /// Whether `conn` is a connection it carries out, beside `core`: a
    /// custom connection. Its actions are `internal`.
    fn handles(&self, conn: &str) -> bool {
        let _ = conn;
        false
    }
}

/// An error with the spec's name for it (`unknownComponent`, `doesNotFit`) in
/// `data.code`, which a run's error takes as its code.
pub fn error(code: ErrorCode, name: &str, message: impl Into<String>) -> ProtocolError {
    let mut e = ProtocolError::new(code, message);
    e.data = Some(Value::Map(vec![("code".into(), name.into())]));
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_has_no_actions_and_each_kind_its_own() {
        assert!(manifest().actions.is_empty());
        let ids = |k| -> Vec<&str> {
            kind_manifest(k)
                .unwrap()
                .actions
                .iter()
                .map(|a| a.id.as_str())
                .collect()
        };
        assert_eq!(
            ids(TargetKind::Surface),
            ["navigate", "inject", "setBrightness"]
        );
        assert_eq!(ids(TargetKind::Component), ["scroll"]);
        assert_eq!(ids(TargetKind::Flow), ["run", "cancelRuns", "setEnabled"]);
        assert!(kind_manifest(TargetKind::Connection).is_none());
        use covalence_protocol::plugin::Effect;
        let effect = |k, a| action_def(k, a).unwrap().effect();
        assert_eq!(effect(TargetKind::Surface, "setBrightness"), Effect::Device);
        assert_eq!(effect(TargetKind::Surface, "navigate"), Effect::Internal);
        assert_eq!(effect(TargetKind::Flow, "cancelRuns"), Effect::Internal);
    }
}
