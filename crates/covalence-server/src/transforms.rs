//! Project transforms over HTTP (dataflow spec §4.4): `/transforms` has
//! every entity type's five routes, and each one is a definition the core
//! runs as `project/<slug>`.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::RwLock;

use covalence_core::flow::{self, Report};
use covalence_core::project_transform::{self, ProjectTransform};
use covalence_core::transform::definition;
use serde_json::Value as JsonValue;

use crate::entity::EntityKind;
use crate::{App, SaveError, read};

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
