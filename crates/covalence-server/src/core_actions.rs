//! The `core` connection's actions (core actions spec §3), carried out by
//! the app, which owns surfaces and flows. The core journals and gates them
//! like any other action before they get here.

use std::future::Future;
use std::pin::Pin;
use std::sync::Weak;

use covalence_core::core_conn::{CoreActions, CoreCall, CoreResult, error};
use covalence_core::expr::to_json;
use covalence_core::journal::InputKind;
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
    surface: String,
    #[serde(default)]
    group: Option<String>,
    component: Option<String>,
    #[serde(default)]
    item: Option<covalence_protocol::state::PathSegment>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inject {
    surface: String,
    control: String,
    input: InputKind,
    #[serde(default)]
    value: Option<InputValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scroll {
    component: String,
    child: String,
    #[serde(default)]
    to: Option<i64>,
    #[serde(default)]
    by: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetEnabled {
    flow: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelRuns {
    flow: String,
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
            // A custom connection's action (composition spec §6.2).
            if call.conn != covalence_core::core_conn::CORE {
                return app.invoke_custom_connection(call).await;
            }
            let json = to_json(&call.params);
            match call.action.as_str() {
                "navigate" => {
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
                        .navigate(&p.surface, group, shown.as_deref(), call.origin)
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
                "inject" => {
                    let p: Inject = params(json)?;
                    app.surfaces()
                        .inject(
                            &p.surface,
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
                "scroll" => {
                    let p: Scroll = params(json)?;
                    let offset = app
                        .scroll(
                            &p.component,
                            &p.child,
                            p.to,
                            p.by,
                            call.origin,
                            Some(call.requested),
                        )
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
                "cancelRuns" => {
                    let p: CancelRuns = params(json)?;
                    if !app.flows().contains_key(&p.flow) {
                        return Err(error(
                            ErrorCode::NotFound,
                            "unknownFlow",
                            format!("no flow {}", p.flow),
                        ));
                    }
                    let cancelled = app.runtime().cancel_flow(&p.flow);
                    Ok(Some(Value::Map(vec![(
                        "cancelled".into(),
                        (cancelled as u64).into(),
                    )])))
                }
                "setEnabled" => {
                    let p: SetEnabled = params(json)?;
                    let Some(mut flow) = app.flows().get(&p.flow).cloned() else {
                        return Err(error(
                            ErrorCode::NotFound,
                            "unknownFlow",
                            format!("no flow {}", p.flow),
                        ));
                    };
                    if flow.enabled != p.enabled {
                        flow.enabled = p.enabled;
                        app.put(flow)
                            .map_err(|e| error(ErrorCode::Internal, "internal", e.to_string()))?;
                    }
                    Ok(None)
                }
                other => Err(error(
                    ErrorCode::InvalidParams,
                    "unknownAction",
                    format!("core has no action {other:?}"),
                )),
            }
        })
    }

    fn handles(&self, conn: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|app| app.custom_connection_ids().contains(conn))
    }
}
