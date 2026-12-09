//! Headless Covalence IO server: the core, its plugin host, and an HTTP API.
//!
//! API (JSON). Flows and runs are in flow spec §9.
//!
//! | Method and path              | Does                                                     |
//! |------------------------------|----------------------------------------------------------|
//! | `GET /health`                | Host phase and journal position                          |
//! | `GET /plugins`               | Configured plugins and their manifests, once loaded      |
//! | `GET /connections`           | Connections                                              |
//! | `POST /connections`          | Creates a connection: `{plugin, alias, config, mode?}`   |
//! | `DELETE /connections/{id}`   | Deletes a connection, by ID or alias; `409` for `core` and custom connections |
//! | `GET /state?path=vh.outputs` | Leaves at or below a text path (all state without one); `flow.*` and `vars.*` included |
//! | `POST /actions`              | Requests an action: `{action: "vh.route", params}`       |
//! | `GET /journal?from&limit`    | Journal entries, oldest first; `instance`, `key` and `template` filter them (composition spec §5) |
//! | `GET /journal/{seq}/why`     | The cause chain from an entry back to its root           |
//! | `GET /ws`                    | Live state, journal and host status (see `ws`)           |
//! | `GET /flows`                 | Flows                                                    |
//! | `POST /flows`                | Creates a flow: `201 {flow, warnings}` or `422 {errors, warnings}` |
//! | `GET /flows/{id}`            | One flow                                                 |
//! | `PUT /flows/{id}`            | Replaces a flow; same answers as `POST /flows`           |
//! | `DELETE /flows/{id}`         | Deletes a flow and cancels its runs; `409` for a template with instances |
//! | `POST /flows/{id}/detach`    | Turns an instance into plain flows: `{flows}` (composition spec §5) |
//! | `POST /flows/{id}/run`       | Fires the `api` trigger: `{matched, status, run?, reason?}` |
//! | `GET /runs?flow`             | Active, queued and recent runs, newest first; also `instance`, `key`, `template` |
//! | `GET /runs/{run}`            | One run                                                  |
//! | `POST /runs/{run}/cancel`    | Cancels a run: `202 {run, status}`                       |
//! | `POST /expressions/evaluate` | Previews an expression: `{source, trigger?}` → `{value?, error?, reads}` |
//! | `POST /batch`                | Edits across entities, checked as a whole and saved all or nothing (see `batch`) |
//! | `GET /devices?plugin`        | HID and serial devices, who holds each, and offers (see `devices`) |
//! | `GET /connections/{id}/traffic` | Each of the connection's transport handles and its recent traffic |
//!
//! Surfaces and components are in surfaces spec §9, composition spec §7
//! and bindings spec §2. Every entity type has the flows' five routes, from
//! one generic implementation (`entity`), with `{surface | component,
//! warnings}` in place of `{flow, warnings}`. Deleting an entity deletes or
//! clears whatever refers to it, as each reference says.
//!
//! | Method and path                     | Does                                              |
//! |-------------------------------------|---------------------------------------------------|
//! | `GET, POST /surfaces`               | Surfaces                                          |
//! | `GET, PUT, DELETE /surfaces/{id}`   | One surface. Deleting it detaches it              |
//! | `POST /surfaces/{id}/current`       | Navigates `main`: `{group?, component: id \| null}`, once it's drawn |
//! | `GET /surfaces/{id}/controls`       | The controls it last attached with                |
//! | `GET /surface/{id}`                 | The web surface's WebSocket (see `web_surface`)    |
//! | `GET, POST /components?shown`       | Components, with their bindings; only shown ones with `shown=true` |
//! | `GET, PUT, DELETE /components/{id}` | One component                                     |
//! | `GET /components/problems`          | Each failing `show` field's and binding property's last error |
//! | `POST /components/preview`          | `{binding, size?}` → `{look, props, image}`, the key as it would be drawn |
//! | `GET, POST /variables`              | Variables (dataflow spec §6)                      |
//! | `GET, PUT, DELETE /variables/{id}`  | One variable. Deleting a computed one removes its value |
//! | `GET, POST /custom-connections`             | Custom connections (composition spec §6)        |
//! | `GET, PUT, DELETE /custom-connections/{id}` | One custom connection                                     |
//! | `GET, POST /transforms`             | The project's transforms (dataflow spec §4.4)      |
//! | `GET, PUT, DELETE /transforms/{id}` | One transform. One that's used can't be deleted   |
//! | `POST /transforms/test`             | `{source, options?, steps}` → `{definition, trace, error?}`: a definition over steps, unsaved |
//!
//! Any other path is the built web UI, when there is one (see `ui`).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use covalence_core::binding::{self, ControlBinding};
use covalence_core::component::Component;
use covalence_core::dataflow::Dataflow;
use covalence_core::engine::{ActionOutcome, ActionRequest, Actions};
use covalence_core::expr::{self, QuickJs};
use covalence_core::flow::runtime::{STATE_ROOT, VARS_ROOT};
use covalence_core::flow::{self, Flow, FlowId, Runtime};
use covalence_core::host::{HostConfig, HostPhase};
use covalence_core::journal::{DEFAULT_RING_CAPACITY, Journal, JournalError};
use covalence_core::select::TargetView;
use covalence_core::state::ConnId;
use covalence_core::surface::gesture::Timing;
use covalence_core::surface::render::Renderer;
use covalence_core::surface::{self, ComponentId, Surface, SurfaceId, Surfaces};
use covalence_core::variable::Variable;
use covalence_core::{Core, CoreError, Shared};
use covalence_protocol::connection::{ConnCreate, ConnMode};
use covalence_protocol::plugin::{Manifest, Permissions, PluginLoad};
use covalence_protocol::state::PathSegment;
use covalence_protocol::{Object, Value};
use covalence_store::Store;
use serde::{Deserialize, Serialize};

