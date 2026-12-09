//! Surfaces and components over HTTP (surfaces spec §9, composition spec
//! §7, bindings spec §2). The web surface's WebSocket is in `web_surface`.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::{Arc, RwLock};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use covalence_core::binding::worker::{self, Evaluated};
use covalence_core::binding::{self, ControlBinding, PropValue};
use covalence_core::component::{self, Component};
use covalence_core::compose;
use covalence_core::flow;
use covalence_core::journal::Origin;
use covalence_core::state::ConnId;
use covalence_core::surface::render::Rgb;
use covalence_core::surface::{
    self, ComponentId, ControlDef, ShowError, Surface, SurfaceId, Surfaces,
};
use covalence_core::text_path;
use covalence_protocol::state::PathSegment;
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

use crate::api::{ApiError, ApiResult, saved};
use crate::entity::{self, EntityKind, OnDelete, Ref};
use crate::{App, SaveError, read};

/// The size of a preview's image when the request doesn't give one: the
/// virtual deck's keys.
const PREVIEW_SIZE: u32 = 144;

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .merge(entity::routes::<Surface>())
        .route("/components/problems", get(component_problems))
        .route("/components/preview", post(preview))
        .merge(entity::routes::<Component>())
        .route("/surfaces/{id}/current", post(navigate))
        .route("/surfaces/{id}/controls", get(surface_controls))
        .route("/surface/{id}", get(crate::web_surface::upgrade))
}

impl App {
    /// Attached surfaces and what they show.
    pub fn surfaces(&self) -> &Surfaces {
        &self.surfaces
    }

    /// Every surface entity, by ID.
    pub fn surface_entities(&self) -> BTreeMap<SurfaceId, Surface> {
        read(&self.surface_entities).clone()
    }

    /// Every component, by ID.
    pub fn components(&self) -> BTreeMap<String, Component> {
        read(&self.components).clone()
    }

    /// Evaluates a binding once against live state, as the binding worker
    /// would, and draws it. Blocks for up to the binding time limit.
    pub fn preview_binding(
        &self,
        binding: &ControlBinding,
        size: u32,
    ) -> (worker::Preview, Result<Vec<u8>, String>) {
        let aliases = self.aliases();
        let preview = worker::preview(
            binding,
            &self.core.shared().state,
            &aliases,
            &self.binding_evaluator,
        );
        let image = self
            .renderer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .render(&preview.look, size, size, "png", 0)
            .map_err(|e| e.to_string());
        (preview, image)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NavigateBody {
    /// `main` when absent.
    #[serde(default)]
    group: Option<String>,
    component: Option<ComponentId>,
    /// One item of a shown component with `forEach`, by key (composition spec §4).
    #[serde(default)]
    item: Option<PathSegment>,
}

/// Navigates one of a surface's navigation groups, `main` by default, to a
/// shown component or to nothing (surfaces spec §5.3), and answers once the surface has been sent
/// its controls' outputs: `{surface, group, component}`.
async fn navigate(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(body): Json<NavigateBody>,
) -> Response {
    let origin = Origin::User {
        user: "api".into(),
        client: "http".into(),
    };
    let problem = |status: StatusCode, code: &str, message: String| {
        (status, Json(json!({ "error": message, "code": code }))).into_response()
    };
    let group = body.group.as_deref().unwrap_or(surface::MAIN_GROUP);
    let shown = match &body.component {
        None => None,
        Some(c) => match app.shown_id(c, body.item.as_ref()) {
            Ok(id) => Some(id),
            Err(message) => {
                return problem(StatusCode::UNPROCESSABLE_ENTITY, "unknownItem", message);
            }
        },
    };
    match app
        .surfaces()
        .navigate(&id, group, shown.as_deref(), origin)
    {
        Ok(()) => {
            app.surfaces().flush().await;
            let mut out = json!({ "surface": id, "group": group, "component": body.component });
            if let Some(item) = &body.item {
                out["item"] = json!(item);
            }
            Json(out).into_response()
        }
        Err(e @ ShowError::BadGroup(_)) => {
            problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid", e.to_string())
        }
        Err(e @ ShowError::UnknownSurface(_)) => {
            ApiError::new(StatusCode::NOT_FOUND, e.to_string()).into_response()
        }
        Err(e @ ShowError::UnknownComponent(_)) => problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknownComponent",
            e.to_string(),
        ),
        Err(ShowError::DoesNotFit { component, missing }) => {
            let message = ShowError::DoesNotFit {
                component,
                missing: missing.clone(),
            }
            .to_string();
            let body = json!({ "error": message, "code": "doesNotFit", "controls": missing });
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
        Err(ShowError::Journal(e)) => ApiError::internal(e).into_response(),
    }
}

/// The controls a surface declared when it last attached, for "New page".
async fn surface_controls(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<ControlDef>>> {
    if !app.surface_entities().contains_key(&id) {
        return Err(entity::not_found::<Surface>(&id));
    }
    app.surfaces().controls(&id).map(Json).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            format!("surface {id:?} hasn't attached since the server started"),
        )
    })
}

