//! What expressions know of each connection: `sys.connections.<id>`, with
//! its `alias`, `name`, `plugin`, `actions` and whether it's `connected`,
//! which `target(t)` reads (plugin protocol spec §13.9). The core writes it
//! when connections and manifests change, and when a connection reports its
//! status.

use std::collections::BTreeMap;
use std::sync::Arc;

use covalence_core::core_conn;
use covalence_core::journal::Record;
use covalence_core::state::{Meta, Quality, Source, StatePath};
use covalence_core::{clock, compose};
use covalence_protocol::Value;
use covalence_protocol::connection::ConnStatusKind;
use covalence_protocol::plugin::Manifest;
use covalence_protocol::state::PathSegment;
use tokio::sync::broadcast;

use crate::{App, read};

/// `sys.connections.<id>`.
fn conn_path(id: &str) -> StatePath {
    StatePath::new(
        "sys",
        vec![
            PathSegment::Key("connections".into()),
            PathSegment::Key(id.to_owned()),
        ],
    )
}

fn actions_of(manifest: &Manifest) -> Value {
    Value::Array(
        manifest
            .actions
            .iter()
            .map(|a| Value::from(a.id.as_str()))
            .collect(),
    )
}

impl App {
    /// Writes values under connections' `sys.connections.<id>`.
    fn set_conn_state(&self, values: Vec<(StatePath, Value)>) {
        let shared = self.core.shared();
        let meta = Meta {
            ts: clock::epoch_ms(),
            seq: shared.journal.last_seq().unwrap_or(0),
            quality: Quality::Good,
            source: Source::Core,
        };
        shared.state.mutate(|tree| {
            let mut dirty = covalence_core::state::Dirty::new();
            for (path, value) in &values {
                if tree.value(path).as_ref() != Some(value) {
                    dirty.extend(tree.set(path, value, &meta));
                }
            }
            ((), dirty)
        });
    }

    /// Every connection's alias, name and plugin, and the core's, with its
    /// actions; the core is always connected.
    pub(crate) fn publish_conns(&self) {
        let mut values = Vec::new();
        for c in self.conns().values() {
            let at = conn_path(&c.id);
            values.push((at.key("alias"), Value::from(c.alias.as_str())));
            values.push((at.key("name"), Value::from(c.alias.as_str())));
            values.push((at.key("plugin"), Value::from(c.plugin.as_str())));
        }
        // Custom connections; their `connected` is a cell (composition spec §6.1).
        let instances = self.entities::<covalence_core::custom_connection::CustomConnection>();
        let all = read(&self.custom_connections).clone();
        let nodes: Vec<_> = all.values().flat_map(|c| c.nodes(&all)).collect();
        // Each container's `parts`: a part's target, or with `forEach` a
        // list of its items' (composition spec §6.8).
        let mut parts: BTreeMap<String, Vec<(Value, Value)>> = BTreeMap::new();
        for n in &nodes {
            let Some(p) = n.part.as_ref().filter(|_| n.item.is_none()) else {
                continue;
            };
            let target = |id: &str| Value::Map(vec![("conn".into(), Value::from(id))]);
            let value = if n.is_list() {
                Value::Array(
                    n.items
                        .iter()
                        .map(|i| target(&format!("{}[{}]", n.id, compose::key_text(&i.key))))
                        .collect(),
                )
            } else {
                target(&n.id)
            };
            parts
                .entry(p.container.clone())
                .or_default()
                .push((Value::from(p.slug.as_str()), value));
        }
        for c in nodes.iter().filter(|n| !n.is_list()) {
            let at = conn_path(&c.id);
            // An item's or a part's state is under the custom connection it's
            // in (composition spec §6.4, §6.8).
            if c.item.is_some() || c.part.is_some() {
                let (conn, path) = c.at();
                let path: Vec<Value> = path
                    .into_iter()
                    .map(|s| match s {
                        PathSegment::Key(k) => Value::from(k),
                        PathSegment::Index(i) => Value::from(i),
                    })
                    .collect();
                let alias = instances
                    .get(c.root())
                    .map_or(conn.clone(), |i| i.alias.clone());
                values.push((
                    at.key("at"),
                    Value::Map(vec![
                        ("conn".into(), Value::from(conn)),
                        ("alias".into(), Value::from(alias)),
                        ("path".into(), Value::Array(path)),
                    ]),
                ));
            }
            if !c.parts.is_empty() {
                values.push((
                    at.key("parts"),
                    Value::Map(parts.remove(&c.id).unwrap_or_default()),
                ));
            }
            values.push((at.key("alias"), Value::from(c.alias.as_str())));
            values.push((at.key("name"), Value::from(c.name.as_str())));
            values.push((
                at.key("plugin"),
                Value::from(covalence_core::custom_connection::PLUGIN),
            ));
            values.push((at.key("actions"), actions_of(&c.manifest())));
            if let Some(t) = &c.template {
                values.push((at.key("template"), Value::from(t.as_str())));
            }
        }
        let core = conn_path(core_conn::CORE);
        values.push((core.key("alias"), Value::from(core_conn::CORE)));
        values.push((core.key("name"), Value::from("Covalence")));
        values.push((core.key("plugin"), Value::from(core_conn::CORE)));
        values.push((core.key("connected"), Value::from(true)));
        values.push((core.key("actions"), actions_of(core_conn::manifest())));
        self.set_conn_state(values);
    }

    /// Forgets what `sys.connections` says of a connection that's gone.
    pub(crate) fn forget_conn_state(&self, id: &str) {
        let at = conn_path(id);
        self.core
            .shared()
            .state
            .mutate(|tree| ((), tree.delete(&at)));
    }

    /// A connection's actions, from its plugin's manifest.
    pub(crate) fn publish_actions(&self, conn: &str, manifest: &Manifest) {
        self.set_conn_state(vec![(conn_path(conn).key("actions"), actions_of(manifest))]);
    }
}

/// Keeps `connected` in step with each connection's reported status.
pub(crate) fn spawn(app: &Arc<App>) {
    let weak = Arc::downgrade(app);
    let mut feed = app.core.shared().journal.subscribe();
    tokio::spawn(async move {
        loop {
            let entry = match feed.recv().await {
                Ok(entry) => entry,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            let Record::ConnStatus(status) = &entry.record else {
                continue;
            };
            let Some(app) = weak.upgrade() else {
                return;
            };
            let connected = matches!(status.status, ConnStatusKind::Ok | ConnStatusKind::Warning);
            app.set_conn_state(vec![(
                conn_path(&status.conn).key("connected"),
                Value::from(connected),
            )]);
        }
    });
}