mod api;
mod batch;
mod conn_state;
mod core_actions;
mod custom_connections;
mod detach;
mod devices;
mod entity;
mod flows;
mod lists;
mod plugin_content;
mod plugin_surfaces;
mod surfaces;
mod transforms;
mod ui;
mod variables;
mod web_surface;
mod ws;

pub use api::router;
pub use entity::{EntityKind, OnDelete, Ref};
pub use ui::{DEFAULT_UI_DIR, with_ui};

/// Entity type for connections in the store.
const CONNECTION: &str = "connection";

/// The current component of each surface's `main` group, by surface ID: kept so
/// a surface shows it again after a restart, in place of its start component.
const SHOWN_ENTITY: &str = "surface_shown";

#[derive(Serialize, Deserialize)]
struct Shown {
    surface: SurfaceId,
    component: Option<ComponentId>,
}

/// Roots that aliases may not take (state spec §1.1): the reserved roots,
/// `core`, the core connection's alias (core actions §1), and `self`, a
/// component field's surface (dataflow §8).
const RESERVED_ROOTS: &[&str] = &[
    "vars",
    "sys",
    "surface",
    "component",
    "flow",
    "core",
    "self",
];

/// A plugin the server makes available: `io.covalence.videohub@0.1.0=plugins/videohub/mod.ts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSpec {
    pub id: String,
    pub version: String,
    /// The bundle passed to `plugin.load`. Relative paths are resolved against the root.
    pub bundle: PathBuf,
}

impl std::str::FromStr for PluginSpec {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let usage = || format!("expected <id>@<version>=<bundle>, got {s:?}");
        let (name, bundle) = s.split_once('=').ok_or_else(usage)?;
        let (id, version) = name.split_once('@').ok_or_else(usage)?;
        if id.is_empty() || version.is_empty() || bundle.is_empty() {
            return Err(usage());
        }
        Ok(PluginSpec {
            id: id.to_owned(),
            version: version.to_owned(),
            bundle: bundle.into(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Holds `covalence.db`.
    pub data_dir: PathBuf,
    /// The repository, or later the install directory: the plugin host and
    /// first-party plugins live under it.
    pub root: PathBuf,
    pub plugins: Vec<PluginSpec>,
    /// The `deno` executable.
    pub deno: PathBuf,
    /// Where devices come from.
    pub devices: DeviceSource,
}

/// Where the server finds HID and serial devices.
#[derive(Clone, Default)]
pub enum DeviceSource {
    /// None: the device layer is off.
    #[default]
    None,
    /// The OS's.
    System,
    /// A stand-in, such as `covalence_devices::fake::Fake`.
    Backend(Arc<dyn covalence_devices::Backend>),
}

impl std::fmt::Debug for DeviceSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            DeviceSource::None => "None",
            DeviceSource::System => "System",
            DeviceSource::Backend(_) => "Backend(..)",
        })
    }
}

impl DeviceSource {
    fn start(&self) -> Option<covalence_devices::Devices> {
        match self {
            DeviceSource::None => None,
            DeviceSource::System => Some(covalence_devices::Devices::system()),
            DeviceSource::Backend(backend) => Some(covalence_devices::Devices::new(
                backend.clone(),
                covalence_devices::Settings::default(),
            )),
        }
    }
}

impl Config {
    /// The first-party plugins.
    pub fn default_plugins() -> Vec<PluginSpec> {
        [
            "io.covalence.videohub@0.1.0=plugins/videohub/mod.ts",
            "io.covalence.streamdeck@0.1.0=plugins/streamdeck/mod.ts",
        ]
        .iter()
        .map(|s| s.parse().expect("valid spec"))
        .collect()
    }

    /// The Deno plugin host, with the coarse allowlist from
    /// `packages/plugin-host/README.md` (plugin protocol spec §13.5).
    fn host_config(&self) -> HostConfig {
        let root = self.root.display();
        let mut config = HostConfig::new(&self.deno);
        config.args = vec![
            "run".into(),
            "--no-prompt".into(),
            format!("--config={root}/deno.json"),
            format!("--allow-read={root}/packages,{root}/plugins"),
            "--allow-net".into(),
            "--allow-env=COVALENCE_PROTOCOL_DEBUG".into(),
            format!("{root}/packages/plugin-host/main.ts"),
        ];
        config
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("cannot create {0}: {1}")]
    DataDir(PathBuf, std::io::Error),
    #[error("cannot resolve {0}: {1}")]
    Root(PathBuf, std::io::Error),
    #[error(transparent)]
    Store(#[from] covalence_store::StoreError),
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error("stored {kind} {id} is unreadable: {source}")]
    Entity {
        kind: &'static str,
        id: String,
        source: serde_json::Error,
    },
}

/// A connection as stored in the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: ConnId,
    pub plugin: String,
    pub version: String,
    pub alias: String,
    pub config: serde_json::Map<String, serde_json::Value>,
    pub mode: ConnMode,
    /// Resolved from the manifest's templates. Not enforced yet (plugin protocol spec §13.5).
    pub permissions: Permissions,
}

impl Connection {
    fn create_params(&self) -> ConnCreate {
        ConnCreate {
            plugin: self.plugin.clone(),
            version: self.version.clone(),
            alias: self.alias.clone(),
            config: json_object_to_value(&self.config),
            secrets: BTreeMap::new(),
            permissions: self.permissions.clone(),
            mode: self.mode,
            isolate: false,
        }
    }
}

