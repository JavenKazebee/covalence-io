//! Content plugins ship with no code of their own running (plugin protocol
//! spec §4): transforms, which the core loads into its own sandbox from the
//! plugin's package and names `<plugin id>/<id>` (dataflow spec §4.4), and
//! components, named the same way (composition spec §7).
//!
//! What a plugin shipped is kept in the store as it was last loaded, so it's
//! back at startup before any entity that names it is read, and stays while
//! the plugin host is stopped.

use std::collections::BTreeMap;
use std::path::Path;

use covalence_core::component::Component;
use covalence_core::transform::definition;
use covalence_protocol::plugin::Manifest;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::{App, PluginSpec, read};

/// The store's entity type for a plugin's content, by plugin ID.
pub(crate) const ENTITY: &str = "pluginContent";

/// What a plugin shipped, as last loaded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Content {
    /// Each transform's source, by its name, `<plugin id>/<id>`.
    #[serde(default)]
    pub transforms: BTreeMap<String, String>,
    /// Each component, its ID `<plugin id>/<id>`.
    #[serde(default)]
    pub components: Vec<JsonValue>,
}

impl Content {
    /// Reads a plugin's content from its manifest and package: each
    /// transform module that loads and passes its type checks, and each
    /// component. One that doesn't is skipped with an error; the rest of
    /// the plugin is unaffected.
    pub(crate) fn read(plugin: &PluginSpec, manifest: &Manifest) -> Content {
        let mut out = Content::default();
        let dir = plugin.bundle.parent().unwrap_or(Path::new("."));
        for path in &manifest.transforms {
            let inside = !Path::new(path).components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir | std::path::Component::RootDir
                )
            });
            if !inside {
                tracing::error!(plugin = %plugin.id, %path, "a transform's path is outside the plugin's package");
                continue;
            }
            let source = match std::fs::read_to_string(dir.join(path)) {
                Ok(source) => source,
                Err(e) => {
                    tracing::error!(plugin = %plugin.id, %path, "cannot read a transform: {e}");
                    continue;
                }
            };
            match definition::load_checked(&source) {
                Ok(d) => {
                    out.transforms
                        .insert(format!("{}/{}", plugin.id, d.id), source);
                }
                Err(e) => {
                    tracing::error!(plugin = %plugin.id, %path, "a transform doesn't load: {}", e.message)
                }
            }
        }
        for component in &manifest.components {
            let mut json = serde_json::to_value(component).expect("a manifest encodes as JSON");
            let Some(id) = json
                .get("id")
                .and_then(JsonValue::as_str)
                .map(str::to_owned)
            else {
                tracing::error!(plugin = %plugin.id, "a component has no `id`");
                continue;
            };
            json["id"] = JsonValue::String(format!("{}/{id}", plugin.id));
            if json.get("slug").is_none() {
                json["slug"] = JsonValue::String(id);
            }
            out.components.push(json);
        }
        out
    }

    /// Loads its transforms into the core's sandbox.
    pub(crate) fn register_transforms(&self) {
        for (name, source) in &self.transforms {
            match definition::load_checked(source) {
                Ok(d) => {
                    if let Err(e) = definition::register(name, d) {
                        tracing::error!(transform = %name, "cannot load a plugin's transform: {e}");
                    }
                }
                Err(e) => {
                    tracing::error!(transform = %name, "a plugin's transform doesn't load: {}", e.message);
                }
            }
        }
    }

    /// Its components, parsed. One that doesn't parse is skipped with an error.
    pub(crate) fn components(&self) -> Vec<Component> {
        self.components
            .iter()
            .filter_map(|json| match Component::parse(json) {
                Ok(c) => Some(c),
                Err(e) => {
                    let id = json.get("id").and_then(JsonValue::as_str).unwrap_or("?");
                    let why: Vec<String> = e.into_iter().map(|p| p.message).collect();
                    tracing::error!(component = %id, "a plugin's component doesn't parse: {}", why.join("; "));
                    None
                }
            })
            .collect()
    }
}

impl App {
    /// Takes in what a plugin ships, once its manifest has loaded: keeps it,
    /// loads its transforms and puts its components among the project's,
    /// where they can be used as templates and children. Components that
    /// use them are filled again.
    pub(crate) fn load_plugin_content(&self, plugin: &PluginSpec, manifest: &Manifest) {
        let content = Content::read(plugin, manifest);
        if let Err(e) = self.put_entity(ENTITY, &plugin.id, &content) {
            tracing::error!(plugin = %plugin.id, "cannot keep a plugin's content: {e}");
        }
        content.register_transforms();
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut components = crate::write(&self.components);
            let prefix = format!("{}/", plugin.id);
            components.retain(|id, _| !id.starts_with(&prefix));
            for c in content.components() {
                components.insert(c.id.clone(), c);
            }
        }
        let all = read(&self.components).clone();
        let changed: Vec<Component> = all
            .values()
            .map(|c| c.filled(&all))
            .filter(|c| all.get(&c.id) != Some(c))
            .collect();
        for c in changed {
            if let Err(e) = self.apply_component(&c) {
                tracing::error!(component = %c.id, "cannot apply a component: {e}");
            }
            crate::write(&self.components).insert(c.id.clone(), c);
        }
        if let Err(e) = self.sync_lists(None) {
            tracing::error!("cannot list children's items: {e}");
        }
    }
}
