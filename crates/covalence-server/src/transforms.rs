//! Project transforms over HTTP (dataflow spec §4.4): `/transforms` has
//! every entity type's five routes, and each one is a definition the core
//! runs as `project/<slug>`. `POST /transforms/test` runs a definition that
//! isn't saved over a sequence of steps, for the editor's test bench.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::{Arc, RwLock};

use axum::routing::post;
use axum::{Json, Router};
use covalence_core::flow::{self, Report};
use covalence_core::project_transform::{self, ProjectTransform};
use covalence_core::transform::conformance::{self, Case, Step, Trace};
use covalence_core::transform::definition::{self, Definition};
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue, json};

use crate::entity::{self, EntityKind};
use crate::{App, SaveError, read};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/transforms/test", post(test))
        .merge(entity::routes::<ProjectTransform>())
}

/// `POST /transforms/test`'s body: a module, its options, and the steps to
/// feed it, each `{event?, input?, follow?, options?, now?}` as in the
/// conformance suites.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestRequest {
    source: String,
    #[serde(default)]
    options: Map<String, JsonValue>,
    #[serde(default)]
    steps: Vec<Step>,
}

/// Runs a definition over the steps it's given, as the core would step a
/// cell (dataflow spec §4.4): `{definition, trace, error?}`. `trace[0]` is
/// after `init`, then one per step; an error says where it stopped:
/// `"source"`, `"init"` or the step's index.
async fn test(Json(req): Json<TestRequest>) -> Json<JsonValue> {
    // Definitions run under the sandbox's time limit, off the async workers.
    let answer = tokio::task::spawn_blocking(move || run_test(req))
        .await
        .unwrap_or_else(|e| json!({ "definition": null, "trace": [], "error": { "at": "source", "message": e.to_string() } }));
    Json(answer)
}

fn run_test(req: TestRequest) -> JsonValue {
    let d = match definition::load_checked(&req.source) {
        Ok(d) => d,
        Err(e) => {
            return json!({ "definition": null, "trace": [], "error": { "at": "source", "message": e.message } });
        }
    };
    let case = Case {
        name: "bench".into(),
        options: req.options,
        steps: req.steps,
        expect: None,
    };
    let (trace, error) = conformance::trace_definition(&d, &case);
    let mut out = json!({
        "definition": described(&d),
        "trace": trace.iter().map(trace_json).collect::<Vec<_>>(),
    });
    if let Some(message) = error {
        let at = match trace.len() {
            0 => json!("init"),
            n => json!(n - 1),
        };
        out["error"] = json!({ "at": at, "message": message });
    }
    out
}

fn described(d: &Definition) -> JsonValue {
    json!({
        "id": d.id,
        "version": d.version,
        "kind": d.kind,
        "options": d.options,
        "steps": d.steps,
        "result": d.result,
        "events": d.events,
    })
}

fn trace_json(t: &Trace) -> JsonValue {
    let mut out = Map::new();
    if let Some(s) = &t.state {
        out.insert("state".into(), s.clone());
    }
    if let Some(v) = &t.value {
        out.insert("value".into(), v.clone());
    }
    let events: Vec<JsonValue> = t
        .events
        .iter()
        .map(|(name, payload)| match payload {
            Some(p) => json!({ "name": name, "payload": p }),
            None => json!({ "name": name }),
        })
        .collect();
    out.insert("events".into(), JsonValue::Array(events));
    if let Some(w) = t.wake_at {
        out.insert("wakeAt".into(), json!(w));
    }
    JsonValue::Object(out)
}

impl EntityKind for ProjectTransform {
    const TYPE: &'static str = project_transform::ENTITY;
    const NAME: &'static str = "transform";
    const PATH: &'static str = "/transforms";
    type Context = ();

    fn parse(json: &JsonValue) -> Result<ProjectTransform, Vec<flow::Problem>> {
        ProjectTransform::parse(json)
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn id_mut(&mut self) -> &mut String {
        &mut self.id
    }

    fn all(app: &App) -> &RwLock<BTreeMap<String, ProjectTransform>> {
        &app.transforms
    }

    fn context(_: &App) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }

    fn check(&mut self, app: &App, _: &()) -> Report {
        let taken: BTreeSet<String> = read(&app.transforms)
            .values()
            .filter(|t| t.id != self.id)
            .map(|t| t.slug.clone())
            .collect();
        if self.slug.is_empty() {
            self.slug = flow::derive_slug_for("transform", &self.name, &taken);
        }
        project_transform::validate(self, &taken)
    }

    /// Loads it into the core's sandbox as `project/<slug>`; a renamed one
    /// stops being known by its old name.
    fn apply(&self, app: &App) -> Result<(), SaveError> {
        if let Some(old) = read(&app.transforms).get(&self.id)
            && old.slug != self.slug
        {
            definition::unregister(&old.use_name());
        }
        register(self);
        Ok(())
    }

    fn unapply(id: &str, app: &App) -> Result<(), SaveError> {
        let _ = (id, app);
        Ok(())
    }

    /// One that's used stays (dataflow spec §4.4).
    fn deletable(app: &App, id: &str) -> Result<(), String> {
        let Some(t) = read(&app.transforms).get(id).cloned() else {
            return Ok(());
        };
        let name = serde_json::to_string(&t.use_name()).expect("a string encodes");
        let users: Vec<String> = app
            .entities::<covalence_core::variable::Variable>()
            .values()
            .filter(|v| serde_json::to_string(v).is_ok_and(|j| j.contains(&name)))
            .map(|v| format!("variable {:?}", v.name))
            .chain(
                app.entities::<covalence_core::component::Component>()
                    .values()
                    .filter(|c| serde_json::to_string(c).is_ok_and(|j| j.contains(&name)))
                    .map(|c| format!("component {:?}", c.name)),
            )
            .collect();
        if users.is_empty() {
            definition::unregister(&t.use_name());
            Ok(())
        } else {
            let which = if users.len() == 1 { "it" } else { "them" };
            Err(format!(
                "{} uses it; change {which} first",
                users.join(", ")
            ))
        }
    }
}

/// Loads a project transform into the core's sandbox. One that no longer
/// loads, as when it was saved by another version, is skipped with an error.
pub(crate) fn register(t: &ProjectTransform) {
    match t.definition() {
        Ok(d) => {
            if let Err(e) = definition::register(&t.use_name(), d) {
                tracing::error!(transform = %t.use_name(), "cannot load a project transform: {e}");
            }
        }
        Err(e) => {
            tracing::error!(transform = %t.use_name(), "cannot load a project transform: {e}")
        }
    }
}