pub struct App {
    core: Core,
    plugins: Vec<PluginSpec>,
    /// Project entities. The journal has its own connection to the same file.
    store: Mutex<Store>,
    conns: RwLock<BTreeMap<ConnId, Connection>>,
    flows: RwLock<BTreeMap<FlowId, Flow>>,
    /// Runs the flows in `flows`.
    runtime: Runtime,
    /// Compiles and evaluates expressions, for the runtime and validation.
    evaluator: Arc<QuickJs>,
    surface_entities: RwLock<BTreeMap<SurfaceId, Surface>>,
    components: RwLock<BTreeMap<String, Component>>,
    /// Every component's bindings as the running core has them, by
    /// `<component>/<binding>` (composition spec §7.1).
    bindings: RwLock<BTreeMap<String, ControlBinding>>,
    /// Attaches surfaces and draws the bindings of the components they show.
    surfaces: Surfaces,
    /// Evaluates `expr` bindings for previews, with the binding worker's limit.
    binding_evaluator: QuickJs,
    /// Draws previews.
    renderer: Mutex<Renderer>,
    /// Held while an entity is checked and stored, so slugs stay unique.
    pub(crate) saving: Mutex<()>,
    /// Set at shutdown, so long-lived WebSocket sessions let go of the app.
    closing: tokio::sync::watch::Sender<bool>,
    /// HID and serial devices, unless they're off.
    devices: Option<covalence_devices::Devices>,
    variables: RwLock<BTreeMap<String, Variable>>,
    /// Computed variables', helpers' and params' cells, and their sinks
    /// (dataflow §5).
    dataflow: Arc<Dataflow>,
    /// The surfaces each component has been shown on, which have its bindings'
    /// surface-scoped helpers (surfaces spec §11.4).
    shown_on: Mutex<BTreeMap<ComponentId, BTreeSet<SurfaceId>>>,
    /// What each `forEach` child's list read when it was last listed, by
    /// the list's ID (composition spec §8.2).
    list_reads: RwLock<BTreeMap<String, BTreeSet<covalence_core::state::StatePath>>>,
    /// The shown components each component last applied as, by its ID:
    /// itself, or a shown instance's items (composition spec §4).
    shown_before: Mutex<BTreeMap<ComponentId, Vec<ComponentId>>>,
    /// Custom connections, instances with their templates' bodies
    /// (composition spec §6).
    custom_connections:
        RwLock<BTreeMap<String, covalence_core::custom_connection::CustomConnection>>,
    /// The project's transforms (dataflow spec §4.4).
    transforms: RwLock<BTreeMap<String, covalence_core::project_transform::ProjectTransform>>,
    /// The connections each custom connection last ran as: itself, or its items.
    connection_ids_of: RwLock<BTreeMap<String, Vec<String>>>,
    /// Each custom connection's writable state paths, by connection ID, as
    /// last given values (composition spec §6.1).
    writable_of: RwLock<BTreeMap<String, BTreeSet<String>>>,
    /// Each shown component's writable state, its children's included, by
    /// the shown component's ID, as last given values (composition spec §7.5).
    component_writable: RwLock<BTreeMap<ComponentId, BTreeSet<covalence_core::state::StatePath>>>,
}

