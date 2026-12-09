//! Detach for components and custom connections (composition spec §5): an instance
//! becomes a plain entity with its template's body copied in, its params
//! left as they were bound, and no link back. A `forEach` instance becomes
//! one plain entity per current item, the item written in. A child becomes
//! a child of a copy of its template, which nothing else uses.
//!
//! A template's body includes the flows it owns (composition spec §2), so
//! each plain entity gets its own copies of them. Flows have their own
//! Detach, `POST /flows/{id}/detach`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use covalence_core::component::{Component, TemplateRef};
use covalence_core::compose;
use covalence_core::custom_connection::CustomConnection;
use covalence_core::flow::{self, Flow};
use serde_json::{Value as JsonValue, json};

use crate::api::{ApiError, ApiResult};
use crate::entity;
use crate::{App, read};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/components/{id}/detach", post(detach_component))
        .route(
            "/components/{id}/children/{slug}/detach",
            post(detach_child),
        )
        .route(
            "/custom-connections/{id}/detach",
            post(detach_custom_connection),
        )
}

/// Copies of the flows `template` owns, each owned by `owner` instead, with
/// IDs and slugs of their own.
fn owned_copies(
    flows: &BTreeMap<String, Flow>,
    template: &str,
    owner: &str,
    taken: &mut BTreeSet<String>,
) -> Vec<Flow> {
    flows
        .values()
        .filter(|f| f.owner.as_deref() == Some(template))
        .map(|f| {
            let slug = flow::derive_slug(&f.name, taken);
            taken.insert(slug.clone());
            Flow {
                id: ulid::Ulid::generate().to_string(),
                slug,
                owner: Some(owner.to_owned()),
                ..f.clone()
            }
        })
        .collect()
}

/// `<name> <key>`, for an item's plain entity.
fn item_name(name: &str, item: &compose::Item) -> String {
    format!("{name} {}", compose::key_text(&item.key).trim_matches('"'))
}

fn not_an_instance(kind: &str, name: &str) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        format!("{kind} {name:?} isn't an instance of a template"),
    )
}

/// `POST /components/{id}/detach`: `{components, flows}`, what it became.
async fn detach_component(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> ApiResult<Json<JsonValue>> {
    let _saving = app.saving.lock().unwrap_or_else(|e| e.into_inner());
    let components = read(&app.components).clone();
    let instance = components
        .get(&id)
        .ok_or_else(|| entity::not_found::<Component>(&id))?;
    let Some(template) = instance
        .template
        .as_ref()
        .and_then(|t| components.get(t))
        .cloned()
    else {
        return Err(not_an_instance("component", &instance.name));
    };
    let flows = read(&app.flows).clone();
    let mut slugs: BTreeSet<String> = flows.values().map(|f| f.slug.clone()).collect();
    let mut taken: BTreeSet<String> = components
        .values()
        .filter(|c| c.id != id)
        .map(|c| c.slug.clone())
        .collect();
    let plain = |item: Option<&compose::Item>| Component {
        template: None,
        for_each: None,
        param_bindings: BTreeMap::new(),
        params: compose::detached_params(&template.params, &instance.param_bindings, item),
        items: BTreeMap::new(),
        ..instance.instance_of(&template)
    };
    let mut made = Vec::new();
    match &instance.for_each {
        None => made.push(plain(None)),
        Some(_) => {
            for shown in &instance.shown_items {
                let Some(item) = shown.item.as_ref().map(|i| &i.item) else {
                    continue;
                };
                let mut c = plain(Some(item));
                c.id = ulid::Ulid::generate().to_string();
                c.name = item_name(&instance.name, item);
                c.slug = flow::derive_slug_for("component", &c.name, &taken);
                taken.insert(c.slug.clone());
                made.push(c);
            }
            // The instance goes; its items are plain components now.
            app.delete_locked::<Component>(&id)
                .map_err(ApiError::internal)?;
        }
    }
    let mut owned = Vec::new();
    for c in &made {
        app.put(c.clone()).map_err(ApiError::internal)?;
        owned.extend(owned_copies(&flows, &template.id, &c.id, &mut slugs));
    }
    for f in &owned {
        app.put(f.clone()).map_err(ApiError::internal)?;
    }
    Ok(Json(json!({ "components": made, "flows": owned })))
}

/// `POST /components/{id}/children/{slug}/detach`: the child's template is
/// copied into a new plain component, with its owned flows, and the child
/// points at the copy. It keeps its params and controls. `{component,
/// flows}`: the copy and its flows.
async fn detach_child(
    State(app): State<Arc<App>>,
    Path((id, slug)): Path<(String, String)>,
) -> ApiResult<Json<JsonValue>> {
    let _saving = app.saving.lock().unwrap_or_else(|e| e.into_inner());
    let components = read(&app.components).clone();
    let container = components
        .get(&id)
        .filter(|c| !c.is_instance())
        .ok_or_else(|| entity::not_found::<Component>(&id))?;
    let child = container.children.get(&slug).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            format!("{:?} has no child {slug:?}", container.name),
        )
    })?;
    let TemplateRef::Id(template_id) = &child.template else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "child {slug:?} is made of what a param holds: change the param instead (composition spec §1.2)"
            ),
        ));
    };
    let template = components
        .get(template_id)
        .ok_or_else(|| entity::not_found::<Component>(template_id))?;
    let taken: BTreeSet<String> = components.values().map(|c| c.slug.clone()).collect();
    let name = format!("{} for {} {slug}", template.name, container.name);
    let copy = Component {
        id: ulid::Ulid::generate().to_string(),
        slug: flow::derive_slug_for("component", &name, &taken),
        name,
        show: None,
        parts: Vec::new(),
        lists: Vec::new(),
        items: BTreeMap::new(),
        ..template.clone()
    };
    let flows = read(&app.flows).clone();
    let mut slugs: BTreeSet<String> = flows.values().map(|f| f.slug.clone()).collect();
    let owned = owned_copies(&flows, &template.id, &copy.id, &mut slugs);
    app.put(copy.clone()).map_err(ApiError::internal)?;
    for f in &owned {
        app.put(f.clone()).map_err(ApiError::internal)?;
    }
    let mut container = container.clone();
    if let Some(child) = container.children.get_mut(&slug) {
        child.template = TemplateRef::Id(copy.id.clone());
    }
    let container = container.filled(&read(&app.components));
    app.put(container).map_err(ApiError::internal)?;
    Ok(Json(json!({ "component": copy, "flows": owned })))
}

