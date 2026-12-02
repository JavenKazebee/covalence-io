//! A project's own transforms (dataflow spec §4.4): definitions written in
//! the project, run in the core's sandbox like the built-ins and named
//! `project/<slug>`.

use std::collections::BTreeSet;

use covalence_protocol::state::PathSegment;
use serde::{Deserialize, Serialize};

use crate::flow::{Code, Problem, Report};
use crate::transform::definition::{self, Definition};

/// The entity type in the store.
pub const ENTITY: &str = "transform";

/// A transform definition the project keeps: a `defineTransform` module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectTransform {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// Its name in `use`: `project/<slug>`.
    #[serde(default)]
    pub slug: String,
    /// The module's source.
    pub source: String,
}

impl ProjectTransform {
    pub fn parse(json: &serde_json::Value) -> Result<ProjectTransform, Vec<Problem>> {
        serde_json::from_value(json.clone())
            .map_err(|e| vec![Problem::new(Vec::new(), Code::Invalid, e.to_string())])
    }

    /// `project/<slug>`.
    pub fn use_name(&self) -> String {
        format!("project/{}", self.slug)
    }

    /// Its definition, loaded and checked (dataflow spec §4.4).
    pub fn definition(&self) -> Result<Definition, String> {
        definition::load_checked(&self.source).map_err(|e| e.message)
    }
}

/// Checks a project transform: a name, a slug no other has, and a module
/// that loads and passes the type checks.
pub fn validate(t: &ProjectTransform, taken_slugs: &BTreeSet<String>) -> Report {
    let mut errors = Vec::new();
    let key = |k: &str| vec![PathSegment::Key(k.to_owned())];
    if t.name.trim().is_empty() {
        errors.push(Problem::new(
            key("name"),
            Code::Invalid,
            "a transform needs a name",
        ));
    }
    if !crate::flow::is_identifier(&t.slug) {
        errors.push(Problem::new(
            key("slug"),
            Code::BadSlug,
            format!(
                "slug {:?} must start with a lowercase letter and use only letters, digits and _",
                t.slug
            ),
        ));
    } else if taken_slugs.contains(&t.slug) {
        errors.push(Problem::new(
            key("slug"),
            Code::DuplicateSlug,
            format!("another transform already has slug {:?}", t.slug),
        ));
    }
    if let Err(message) = t.definition() {
        errors.push(Problem::new(key("source"), Code::Invalid, message));
    }
    Report {
        errors,
        warnings: Vec::new(),
    }
}