impl App {
    /// Opens the project, starts the core and the plugin host, and registers
    /// the plugins and stored connections. Must be called inside a tokio runtime.
    pub fn start(config: Config) -> Result<Arc<App>, StartError> {
        std::fs::create_dir_all(&config.data_dir)
            .map_err(|e| StartError::DataDir(config.data_dir.clone(), e))?;
        let root = config
            .root
            .canonicalize()
            .map_err(|e| StartError::Root(config.root.clone(), e))?;
        let config = Config { root, ..config };

        let db = config.data_dir.join("covalence.db");
        let journal = Journal::with_store(Store::open(&db)?, DEFAULT_RING_CAPACITY)?;
        let store = Store::open(&db)?;
        let core = Core::start(Shared::new(journal), config.host_config());

        let plugins: Vec<PluginSpec> = config
            .plugins
            .iter()
            .map(|p| PluginSpec {
                bundle: resolve(&config.root, &p.bundle),
                ..p.clone()
            })
            .collect();

        let conns = load(&store, CONNECTION, |c: &Connection| c.id.clone())?;
        // What plugins shipped, as last loaded, and the project's transforms
        // load first: entities that use them name them (dataflow spec §4.4).
        let mut shipped: Vec<plugin_content::Content> = Vec::new();
        for row in store.entities(plugin_content::ENTITY)? {
            match serde_json::from_str::<plugin_content::Content>(&row.body) {
                Ok(content) => {
                    content.register_transforms();
                    shipped.push(content);
                }
                Err(e) => {
                    tracing::error!(plugin = %row.id, "a plugin's kept content doesn't read: {e}")
                }
            }
        }
        let project_transforms =
            load_kind::<covalence_core::project_transform::ProjectTransform>(&store)?;
        for t in project_transforms.values() {
            transforms::register(t);
        }
        // Flows were validated when they were saved; they aren't checked again
        // here (flow spec §8.4).
        let flows = load_kind::<Flow>(&store)?;
        let surface_entities = load_kind::<Surface>(&store)?;
        let mut components = load_kind::<Component>(&store)?;
        // Plugins' components can be used as templates and children (composition spec §7).
        for c in shipped.iter().flat_map(plugin_content::Content::components) {
            components.insert(c.id.clone(), c);
        }
        // Instances are kept with their templates' bodies, and children as
        // parts (composition spec §2, §8).
        let stored = components.clone();
        for c in components.values_mut() {
            *c = c.filled(&stored);
        }
        let bindings: BTreeMap<String, ControlBinding> = components
            .values()
            .flat_map(Component::shown_all)
            .flat_map(Component::runtime_bindings)
            .map(|b| (b.id.clone(), b))
            .collect();
        let variables = load_kind::<Variable>(&store)?;
        // Custom connections are kept with their templates' bodies (composition spec §6).
        let stored_custom_connections =
            load_kind::<covalence_core::custom_connection::CustomConnection>(&store)?;
        let custom_connections: BTreeMap<
            String,
            covalence_core::custom_connection::CustomConnection,
        > = stored_custom_connections
            .values()
            .map(|c| (c.id.clone(), c.filled(&stored_custom_connections)))
            .collect();
        let mut aliases = alias_map(&conns);
        let mut targets = target_views(&conns);
        for c in custom_connections.values().filter(|c| c.runs()) {
            aliases.insert(c.alias.clone(), c.id.clone());
        }
        for c in custom_connections
            .values()
            .flat_map(|c| c.connections(&custom_connections))
        {
            targets.push(TargetView {
                kind: covalence_core::select::TargetKind::Connection,
                id: c.id.clone(),
                plugin: covalence_core::custom_connection::PLUGIN.into(),
                template: c.template.clone(),
            });
        }
        // Variables come back before any trigger is armed (dataflow §6):
        // persisted values first, so reducers resume from them, then cells.
        let dataflow = Arc::new(Dataflow::start(core.shared()));
        dataflow.set_aliases(aliases.clone());
        for c in custom_connections
            .values()
            .flat_map(|c| c.connections(&custom_connections))
        {
            let (params, cells) = c.cells();
            dataflow.replace(
                &covalence_core::compose::param_prefix(&c.id, None),
                params,
                None,
            );
            dataflow.replace(
                &covalence_core::custom_connection::CustomConnection::cell_prefix(&c.id),
                cells,
                None,
            );
        }
        let writable_of: BTreeMap<String, BTreeSet<String>> = custom_connections
            .values()
            .flat_map(|c| c.connections(&custom_connections))
            .map(|conn| {
                let paths =
                    custom_connections::sync_writable(core.shared(), &conn, &BTreeSet::new());
                (conn.id.clone(), paths)
            })
            .collect();
        variables::restore(core.shared(), &store, &variables);
        for var in variables.values() {
            if let Some(cell) = var.cell() {
                dataflow.put(cell, None);
            }
        }
        let mut component_writable = BTreeMap::new();
        for component in components.values() {
            dataflow.replace(
                &covalence_core::compose::param_prefix(&component.id, None),
                component.param_cells(),
                None,
            );
            for shown in component.shown_all() {
                dataflow.replace(
                    &covalence_core::component::cell_prefix(&shown.id),
                    shown.state_cells(),
                    None,
                );
                let now = surfaces::sync_component_state(core.shared(), shown, &BTreeSet::new());
                component_writable.insert(shown.id.clone(), now);
            }
        }
        // What each surface showed last: it shows it again when it attaches,
        // and its surface-scoped helpers on that component are there from the start.
        let kept_shown = load(&store, SHOWN_ENTITY, |s: &Shown| s.surface.clone())?;
        let mut shown_on: BTreeMap<ComponentId, BTreeSet<SurfaceId>> = BTreeMap::new();
        for shown in kept_shown.values() {
            if let Some(component) = &shown.component
                && surface_entities.contains_key(&shown.surface)
            {
                shown_on
                    .entry(component.clone())
                    .or_default()
                    .insert(shown.surface.clone());
            }
        }
        for b in bindings.values() {
            if let Some(component) = components
                .values()
                .flat_map(Component::shown_all)
                .find(|c| c.id == b.component)
            {
                dataflow.replace(
                    &binding::helper_cell_id(&b.id, ""),
                    helper_cells(b, &component.slug, &shown_on, &surface_entities, None),
                    None,
                );
            }
        }
        let surfaces = Surfaces::new(core.shared().clone(), Timing::default());
        surfaces.set_aliases(aliases.clone());
        for component in components.values().flat_map(Component::shown_all) {
            surfaces.set_component(component.clone())?;
        }
        for surface in surface_entities.values() {
            surfaces.set_surface(surface.clone())?;
        }
        for binding in bindings.values() {
            surfaces.set_binding(binding.clone());
        }
        for shown in kept_shown.into_values() {
            surfaces.restore_shown(&shown.surface, shown.component)?;
        }

        let evaluator = Arc::new(QuickJs::default());
        let devices = config.devices.start();
        if let Some(devices) = &devices {
            core.host().io().set_devices(devices.clone());
        }
        let shown_before: BTreeMap<ComponentId, Vec<ComponentId>> = components
            .values()
            .map(|c| {
                let ids = c.shown_all().iter().map(|s| s.id.clone()).collect();
                (c.id.clone(), ids)
            })
            .collect();
        let app = Arc::new_cyclic(|app: &Weak<App>| {
            core.set_core_actions(Arc::new(core_actions::AppCore(app.clone())));
            core.host()
                .set_surfaces(Arc::new(plugin_surfaces::AppSurfaces::new(app.clone())));
            let runtime = Runtime::start(
                core.shared().clone(),
                Arc::new(AppActions(app.clone())),
                evaluator.clone(),
            );
            dataflow.set_actions(Arc::new(AppActions(app.clone())));
            runtime.set_aliases(aliases.clone());
            runtime.set_targets(targets.clone());
            runtime.set_read_only(variables::read_only(&variables));
            runtime.set_cells(dataflow.clone());
            for flow in flows.values() {
                flows::place(&runtime, flow, &flows, &components, &custom_connections);
            }
            if let Err(e) = runtime.startup("boot") {
                tracing::error!("cannot journal sys:startup: {e}");
            }
            let keeping = app.clone();
            // A surface has a component's surface-scoped helpers once it's
            // shown the component: as its `main` group's current component, even
            // detached, or active (surfaces spec §11.4).
            surfaces.on_shown(Arc::new(move |surface, component| {
                if let Some(app) = keeping.upgrade() {
                    app.keep_shown(surface, component);
                    if let Some(component) = component {
                        app.shown_on_surface(surface, component);
                    }
                }
            }));
            let adding = app.clone();
            surfaces.on_active(Arc::new(move |surface, component| {
                if let Some(app) = adding.upgrade() {
                    app.shown_on_surface(surface, component);
                }
            }));
            App {
                core,
                plugins,
                store: Mutex::new(store),
                conns: RwLock::new(conns),
                flows: RwLock::new(flows),
                runtime,
                evaluator,
                surface_entities: RwLock::new(surface_entities),
                components: RwLock::new(components),
                bindings: RwLock::new(bindings),
                surfaces,
                binding_evaluator: QuickJs::new(expr::Limits {
                    time: binding::worker::EXPR_TIME,
                    ..expr::Limits::default()
                }),
                renderer: Mutex::new(Renderer::default()),
                saving: Mutex::new(()),
                closing: tokio::sync::watch::Sender::new(false),
                devices,
                variables: RwLock::new(variables),
                dataflow,
                shown_on: Mutex::new(shown_on),
                list_reads: RwLock::default(),
                connection_ids_of: RwLock::new(
                    custom_connections
                        .values()
                        .map(|c| {
                            (
                                c.id.clone(),
                                c.connections(&custom_connections)
                                    .into_iter()
                                    .map(|c| c.id)
                                    .collect(),
                            )
                        })
                        .collect(),
                ),
                writable_of: RwLock::new(writable_of),
                component_writable: RwLock::new(component_writable),
                custom_connections: RwLock::new(custom_connections),
                transforms: RwLock::new(project_transforms),
                shown_before: Mutex::new(shown_before),
            }
        });
        {
            let _saving = app.saving.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = app.sync_lists(None) {
                tracing::error!("cannot list children's items: {e}");
            }
        }
        conn_state::spawn(&app);
        custom_connections::spawn_events(&app);
        app.publish_conns();
        lists::spawn(&app);
        variables::spawn_persisting(&app);
        devices::spawn(&app);
        let registering = app.clone();
        tokio::spawn(async move { registering.register().await });
        Ok(app)
    }