/// `POST /custom-connections/{id}/detach`: `{customConnections, flows}`, what it became.
/// A `forEach` instance's items become custom connections with aliases of their
/// own, `<alias>_<key>`.
async fn detach_custom_connection(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> ApiResult<Json<JsonValue>> {
    let _saving = app.saving.lock().unwrap_or_else(|e| e.into_inner());
    let custom_connections = read(&app.custom_connections).clone();
    let instance = custom_connections
        .get(&id)
        .ok_or_else(|| entity::not_found::<CustomConnection>(&id))?;
    let Some(template) = instance
        .template
        .as_ref()
        .and_then(|t| custom_connections.get(t))
        .cloned()
    else {
        return Err(not_an_instance("custom connection", &instance.name));
    };
    let plain = |item: Option<&compose::Item>| CustomConnection {
        template: None,
        for_each: None,
        items: Vec::new(),
        item: None,
        // Its parts stay instances, and list their items again (composition spec §6.8).
        part_items: BTreeMap::new(),
        param_bindings: BTreeMap::new(),
        params: compose::detached_params(&template.params, &instance.param_bindings, item),
        ..instance.filled(&custom_connections)
    };
    let mut aliases: BTreeSet<String> = app
        .conns()
        .values()
        .map(|c| c.alias.clone())
        .chain(custom_connections.values().map(|c| c.alias.clone()))
        .collect();
    let mut made = Vec::new();
    match &instance.for_each {
        None => made.push(plain(None)),
        Some(_) => {
            for item in &instance.items {
                let mut c = plain(Some(item));
                c.id = ulid::Ulid::generate().to_string();
                c.name = item_name(&instance.name, item);
                let key: String = compose::key_text(&item.key)
                    .chars()
                    .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect();
                let base = format!("{}_{key}", instance.alias);
                let mut alias = base.clone();
                let mut n = 2;
                while aliases.contains(&alias) {
                    alias = format!("{base}{n}");
                    n += 1;
                }
                aliases.insert(alias.clone());
                c.alias = alias;
                made.push(c);
            }
            app.delete_locked::<CustomConnection>(&id)
                .map_err(ApiError::internal)?;
        }
    }
    let flows = read(&app.flows).clone();
    let mut slugs: BTreeSet<String> = flows.values().map(|f| f.slug.clone()).collect();
    let mut owned = Vec::new();
    for c in &made {
        app.put(c.clone()).map_err(ApiError::internal)?;
        owned.extend(owned_copies(&flows, &template.id, &c.id, &mut slugs));
    }
    for f in &owned {
        app.put(f.clone()).map_err(ApiError::internal)?;
    }
    Ok(Json(json!({ "customConnections": made, "flows": owned })))
}
