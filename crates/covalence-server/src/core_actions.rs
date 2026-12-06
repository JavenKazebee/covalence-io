//! The actions surfaces, components and flows take themselves (core actions
//! spec §3), carried out by the app, which owns them. The core journals and
//! gates them like any other action before they get here.

use std::future::Future;
use std::pin::Pin;
use std::sync::Weak;

use covalence_core::core_conn::{CoreActions, CoreCall, CoreResult, TargetInfo, error};
use covalence_core::expr::to_json;
use covalence_core::journal::InputKind;
use covalence_core::select::{Target, TargetKind};
use covalence_core::surface::{InjectError, InputValue, ShowError};
use covalence_protocol::{ErrorCode, Value};
use serde::Deserialize;
use serde_json::Value as Json;

use crate::App;
use crate::lists::ScrollError;

pub(crate) struct AppCore(pub Weak<App>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Navigate {
    #[serde(default)]
    group: Option<String>,
    component: Option<String>,
    #[serde(default)]
    item: Option<covalence_protocol::state::PathSegment>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inject {
    control: String,
    input: InputKind,
    #[serde(default)]
    value: Option<InputValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scroll {
    child: String,
    #[serde(default)]
    to: Option<i64>,
    #[serde(default)]
    by: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetEnabled {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelRuns {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    #[serde(default)]
    inputs: std::collections::BTreeMap<String, Json>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetBrightness {
    #[allow(dead_code)] // Checked; there's no surface-wide output to send it to yet.
    level: f64,
}

fn params<T: serde::de::DeserializeOwned>(
    json: Json,
) -> Result<T, covalence_protocol::ProtocolError> {
    serde_json::from_value(json)
        .map_err(|e| error(ErrorCode::InvalidParams, "invalidParams", e.to_string()))
}

impl CoreActions for AppCore {
    fn invoke(&self, call: CoreCall) -> Pin<Box<dyn Future<Output = CoreResult> + Send + '_>> {
        Box::pin(async move {
            let Some(app) = self.0.upgrade() else {
                return Err(error(
                    ErrorCode::NotConnected,
                    "unavailable",
                    "shutting down",
                ));
            };
            let kind = call.target.kind;
            if kind == TargetKind::Connection {
                // A custom connection's action (composition spec §6.2).
                if call.target.as_conn().map(String::as_str)
                    != Some(covalence_core::core_conn::CORE)
                {
                    return app.invoke_custom_connection(call).await;
                }
                return Err(error(
                    ErrorCode::InvalidParams,
                    "unknownAction",
                    format!(
                        "core has no action {:?}: a surface, a component or a flow takes its own",
                        call.action
                    ),
                ));
            }
            let id = call.target.id.clone();
            let json = to_json(&call.params);
            match (kind, call.action.as_str()) {
                (TargetKind::Surface, "navigate") => {
                    let p: Navigate = params(json)?;
                    let group = p
                        .group
                        .as_deref()
                        .unwrap_or(covalence_core::surface::MAIN_GROUP);
                    let shown = match &p.component {
                        None => None,
                        Some(c) => Some(
                            app.shown_id(c, p.item.as_ref())
                                .map_err(|m| error(ErrorCode::InvalidParams, "unknownItem", m))?,
                        ),
                    };
                    app.surfaces()
                        .navigate(&id, group, shown.as_deref(), call.origin)
                        .map_err(|e| match e {
                            ShowError::BadGroup(_) => {
                                error(ErrorCode::InvalidParams, "invalid", e.to_string())
                            }
                            ShowError::UnknownSurface(_) => {
                                error(ErrorCode::NotFound, "unknownSurface", e.to_string())
                            }
                            ShowError::UnknownComponent(_) => {
                                error(ErrorCode::InvalidParams, "unknownComponent", e.to_string())
                            }
                            ShowError::DoesNotFit { .. } => {
                                error(ErrorCode::ActionFailed, "doesNotFit", e.to_string())
                            }
                            ShowError::Journal(_) => {
                                error(ErrorCode::Internal, "internal", e.to_string())
                            }
                        })?;
                    // Answers once the surface has been sent its outputs.
                    app.surfaces().flush().await;
                    let component = p.component.map_or(Value::Nil, Value::from);
                    let mut out = vec![("component".into(), component)];
                    if let Some(item) = p.item {
                        let item = match item {
                            covalence_protocol::state::PathSegment::Key(k) => Value::from(k),
                            covalence_protocol::state::PathSegment::Index(i) => Value::from(i),
                        };
                        out.push(("item".into(), item));
                    }
                    Ok(Some(Value::Map(out)))
                }
                (TargetKind::Surface, "inject") => {
                    let p: Inject = params(json)?;
                    app.surfaces()
                        .inject(
                            &id,
                            &p.control,
                            p.input,
                            p.value,
                            call.origin,
                            Some(call.requested),
                        )
                        .await
                        .map_err(|e| match e {
                            InjectError::UnknownSurface(_) => {
                                error(ErrorCode::NotFound, "unknownSurface", e.to_string())
                            }
                            InjectError::NotAttached(_) => {
                                error(ErrorCode::NotConnected, "notAttached", e.to_string())
                            }
                            InjectError::UnknownControl(_) => {
                                error(ErrorCode::InvalidParams, "unknownControl", e.to_string())
                            }
                            InjectError::Unsupported(_) => {
                                error(ErrorCode::InvalidParams, "unsupported", e.to_string())
                            }
                        })?;
                    Ok(None)
                }
                (TargetKind::Surface, "setBrightness") => {
                    let _: SetBrightness = params(json)?;
                    if !app.surface_entities().contains_key(&id) {
                        return Err(error(
                            ErrorCode::NotFound,
                            "unknownSurface",
                            format!("no surface {id}"),
                        ));
                    }
                    // A surface's own outputs, beside its controls', aren't
                    // sent yet (core actions spec §3.1).
                    Err(error(
                        ErrorCode::ActionFailed,
                        "unsupported",
                        "a surface's brightness can't be set yet",
                    ))
                }
                (TargetKind::Component, "scroll") => {
                    let p: Scroll = params(json)?;
                    let offset = app
                        .scroll(&id, &p.child, p.to, p.by, call.origin, Some(call.requested))
                        .map_err(|e| match e {
                            ScrollError::UnknownComponent(_) => {
                                error(ErrorCode::InvalidParams, "unknownComponent", e.to_string())
                            }
                            ScrollError::UnknownChild(_) => {
                                error(ErrorCode::InvalidParams, "unknownChild", e.to_string())
                            }
                            ScrollError::Internal(_) => {
                                error(ErrorCode::Internal, "internal", e.to_string())
                            }
                        })?;
                    // Answers once the surfaces have been sent their outputs.
                    app.surfaces().flush().await;
                    Ok(Some(Value::Map(vec![("offset".into(), offset.into())])))
                }
                (TargetKind::Flow, "run") => {
                    let p: Run = params(json)?;
                    use covalence_core::flow::runtime::{FireError, FireOutcome};
                    let fired = app
                        .runtime()
                        .fire_call(&id, call.origin, p.inputs, call.requested)
                        .map_err(|e| match e {
                            FireError::UnknownFlow(_) => {
                                error(ErrorCode::NotFound, "unknownFlow", e.to_string())
                            }
                            FireError::Disabled(_) => {
                                error(ErrorCode::ActionFailed, "disabled", e.to_string())
                            }
                            FireError::NoCallTrigger(_)
                            | FireError::NoApiTrigger(_)
                            | FireError::NoActionTrigger(_) => {
                                error(ErrorCode::ActionFailed, "notCallable", e.to_string())
                            }
                            FireError::BadInputs(e) => {
                                error(ErrorCode::InvalidParams, "badInputs", e.message)
                            }
                            FireError::Journal(e) => {
                                error(ErrorCode::Internal, "internal", e.to_string())
                            }
                        })?;
                    match fired.outcome {
                        FireOutcome::Started(run) | FireOutcome::Queued(run) => {
                            Ok(Some(Value::Map(vec![("run".into(), run.as_str().into())])))
                        }
                        FireOutcome::Blocked(reason) => Err(error(
                            ErrorCode::ActionFailed,
                            "blocked",
                            format!("the flow didn't start: {reason:?}"),
                        )),
                    }
                }
                (TargetKind::Flow, "cancelRuns") => {
                    let _: CancelRuns = params(json)?;
                    if !app.flows().contains_key(&id) {
                        return Err(error(
                            ErrorCode::NotFound,
                            "unknownFlow",
                            format!("no flow {id}"),
                        ));
                    }
                    let cancelled = app.runtime().cancel_flow(&id);
                    Ok(Some(Value::Map(vec![(
                        "cancelled".into(),
                        (cancelled as u64).into(),
                    )])))
                }
                (TargetKind::Flow, "setEnabled") => {
                    let p: SetEnabled = params(json)?;
                    let Some(mut flow) = app.flows().get(&id).cloned() else {
                        return Err(error(
                            ErrorCode::NotFound,
                            "unknownFlow",
                            format!("no flow {id}"),
                        ));
                    };
                    if flow.enabled != p.enabled {
                        flow.enabled = p.enabled;
                        app.put(flow)
                            .map_err(|e| error(ErrorCode::Internal, "internal", e.to_string()))?;
                    }
                    Ok(None)
                }
                (kind, other) => Err(error(
                    ErrorCode::InvalidParams,
                    "unknownAction",
                    format!("a {} has no action {other:?}", kind.as_str()),
                )),
            }
        })
    }

    fn describe(&self, target: &Target) -> Option<TargetInfo> {
        let app = self.0.upgrade()?;
        app.describe_target(target)
    }

    fn handles(&self, conn: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|app| app.custom_connection_ids().contains(conn))
    }
}

impl App {
    /// A surface, a component or a flow, if there's one by this ID, and the
    /// template it's an instance of (plugin protocol spec §13.9). A
    /// component is one, a shown item of one (`<id>[<key>]`), or a child
    /// (`<id>/<slug>`).
    pub(crate) fn describe_target(&self, target: &Target) -> Option<TargetInfo> {
        match target.kind {
            TargetKind::Connection => None,
            TargetKind::Surface => self
                .surface_entities()
                .contains_key(&target.id)
                .then(TargetInfo::default),
            TargetKind::Flow => self.flows().get(&target.id).map(|f| TargetInfo {
                template: f.template.clone(),
            }),
            TargetKind::Component => {
                let components = crate::read(&self.components);
                if let Some(c) = components.get(&target.id) {
                    return Some(TargetInfo {
                        template: c.template.clone(),
                    });
                }
                components.values().find_map(|c| {
                    c.parts
                        .iter()
                        .find(|p| p.id == target.id)
                        .map(|p| Some(p.template.clone()))
                        .or_else(|| {
                            c.shown_items
                                .iter()
                                .find(|s| s.id == target.id)
                                .map(|s| s.template.clone())
                        })
                        .map(|template| TargetInfo { template })
                })
            }
        }
    }
}