    /// Registers plugins and stored connections with the host supervisor,
    /// which loads and creates them whenever the host (re)starts.
    async fn register(&self) {
        let host = self.core.host();
        for plugin in &self.plugins {
            let load = PluginLoad {
                plugin: plugin.id.clone(),
                version: plugin.version.clone(),
                bundle: plugin.bundle.display().to_string(),
            };
            if let Err(e) = host.load_plugin(load).await {
                tracing::error!(plugin = %plugin.id, "cannot load plugin: {e}");
            }
        }
        let conns: Vec<Connection> = self.conns().values().cloned().collect();
        for conn in conns {
            if let Some(manifest) = self.manifest(&conn.plugin).await {
                self.publish_actions(&conn.id, &manifest);
            }
            if let Err(e) = host.create_connection(&conn.id, conn.create_params()).await {
                tracing::error!(alias = %conn.alias, "cannot create connection: {e}");
            }
        }
        // What plugins ship with no code of their own running, once the host
        // has loaded them (plugin protocol spec §4). Until then, what they
        // shipped last time is what runs.
        if self.host_ready(Duration::from_secs(60)).await {
            for plugin in &self.plugins {
                if let Some(manifest) = self.manifest(&plugin.id).await {
                    self.load_plugin_content(plugin, &manifest);
                }
            }
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    fn conns(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<ConnId, Connection>> {
        self.conns.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Evaluates an expression against live state, for the editor's preview.
    /// Blocks for up to the evaluation time limit.
    pub fn evaluate(&self, source: &str, trigger: Option<&Value>) -> expr::Evaluation {
        let aliases = self.aliases();
        let mut scope = expr::Scope::new(&self.core.shared().state, &aliases);
        scope.trigger = trigger;
        expr::Evaluator::evaluate(self.evaluator.as_ref(), source, &scope)
    }

    /// Makes a binding's helper cells match it (surfaces §4.3), for a
    /// component with this slug.
    pub(crate) fn sync_helpers_on(&self, b: &ControlBinding, component_slug: &str) {
        self.sync_helpers_with(b, component_slug, None);
    }

    /// [`sync_helpers_on`](Self::sync_helpers_on), with one surface's new
    /// entity in place of the stored one.
    fn sync_helpers_with(
        &self,
        b: &ControlBinding,
        component_slug: &str,
        renamed: Option<&Surface>,
    ) {
        let cells = {
            let shown_on = self.shown_on.lock().unwrap_or_else(|e| e.into_inner());
            helper_cells(
                b,
                component_slug,
                &shown_on,
                &read(&self.surface_entities),
                renamed,
            )
        };
        self.dataflow
            .replace(&binding::helper_cell_id(&b.id, ""), cells, None);
    }

    /// Re-syncs the bindings with surface-scoped helpers on these components.
    fn sync_surface_helpers(&self, components: &BTreeSet<ComponentId>, renamed: Option<&Surface>) {
        let bindings: Vec<ControlBinding> = read(&self.bindings)
            .values()
            .filter(|b| components.contains(&b.component) && b.has_surface_helpers())
            .cloned()
            .collect();
        for b in bindings {
            let slug = read(&self.components)
                .values()
                .flat_map(Component::shown_all)
                .find(|c| c.id == b.component)
                .map(|l| l.slug.clone());
            if let Some(slug) = slug {
                self.sync_helpers_with(&b, &slug, renamed);
            }
        }
    }

    /// A surface shows a component: the first time, its bindings' surface-scoped
    /// helpers get a cell on that surface, kept until the binding or the
    /// surface is deleted (surfaces spec §11.4). Called with the surfaces locked.
    fn shown_on_surface(&self, surface: &str, component: &str) {
        let new = self
            .shown_on
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(component.to_owned())
            .or_default()
            .insert(surface.to_owned());
        if new {
            self.sync_surface_helpers(&BTreeSet::from([component.to_owned()]), None);
        }
    }

    /// A surface's slug changed: its helpers' cells move with it.
    pub(crate) fn surface_renamed(&self, surface: &Surface) {
        let components: BTreeSet<ComponentId> = self
            .shown_on
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, on)| on.contains(&surface.id))
            .map(|(component, _)| component.clone())
            .collect();
        self.sync_surface_helpers(&components, Some(surface));
    }

    /// A surface was deleted: its helpers go with it.
    pub(crate) fn forget_surface(&self, surface: &str) {
        let mut components = BTreeSet::new();
        for (component, on) in self
            .shown_on
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter_mut()
        {
            if on.remove(surface) {
                components.insert(component.clone());
            }
        }
        self.sync_surface_helpers(&components, None);
    }

    /// A component was deleted; its bindings, and their cells, go with it.
    pub(crate) fn forget_component(&self, component: &str) {
        self.shown_on
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(component);
    }

    /// Tells the runtime the current aliases, after a connection changes.
    pub(crate) fn sync_aliases(&self) {
        let aliases = self.aliases();
        let targets = self.target_views();
        self.surfaces.set_aliases(aliases.clone());
        self.dataflow.set_aliases(aliases.clone());
        self.runtime.set_aliases(aliases);
        self.runtime.set_targets(targets);
        self.publish_conns();
    }

    /// Every connection as target selectors see it: plugins' and custom connections'.
    pub(crate) fn target_views(&self) -> Vec<TargetView> {
        let mut targets = target_views(&self.conns());
        targets.extend(self.custom_connection_views());
        targets
    }

    fn conn_by_alias(&self, alias: &str) -> Option<Connection> {
        self.conns().values().find(|c| c.alias == alias).cloned()
    }

    /// Every state root the API shows, by its key in the state tree: each
    /// connection's ID under its alias, and the core's `flow`, `vars`,
    /// `surface`, `component` and `sys` roots.
    pub(crate) fn state_roots(&self) -> BTreeMap<ConnId, String> {
        let mut roots: BTreeMap<ConnId, String> = self
            .conns()
            .iter()
            .map(|(id, c)| (id.clone(), c.alias.clone()))
            .collect();
        // Custom connections, under their aliases (composition spec §6).
        for c in read(&self.custom_connections).values().filter(|c| c.runs()) {
            roots.insert(c.id.clone(), c.alias.clone());
        }
        roots.insert(STATE_ROOT.into(), STATE_ROOT.into());
        roots.insert(VARS_ROOT.into(), VARS_ROOT.into());
        roots.insert(surface::STATE_ROOT.into(), surface::STATE_ROOT.into());
        // Component-scoped helpers' values (surfaces spec §3).
        let component = covalence_core::source::Root::Component.as_str();
        roots.insert(component.into(), component.into());
        // What the core knows of each connection (plugin protocol spec §13.9).
        roots.insert("sys".into(), "sys".into());
        roots
    }

    /// Every connection's ID, and `core`'s: what a sink or a step may
    /// target (core actions §1).
    pub(crate) fn conn_ids(&self) -> BTreeSet<ConnId> {
        let mut ids: BTreeSet<ConnId> = self.conns().keys().cloned().collect();
        ids.insert(covalence_core::core_conn::CORE.into());
        ids.extend(self.custom_connection_ids());
        ids
    }

    /// Every flow, by ID.
    pub fn flows(&self) -> BTreeMap<FlowId, Flow> {
        read(&self.flows).clone()
    }

    /// Stores an entity as JSON, replacing any with the same ID.
    fn put_entity<T: Serialize>(
        &self,
        kind: &str,
        id: &str,
        entity: &T,
    ) -> Result<(), covalence_store::StoreError> {
        let body = serde_json::to_string(entity).expect("entities encode as JSON");
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .put_entity(kind, id, &body)?;
        Ok(())
    }

    /// Stores the component a surface shows, for after a restart.
    fn keep_shown(&self, surface: &str, component: Option<&str>) {
        let shown = Shown {
            surface: surface.to_owned(),
            component: component.map(str::to_owned),
        };
        if let Err(e) = self.put_entity(SHOWN_ENTITY, surface, &shown) {
            tracing::error!(%surface, "cannot store the component a surface shows: {e}");
        }
    }

    fn delete_entity(&self, kind: &str, id: &str) -> Result<(), covalence_store::StoreError> {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .delete_entity(kind, id)?;
        Ok(())
    }

    /// Waits until the plugin host is up, so manifests are available.
    async fn host_ready(&self, timeout: Duration) -> bool {
        let mut status = self.core.host().status();
        tokio::time::timeout(timeout, status.wait_for(|s| s.phase == HostPhase::Ready))
            .await
            .is_ok_and(|r| r.is_ok())
    }

    /// Checks, stores and creates a connection. `host_wait` is how long to
    /// wait for the plugin host, whose manifest the config is checked against.
    pub(crate) async fn add_connection(
        &self,
        plugin: &str,
        alias: String,
        mut config: serde_json::Map<String, serde_json::Value>,
        mode: ConnMode,
        host_wait: Duration,
    ) -> Result<Connection, AddError> {
        if !is_valid_alias(&alias) {
            return Err(AddError::InvalidAlias(alias));
        }
        if self.conn_by_alias(&alias).is_some()
            || self
                .entities::<covalence_core::custom_connection::CustomConnection>()
                .values()
                .any(|c| c.alias == alias)
        {
            return Err(AddError::AliasTaken(alias));
        }
        let Some(spec) = self.plugins.iter().find(|p| p.id == plugin) else {
            return Err(AddError::UnknownPlugin(plugin.to_owned()));
        };
        if !self.host_ready(host_wait).await {
            return Err(AddError::HostNotReady);
        }
        let Some(manifest) = self.manifest(&spec.id).await else {
            return Err(AddError::NotLoaded(spec.id.clone()));
        };

        apply_defaults(&manifest.config.schema, &mut config);
        let permissions =
            resolve_permissions(&manifest.permissions, &config).map_err(AddError::Permissions)?;
        let conn = Connection {
            id: ulid::Ulid::generate().to_string(),
            plugin: spec.id.clone(),
            version: spec.version.clone(),
            alias,
            config,
            mode,
            permissions,
        };

        self.put_entity(CONNECTION, &conn.id, &conn)
            .map_err(AddError::Store)?;
        write(&self.conns).insert(conn.id.clone(), conn.clone());
        self.sync_aliases();
        self.publish_actions(&conn.id, &manifest);

        // The connection stays registered even if the host rejects it, so it is
        // retried after a host restart; report the failure all the same.
        if let Err(e) = self
            .core
            .host()
            .create_connection(&conn.id, conn.create_params())
            .await
        {
            return Err(AddError::HostRejected {
                alias: conn.alias,
                error: e.to_string(),
            });
        }
        Ok(conn)
    }

    /// Deletes a connection: forgets it, stops it in the plugin host, which
    /// lets go of its devices, and clears its state. What refers to it is
    /// left as it is, to show as `unknownConnection` (plugin protocol spec
    /// §13.11). Returns it if there was one.
    pub(crate) async fn remove_connection(
        &self,
        id: &str,
    ) -> Result<Option<Connection>, covalence_store::StoreError> {
        let Some(conn) = self.conns().get(id).cloned() else {
            return Ok(None);
        };
        self.delete_entity(CONNECTION, id)?;
        write(&self.conns).remove(id);
        if let Err(e) = self.core.host().destroy_connection(id, "deleted").await {
            // It's out of the registry, so a host restart won't bring it back.
            tracing::warn!(alias = %conn.alias, "the host didn't stop a deleted connection: {e}");
        }
        let root = covalence_core::state::StatePath::root(id);
        self.core
            .shared()
            .state
            .mutate(|tree| ((), tree.delete(&root)));
        self.forget_conn_state(id);
        self.sync_aliases();
        Ok(Some(conn))
    }

    async fn manifest(&self, plugin: &str) -> Option<Manifest> {
        self.core.host().manifest(plugin).await
    }

    /// Stops the plugin host. Waits for other holders of the app (request
    /// handlers) to finish first, for up to a few seconds.
    pub async fn shutdown(self: Arc<Self>) {
        self.closing.send_replace(true);
        self.runtime.shutdown().await;
        let mut app = self;
        for _ in 0..50 {
            match Arc::try_unwrap(app) {
                Ok(app) => return app.core.shutdown().await,
                Err(shared) => app = shared,
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        tracing::warn!("app still in use at shutdown; dropping the host");
    }
}

/// Why a connection wasn't created.
#[derive(Debug, thiserror::Error)]
pub enum AddError {
    #[error(
        "{0:?} is not a valid alias: use letters, digits and _, not starting with a digit, and not a reserved root or a name expressions already use"
    )]
    InvalidAlias(String),
    #[error("alias {0:?} is taken")]
    AliasTaken(String),
    #[error("unknown plugin {0:?}")]
    UnknownPlugin(String),
    #[error("the plugin host is not ready")]
    HostNotReady,
    #[error("plugin {0} is not loaded")]
    NotLoaded(String),
    #[error("{0}")]
    Permissions(String),
    #[error(transparent)]
    Store(covalence_store::StoreError),
    #[error("connection {alias} saved, but the host rejected it: {error}")]
    HostRejected { alias: String, error: String },
}

/// A saved entity and its warnings.
pub type SaveResult<T = Flow> = Result<(T, Vec<flow::Problem>), SaveError>;

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("it has problems")]
    Invalid {
        errors: Vec<flow::Problem>,
        warnings: Vec<flow::Problem>,
    },
    #[error("it doesn't exist")]
    NotFound,
    /// It can't be done as things are: a template with instances can't be deleted.
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Store(#[from] covalence_store::StoreError),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

impl SaveError {
    fn invalid(errors: Vec<flow::Problem>) -> Self {
        SaveError::Invalid {
            errors,
            warnings: Vec::new(),
        }
    }
}

/// Gives an entity from the API its ID: a new one, or `id`'s from the URL,
/// which must exist and which the body may repeat but not contradict.
fn assign_id(
    entity_id: &mut String,
    id: Option<&str>,
    exists: impl Fn(&str) -> bool,
) -> Result<(), SaveError> {
    match id {
        None => *entity_id = ulid::Ulid::generate().to_string(),
        Some(id) if !exists(id) => return Err(SaveError::NotFound),
        Some(id) if !entity_id.is_empty() && entity_id != id => {
            return Err(SaveError::invalid(vec![flow::Problem {
                path: vec![PathSegment::Key("id".into())],
                code: flow::Code::Invalid,
                message: format!("id {entity_id:?} doesn't match the URL's {id:?}"),
                at: None,
            }]));
        }
        Some(id) => *entity_id = id.to_owned(),
    }
    Ok(())
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|e| e.into_inner())
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|e| e.into_inner())
}