/// Each `show` field and binding property that failed when last evaluated
/// (surfaces spec §5.2, bindings spec §3): `[{component, field, message}]`,
/// `field` being a path such as `["show", "when"]` or `["bindings", <id>,
/// "props", "label"]`.
async fn component_problems(State(app): State<Arc<App>>) -> Json<Vec<JsonValue>> {
    let fields = app
        .surfaces()
        .show_problems()
        .into_iter()
        .map(|((component, field), message)| {
            json!({ "component": component, "field": ["show", field], "message": message })
        });
    let props =
        app.surfaces()
            .binding_problems()
            .into_iter()
            .filter_map(|((binding, prop), message)| {
                let (component, binding) = component::split_binding_id(&binding)?;
                Some(json!({
                    "component": component,
                    "field": ["bindings", binding, "props", prop],
                    "message": message,
                }))
            });
    Json(fields.chain(props).collect())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewBody {
    /// A control binding, saved or not.
    binding: JsonValue,
    /// The image's width and height.
    #[serde(default)]
    size: Option<u32>,
}

/// The editor's live preview (bindings spec §4): each property's value,
/// error, compiled expression and reads, the look they make and the key
/// image. Never writes or journals.
async fn preview(State(app): State<Arc<App>>, Json(body): Json<PreviewBody>) -> Response {
    let binding = match ControlBinding::parse(&body.binding) {
        Ok(binding) => binding,
        Err(errors) => {
            return saved::<ControlBinding>(
                Err(SaveError::invalid(errors)),
                "binding",
                StatusCode::OK,
            );
        }
    };
    let size = body.size.unwrap_or(PREVIEW_SIZE);
    // Up to the time limit of work per `expr` property, off the async workers.
    let previewing = app.clone();
    let previewed = tokio::task::spawn_blocking(move || {
        let previewed = previewing.preview_binding(&binding, size);
        (binding, previewed)
    })
    .await;
    let (binding, (preview, image)) = match previewed {
        Ok(previewed) => previewed,
        Err(e) => return ApiError::internal(e).into_response(),
    };
    let image = match image {
        Ok(image) => image,
        Err(e) => return ApiError::new(StatusCode::BAD_REQUEST, e).into_response(),
    };

    let roots = app.state_roots();
    let props: serde_json::Map<String, JsonValue> = preview
        .props
        .iter()
        .map(|(prop, evaluated)| {
            let b = &binding.props[prop];
            (
                prop.as_str().to_owned(),
                prop_json(evaluated, b.to_expr(&roots), &roots),
            )
        })
        .collect();
    let look = &preview.look;
    Json(json!({
        "look": {
            "label": look.label,
            "textColor": hex(look.text_color),
            "background": hex(look.background),
            "stale": look.stale,
        },
        "props": props,
        "image": BASE64.encode(image),
    }))
    .into_response()
}

/// `{value?, error?, expr?, reads}` for one property.
fn prop_json(
    evaluated: &Evaluated,
    expr: Option<String>,
    roots: &BTreeMap<ConnId, String>,
) -> JsonValue {
    let mut out = serde_json::Map::new();
    match &evaluated.value {
        Some(PropValue::Text(text)) => {
            out.insert("value".into(), json!(text));
        }
        Some(PropValue::Color(color)) => {
            out.insert("value".into(), json!(hex(*color)));
        }
        Some(PropValue::Level(level)) => {
            out.insert("value".into(), json!(level));
        }
        None => {}
    }
    if let Some(error) = &evaluated.error {
        out.insert("error".into(), json!(error));
    }
    if let Some(expr) = expr {
        out.insert("expr".into(), json!(expr));
    }
    let reads: Vec<String> = evaluated
        .reads
        .iter()
        .filter_map(|r| Some(text_path::format(roots.get(&r.conn)?, &r.path)))
        .collect();
    out.insert("reads".into(), json!(reads));
    JsonValue::Object(out)
}

fn hex(Rgb(r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl EntityKind for Surface {
    const TYPE: &'static str = surface::SURFACE_ENTITY;
    const NAME: &'static str = "surface";
    const PATH: &'static str = "/surfaces";
    type Context = ();

    fn parse(json: &JsonValue) -> Result<Surface, Vec<flow::Problem>> {
        Surface::parse(json)
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn id_mut(&mut self) -> &mut String {
        &mut self.id
    }

    fn all(app: &App) -> &RwLock<BTreeMap<String, Surface>> {
        &app.surface_entities
    }

    fn context(_: &App) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }

    fn check(&mut self, app: &App, _: &()) -> flow::Report {
        let taken: BTreeSet<String> = read(&app.surface_entities)
            .values()
            .filter(|s| s.id != self.id)
            .map(|s| s.slug.clone())
            .collect();
        if self.slug.is_empty() {
            self.slug = flow::derive_slug_for("surface", &self.name, &taken);
        }
        surface::validate_surface(self, &taken, &app.surfaces.components())
    }

    fn refs(&self) -> Vec<Ref> {
        self.start_component
            .iter()
            .map(|component| {
                Ref::new(
                    component::ENTITY,
                    component,
                    "startComponent",
                    OnDelete::Clear,
                )
            })
            .collect()
    }

    fn clear_ref(&mut self, field: &str) {
        if field == "startComponent" {
            self.start_component = None;
        }
    }

    fn apply(&self, app: &App) -> Result<(), SaveError> {
        let renamed = read(&app.surface_entities)
            .get(&self.id)
            .is_some_and(|old| old.slug != self.slug);
        app.surfaces.set_surface(self.clone())?;
        if renamed {
            app.surface_renamed(self);
        }
        Ok(())
    }

    /// Detaches it, and forgets the component it showed and its helpers.
    fn unapply(id: &str, app: &App) -> Result<(), SaveError> {
        app.delete_entity(crate::SHOWN_ENTITY, id)?;
        app.surfaces.remove_surface(id)?;
        app.forget_surface(id);
        Ok(())
    }

    fn settle(app: &App) -> impl Future<Output = ()> + Send {
        app.surfaces.flush()
    }
}

/// Flows whose event triggers name a deleted component keep them, and are
/// told when they're next saved, so flows declare no references to
/// components.
impl EntityKind for Component {
    const TYPE: &'static str = component::ENTITY;
    const NAME: &'static str = "component";
    const PATH: &'static str = "/components";
    type Context = ();

    fn parse(json: &JsonValue) -> Result<Component, Vec<flow::Problem>> {
        Component::parse(json)
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn id_mut(&mut self) -> &mut String {
        &mut self.id
    }

    fn all(app: &App) -> &RwLock<BTreeMap<String, Component>> {
        &app.components
    }

    fn context(_: &App) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }

    fn check(&mut self, app: &App, _: &()) -> flow::Report {
        let taken: BTreeSet<String> = read(&app.components)
            .values()
            .filter(|c| c.id != self.id)
            .map(|c| c.slug.clone())
            .collect();
        if self.slug.is_empty() {
            self.slug = flow::derive_slug_for("component", &self.name, &taken);
        }
        let components = read(&app.components).clone();
        // An instance is kept, and checked, with its template's body, and
        // children as parts (composition spec §2, §8). Its lists keep the
        // items they had until they're listed again.
        if let Some(old) = components.get(&self.id) {
            self.items = old.items.clone();
        }
        *self = self.filled(&components);
        let others: BTreeMap<ComponentId, Component> = components
            .values()
            .filter(|c| c.id != self.id && c.show.is_some())
            .map(|c| (c.id.clone(), c.clone()))
            .collect();
        let surfaces: BTreeSet<String> = read(&app.surface_entities).keys().cloned().collect();
        let conns = app.conn_ids();
        component::validate(
            self,
            &component::Context {
                taken_slugs: &taken,
                surfaces: &surfaces,
                conns: &conns,
                evaluator: &*app.evaluator,
                others: &others,
                components: &components,
                flows: &read(&app.flows),
            },
        )
    }

    /// Shows it, or stops showing it, and replaces its params' cells, its
    /// bindings and their helpers' cells, which live under its slug. Its
    /// instances, and every component it's a child of at any depth, take
    /// its new body (composition spec §1, §8).
    fn apply(&self, app: &App) -> Result<(), SaveError> {
        app.apply_component(self)?;
        let mut all = read(&app.components).clone();
        all.insert(self.id.clone(), self.clone());
        let changed: Vec<Component> = all
            .values()
            .filter(|c| c.id != self.id)
            .map(|c| c.filled(&all))
            .filter(|c| all.get(&c.id) != Some(c))
            .collect();
        for c in changed {
            app.apply_component(&c)?;
            crate::write(&app.components).insert(c.id.clone(), c);
        }
        Ok(())
    }

    /// Its lists, and theirs, are listed again (composition spec §8.2).
    fn stored(app: &App) -> Result<(), SaveError> {
        app.sync_lists(None)
    }

    /// A template with instances stays until they're deleted (composition
    /// spec §5), and so does a component a param holds (composition spec §1.2).
    fn deletable(app: &App, id: &str) -> Result<(), String> {
        let components = read(&app.components);
        let instances: Vec<String> = components
            .values()
            .filter(|c| c.template.as_deref() == Some(id))
            .map(|c| format!("{:?}", c.name))
            .chain(
                component::containers_of(id, &components)
                    .map(|(c, slug, _)| format!("{slug:?} in {:?}", c.name)),
            )
            .chain(component::chosen_in(id, &components))
            .collect();
        if instances.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "it's used by {}; change or delete {} first",
                instances.join(", "),
                if instances.len() == 1 { "it" } else { "them" }
            ))
        }
    }

    fn unapply(id: &str, app: &App) -> Result<(), SaveError> {
        // A shown instance with `forEach` goes with its items.
        let mut ids: Vec<String> = app
            .shown_before
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
            .unwrap_or_default();
        ids.push(id.to_owned());
        app.unshow(&ids)?;
        app.forget_component(id);
        // An instance's runs of its template's flows end with it.
        // So do its children's.
        let flows = read(&app.flows).clone();
        let components = read(&app.components).clone();
        let owners: BTreeSet<&str> = components.keys().map(String::as_str).collect();
        crate::flows::place_owned(
            &app.runtime,
            &owners,
            &flows,
            &components,
            &read(&app.custom_connections),
        );
        Ok(())
    }

    fn settle(app: &App) -> impl Future<Output = ()> + Send {
        app.surfaces.flush()
    }

    /// `?shown=true` lists shown components only.
    fn listed(&self, query: &BTreeMap<String, String>) -> bool {
        query
            .get("shown")
            .is_none_or(|v| (v == "true") == self.show.is_some())
    }
}