/// Lets the flow runtime, which lives inside the app, request actions from
/// the app's core without keeping the app alive.
struct AppActions(Weak<App>);

impl Actions for AppActions {
    fn request_action(
        &self,
        req: ActionRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ActionOutcome, CoreError>> + Send + '_>> {
        let app = self.0.upgrade();
        Box::pin(async move {
            match app {
                Some(app) => app.core.request_action(req).await,
                None => Err(CoreError::UnknownConnection(req.target.id)),
            }
        })
    }

    fn describe(
        &self,
        target: &covalence_core::select::Target,
    ) -> Option<covalence_core::core_conn::TargetInfo> {
        self.0.upgrade()?.core.describe(target)
    }

    fn params_schema<'a>(
        &'a self,
        conn: &'a str,
        action: &'a str,
    ) -> Pin<Box<dyn Future<Output = Option<serde_json::Value>> + Send + 'a>> {
        let app = self.0.upgrade();
        Box::pin(async move {
            let app = app?;
            let plugin = app.conns().get(conn)?.plugin.clone();
            let manifest = app.manifest(&plugin).await?;
            let def = manifest.actions.iter().find(|a| a.id == action)?;
            serde_json::to_value(&def.params).ok()
        })
    }
}

/// Connection IDs by alias, for expressions.
fn alias_map(conns: &BTreeMap<ConnId, Connection>) -> BTreeMap<String, ConnId> {
    conns
        .values()
        .map(|c| (c.alias.clone(), c.id.clone()))
        .collect()
}

/// Connections as target selectors see them.
fn target_views(conns: &BTreeMap<ConnId, Connection>) -> Vec<TargetView> {
    conns
        .values()
        .map(|c| TargetView {
            kind: covalence_core::select::TargetKind::Connection,
            id: c.id.clone(),
            plugin: c.plugin.clone(),
            template: None,
        })
        .collect()
}

/// Reads every stored entity of one type, keyed by `id`.
/// Every stored entity of a type, by ID.
fn load_kind<K: EntityKind>(store: &Store) -> Result<BTreeMap<String, K>, StartError> {
    load(store, K::TYPE, |e: &K| e.id().to_owned())
}

fn load<T: serde::de::DeserializeOwned>(
    store: &Store,
    kind: &'static str,
    id: impl Fn(&T) -> String,
) -> Result<BTreeMap<String, T>, StartError> {
    let mut out = BTreeMap::new();
    for row in store.entities(kind)? {
        let entity: T = serde_json::from_str(&row.body).map_err(|source| StartError::Entity {
            kind,
            id: row.id.clone(),
            source,
        })?;
        out.insert(id(&entity), entity);
    }
    Ok(out)
}

fn resolve(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    }
}

fn json_to_value(json: &serde_json::Value) -> Value {
    covalence_protocol::to_value(json).expect("JSON always encodes as MessagePack")
}