impl App {
    /// Makes the running core match one component, an instance with its
    /// template's body: shown or not, its params' cells, its bindings and
    /// their helpers, and its owned flows' homes.
    pub(crate) fn apply_component(&self, component: &Component) -> Result<(), SaveError> {
        let app = self;
        // What it shows: itself, or with `forEach`, a component per item
        // (composition spec §4). Items that are gone stop being shown.
        let shown = component.shown_all();
        let now: Vec<String> = shown.iter().map(|c| c.id.clone()).collect();
        let before = app
            .shown_before
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(component.id.clone(), now.clone())
            .unwrap_or_default();
        let mut gone: Vec<String> = before.into_iter().filter(|id| !now.contains(id)).collect();
        if !now.contains(&component.id) {
            gone.push(component.id.clone());
        }
        app.unshow(&gone)?;
        for this in shown {
            app.show_one(this)?;
        }
        let this = component;
        // So do its flows' homes, and an instance runs its template's
        // flows (composition spec §2).
        // Its children, before and after, run their templates' flows.
        let flows = read(&app.flows).clone();
        let mut components = read(&app.components).clone();
        let before: Vec<String> = components
            .get(&this.id)
            .map(|c| {
                c.shown_all()
                    .iter()
                    .flat_map(|s| s.parts.iter().map(|p| p.template.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let parts: Vec<String> = this
            .shown_all()
            .iter()
            .flat_map(|s| s.parts.iter().map(|p| p.template.clone()))
            .collect();
        components.insert(this.id.clone(), this.clone());
        let owners: BTreeSet<&str> = [Some(this.id.as_str()), this.template.as_deref()]
            .into_iter()
            .flatten()
            .chain(before.iter().map(String::as_str))
            .chain(parts.iter().map(String::as_str))
            .collect();
        crate::flows::place_owned(
            &app.runtime,
            &owners,
            &flows,
            &components,
            &read(&app.custom_connections),
        );
        Ok(())
    }
}

impl App {
    /// The shown component `navigate {component, item?}` names (core actions
    /// spec §3.1): the component, or with `forEach`, its item by key. `Err`
    /// says why there's no such item.
    pub(crate) fn shown_id(
        &self,
        component: &str,
        item: Option<&PathSegment>,
    ) -> Result<String, String> {
        let components = read(&self.components);
        let Some(c) = components.get(component) else {
            return Ok(component.to_owned());
        };
        match (c.for_each.is_some(), item) {
            (false, None) => Ok(component.to_owned()),
            (false, Some(_)) => Err(format!("{:?} has no items: it's shown by itself", c.name)),
            (true, None) => Err(format!(
                "{:?} is a shown component per item: name one with `item`",
                c.name
            )),
            (true, Some(key)) => {
                let id = format!("{component}[{}]", compose::key_text(key));
                if c.shown_items.iter().any(|s| s.id == id) {
                    Ok(id)
                } else {
                    Err(format!(
                        "{:?} has no item {}",
                        c.name,
                        compose::key_text(key)
                    ))
                }
            }
        }
    }

    /// Shows one component: its params' cells, its bindings and their helpers.
    fn show_one(&self, this: &Component) -> Result<(), SaveError> {
        let app = self;
        app.surfaces.set_component(this.clone())?;
        app.dataflow.replace(
            &compose::param_prefix(&this.id, None),
            this.param_cells(),
            None,
        );
        app.dataflow
            .replace(&component::cell_prefix(&this.id), this.state_cells(), None);
        let before = crate::write(&app.component_writable)
            .remove(&this.id)
            .unwrap_or_default();
        let now = sync_component_state(app.core.shared(), this, &before);
        crate::write(&app.component_writable).insert(this.id.clone(), now);
        let new = this.runtime_bindings();
        let gone: Vec<String> = read(&app.bindings)
            .values()
            .filter(|b| b.component == this.id && !new.iter().any(|n| n.id == b.id))
            .map(|b| b.id.clone())
            .collect();
        for id in &gone {
            app.remove_binding(id);
        }
        for b in new {
            app.surfaces.set_binding(b.clone());
            app.sync_helpers_on(&b, &this.slug);
            crate::write(&app.bindings).insert(b.id.clone(), b);
        }
        Ok(())
    }

    /// Stops showing components, by ID: out of resolution, with their
    /// params' cells, bindings and helpers.
    fn unshow(&self, ids: &[String]) -> Result<(), SaveError> {
        for id in ids {
            self.surfaces.remove_component(id)?;
            self.dataflow
                .replace(&compose::param_prefix(id, None), Vec::new(), None);
            self.dataflow
                .replace(&component::cell_prefix(id), Vec::new(), None);
            // Its writable state goes with it (composition spec §7.5).
            for gone in crate::write(&self.component_writable)
                .remove(id)
                .unwrap_or_default()
            {
                crate::variables::clear(self.core.shared(), &gone);
            }
            let gone: Vec<String> = read(&self.bindings)
                .values()
                .filter(|b| &b.component == id)
                .map(|b| b.id.clone())
                .collect();
            for b in &gone {
                self.remove_binding(b);
            }
        }
        Ok(())
    }

    /// Takes a binding, by its ID in the running core, out of the core, with
    /// its helpers' cells.
    fn remove_binding(&self, id: &str) {
        self.surfaces.remove_binding(id);
        self.dataflow
            .replace(&binding::helper_cell_id(id, ""), Vec::new(), None);
        crate::write(&self.bindings).remove(id);
    }
}

/// Gives a shown component's writable state, and its children's, their
/// values (composition spec §7.5). Returns where its writable leaves are.
pub(crate) fn sync_component_state(
    shared: &covalence_core::Shared,
    shown: &Component,
    before: &BTreeSet<covalence_core::state::StatePath>,
) -> BTreeSet<covalence_core::state::StatePath> {
    let places = shown.state_places();
    let writable: Vec<_> = places.iter().flat_map(|p| p.writable()).collect();
    let leaves = places.iter().flat_map(|p| p.leaves()).collect();
    crate::custom_connections::sync_leaves(shared, &writable, &leaves, before)
}