fn json_object_to_value(json: &serde_json::Map<String, serde_json::Value>) -> Object {
    json.iter()
        .map(|(k, v)| (k.clone(), json_to_value(v)))
        .collect()
}

/// Fills top-level config properties the user left out with the defaults in
/// the plugin's config schema.
fn apply_defaults(schema: &Object, config: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(Value::Map(properties)) = schema.get("properties") else {
        return;
    };
    for (name, property) in properties {
        let (Some(name), Value::Map(fields)) = (name.as_str(), property) else {
            continue;
        };
        let default = fields.iter().find(|(k, _)| k.as_str() == Some("default"));
        if let (false, Some((_, default))) = (config.contains_key(name), default)
            && let Ok(json) = serde_json::to_value(default)
        {
            config.insert(name.to_owned(), json);
        }
    }
}

/// Resolves `{config.<key>}` placeholders in the manifest's permission templates.
fn resolve_permissions(
    templates: &Permissions,
    config: &serde_json::Map<String, serde_json::Value>,
) -> Result<Permissions, String> {
    let fill = |template: &String| -> Result<String, String> {
        let mut out = String::new();
        let mut rest = template.as_str();
        while let Some(start) = rest.find("{config.") {
            out.push_str(&rest[..start]);
            let after = &rest[start + "{config.".len()..];
            let end = after
                .find('}')
                .ok_or_else(|| format!("unterminated placeholder in {template:?}"))?;
            let key = &after[..end];
            match config.get(key) {
                Some(serde_json::Value::String(s)) => out.push_str(s),
                Some(v @ (serde_json::Value::Number(_) | serde_json::Value::Bool(_))) => {
                    out.push_str(&v.to_string())
                }
                _ => {
                    return Err(format!(
                        "permission template {template:?} needs config.{key}"
                    ));
                }
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    };
    Ok(Permissions {
        net: templates
            .net
            .as_ref()
            .map(|net| net.iter().map(fill).collect())
            .transpose()?,
        ..templates.clone()
    })
}

/// An identifier that isn't a reserved root and that expressions can read:
/// not a JavaScript keyword or a name they already have (flow spec §8.7).
fn is_valid_alias(alias: &str) -> bool {
    let mut chars = alias.chars();
    matches!(chars.next(), Some(c) if c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
        && !RESERVED_ROOTS.contains(&alias)
        && !expr::is_taken_name(alias)
}

/// A binding's helper cells (surfaces §4.3): its component-scoped helpers under
/// the component, and its surface-scoped ones on each surface that has shown the
/// component. `renamed` stands in for its stored entity.
fn helper_cells(
    b: &ControlBinding,
    component_slug: &str,
    shown_on: &BTreeMap<ComponentId, BTreeSet<SurfaceId>>,
    surfaces: &BTreeMap<SurfaceId, Surface>,
    renamed: Option<&Surface>,
) -> Vec<covalence_core::dataflow::CellDef> {
    let mut cells = b.helper_cells(component_slug);
    if b.has_surface_helpers() {
        for id in shown_on.get(&b.component).into_iter().flatten() {
            let surface = renamed.filter(|s| &s.id == id).or_else(|| surfaces.get(id));
            if let Some(s) = surface {
                cells.extend(b.surface_helper_cells(&s.id, &s.slug));
            }
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn parses_plugin_specs() {
        let spec: PluginSpec = "io.x.y@1.2.3=plugins/y/mod.ts".parse().unwrap();
        assert_eq!(
            (spec.id.as_str(), spec.version.as_str()),
            ("io.x.y", "1.2.3")
        );
        assert_eq!(spec.bundle, PathBuf::from("plugins/y/mod.ts"));
        for bad in [
            "io.x.y=mod.ts",
            "io.x.y@1",
            "@1=a",
            "io.x.y@=a",
            "io.x.y@1=",
        ] {
            assert!(bad.parse::<PluginSpec>().is_err(), "{bad}");
        }
    }

    #[test]
    fn fills_defaults_and_resolves_permissions() {
        let schema: Object = json_object_to_value(&object(json!({
            "type": "object",
            "properties": { "host": { "type": "string" }, "port": { "type": "integer", "default": 9990 } }
        })));
        let mut config = object(json!({ "host": "10.0.0.12" }));
        apply_defaults(&schema, &mut config);
        assert_eq!(config["port"], json!(9990));

        let templates = Permissions {
            net: Some(vec!["{config.host}:{config.port}".into()]),
            ..Permissions::default()
        };
        let resolved = resolve_permissions(&templates, &config).unwrap();
        assert_eq!(resolved.net, Some(vec!["10.0.0.12:9990".into()]));

        config.remove("host");
        assert!(resolve_permissions(&templates, &config).is_err());
    }

    #[test]
    fn validates_aliases() {
        for ok in ["vh", "_x", "pp2"] {
            assert!(is_valid_alias(ok), "{ok}");
        }
        for bad in [
            "", "2vh", "v h", "v.h", "vars", "sys", "var", "if", "Math", "steps",
        ] {
            assert!(!is_valid_alias(bad), "{bad}");
        }
    }
}
