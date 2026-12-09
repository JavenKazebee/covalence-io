//! Children with `forEach` follow their lists (composition spec §8.2).
//!
//! A shown component's lists are evaluated whenever what they read
//! changes: their items, their keys and the scroll offset. When a list's
//! items or offset change, the component is filled again with them and
//! applied, so each item has its params, helpers and owned flows, and the
//! items from the offset on have `over`'s controls. An added item is
//! journaled `instance.added` and a removed one `instance.removed`; its
//! owned flows' runs are cancelled with `removed` as it goes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use covalence_core::component::{List, ListItems};
use covalence_core::compose;
use covalence_core::custom_connection::CustomConnection;
use covalence_core::expr::Scope;
use covalence_core::journal::{
    InstanceRecord, JournalOp, NewEntry, Origin, Record, Seq, StatePatchRecord,
};
use covalence_core::state::{Dirty, Meta, Quality, Source, StatePath};
use covalence_core::{clock, expr};
use covalence_protocol::Value;
use tokio::sync::broadcast;

use crate::{App, SaveError, read};

impl App {
    /// Lists the items of every shown component's `forEach` children again:
    /// those whose reads `dirty` touched, or with `None`, all of them. The
    /// caller holds the saving lock.
    pub(crate) fn sync_lists(&self, dirty: Option<&Dirty>) -> Result<(), SaveError> {
        let components = read(&self.components).clone();
        let shown = components
            .values()
            .filter(|c| c.show.is_some() && !c.is_abstract() && !c.lists.is_empty());
        let mut changed = Vec::new();
        for c in shown {
            let mut items = c.items.clone();
            let mut journal = Vec::new();
            for list in &c.lists {
                let due = match dirty {
                    None => true,
                    Some(d) => read(&self.list_reads).get(&list.id).is_none_or(|reads| {
                        d.iter()
                            .any(|p| reads.iter().any(|r| p.is_within(r) || r.is_within(p)))
                    }),
                };
                if !due {
                    continue;
                }
                let Some((now, reads)) = self.list_now(list) else {
                    continue;
                };
                let before = items.get(&list.id).cloned().unwrap_or_default();
                if before != now {
                    let keys = |l: &ListItems| -> BTreeSet<_> {
                        l.items.iter().map(|i| i.key.clone()).collect()
                    };
                    let (was, is) = (keys(&before), keys(&now));
                    let cause = self.latest_seq(&reads);
                    for key in was.difference(&is) {
                        journal.push((
                            Record::InstanceRemoved(InstanceRecord {
                                instance: list.item_chain(key),
                            }),
                            cause,
                        ));
                    }
                    for key in is.difference(&was) {
                        journal.push((
                            Record::InstanceAdded(InstanceRecord {
                                instance: list.item_chain(key),
                            }),
                            cause,
                        ));
                    }
                    items.insert(list.id.clone(), now);
                }
                crate::write(&self.list_reads).insert(list.id.clone(), reads);
            }
            // Lists that are gone, and their items, are forgotten.
            items.retain(|id, _| c.lists.iter().any(|l| &l.id == id));
            if items != c.items {
                let mut next = c.clone();
                next.items = items;
                changed.push((next.filled(&components), journal));
            }
        }
        self.sync_custom_connection_lists(dirty);
        for (c, journal) in changed {
            self.apply_component(&c)?;
            crate::write(&self.components).insert(c.id.clone(), c);
            for (record, cause) in journal {
                let chain = match &record {
                    Record::InstanceAdded(r) | Record::InstanceRemoved(r) => r.instance.clone(),
                    _ => continue,
                };
                let entry = NewEntry::new(Origin::system(), record)
                    .cause(cause)
                    .instance(Some(chain));
                if let Err(e) = self.core.shared().journal.append(entry) {
                    tracing::error!("cannot journal a list's item: {e}");
                }
            }
        }
        Ok(())
    }

    /// Lists the items of custom connections with `forEach` again, and of
    /// their parts with `forEach`, at any depth (composition spec §6.4,
    /// §6.8): each item is a connection, with its cells, its entry in
    /// `sys.connections` and its runs of the template's owned flows. An
    /// added item is journaled `instance.added`, and a removed one
    /// `instance.removed`, its owned flows' runs cancelled with `removed`.
    /// An item's parts are listed in the next pass, up to
    /// [`compose::MAX_DEPTH`] of them.
    fn sync_custom_connection_lists(&self, dirty: Option<&Dirty>) {
        let mut changed = false;
        let mut dirty = dirty;
        for _ in 0..compose::MAX_DEPTH {
            if !self.sync_custom_connection_lists_once(dirty) {
                break;
            }
            changed = true;
            dirty = None;
        }
        if changed {
            self.sync_aliases();
            let owners: Vec<String> = read(&self.custom_connections).keys().cloned().collect();
            self.place_custom_connection_flows(&owners.iter().map(String::as_str).collect());
        }
    }

    /// One pass of [`Self::sync_custom_connection_lists`]: whether any list changed.
    fn sync_custom_connection_lists_once(&self, dirty: Option<&Dirty>) -> bool {
        let custom_connections = read(&self.custom_connections).clone();
        let lists: Vec<CustomConnection> = custom_connections
            .values()
            .flat_map(|c| c.nodes(&custom_connections))
            .filter(CustomConnection::is_list)
            .collect();
        let mut roots: BTreeMap<String, CustomConnection> = BTreeMap::new();
        let mut journal = Vec::new();
        for c in &lists {
            let Some(for_each) = &c.for_each else {
                continue;
            };
            let due = match dirty {
                None => true,
                Some(d) => read(&self.list_reads).get(&c.id).is_none_or(|reads| {
                    d.iter()
                        .any(|p| reads.iter().any(|r| p.is_within(r) || r.is_within(p)))
                }),
            };
            if !due {
                continue;
            }
            let shared = self.core.shared();
            let aliases = self.aliases();
            // A part's list reads its container's scope (composition spec §6.8).
            let named = c.part.as_ref().map(|p| p.outer.clone()).unwrap_or_default();
            let scope = Scope {
                named: &named,
                ..Scope::new(&shared.state, &aliases)
            };
            // Never instances of its own template, which would grow an item
            // each time it listed one (composition spec §6.4).
            let targets: Vec<_> = self
                .target_views()
                .into_iter()
                .filter(|t| t.kind == covalence_core::select::TargetKind::Connection)
                .filter(|t| t.template.is_none() || t.template != c.template)
                .collect();
            let mut found = match compose::expand(
                for_each,
                &scope,
                self.evaluator.as_ref(),
                &targets,
            ) {
                Ok(found) => found,
                Err(e) => {
                    tracing::warn!(custom_connection = %c.alias, "forEach failed; its items stay as they were: {e}");
                    continue;
                }
            };
            follow_targets(for_each, &mut found.reads);
            crate::write(&self.list_reads).insert(c.id.clone(), found.reads.clone());
            if found.items == c.items {
                continue;
            }
            let keys = |items: &[compose::Item]| -> BTreeSet<_> {
                items.iter().map(|i| i.key.clone()).collect()
            };
            let (was, is) = (keys(&c.items), keys(&found.items));
            let cause = self.latest_seq(&found.reads);
            let outer = c
                .part
                .as_ref()
                .map(|p| p.outer_chain.clone())
                .unwrap_or_default();
            let chain = |key: &covalence_protocol::state::PathSegment| {
                let mut chain = outer.clone();
                chain.push(compose::Link {
                    template: c.template.clone().unwrap_or_default(),
                    instance: c.id.clone(),
                    key: Some(key.clone()),
                });
                chain
            };
            journal.extend(
                was.difference(&is)
                    .map(|k| {
                        (
                            Record::InstanceRemoved(InstanceRecord { instance: chain(k) }),
                            cause,
                        )
                    })
                    .chain(is.difference(&was).map(|k| {
                        (
                            Record::InstanceAdded(InstanceRecord { instance: chain(k) }),
                            cause,
                        )
                    })),
            );
            let root = roots
                .entry(c.root().to_owned())
                .or_insert_with(|| custom_connections[c.root()].clone());
            if c.part.is_some() {
                root.part_items.insert(c.id.clone(), found.items);
            } else {
                root.items = found.items;
            }
        }
        if roots.is_empty() {
            return false;
        }
        for root in roots.into_values() {
            crate::write(&self.custom_connections).insert(root.id.clone(), root.clone());
            self.run_custom_connection(&root);
        }
        let shared = self.core.shared();
        for (record, cause) in journal {
            let instance = match &record {
                Record::InstanceAdded(r) | Record::InstanceRemoved(r) => r.instance.clone(),
                _ => continue,
            };
            let entry = NewEntry::new(Origin::system(), record)
                .cause(cause)
                .instance(Some(instance));
            if let Err(e) = shared.journal.append(entry) {
                tracing::error!("cannot journal a custom connection's item: {e}");
            }
        }
        true
    }

    /// A list's items and offset now, and what they read. `None` when its
    /// list can't be evaluated: its items stay as they were.
    fn list_now(&self, list: &List) -> Option<(ListItems, BTreeSet<StatePath>)> {
        let shared = self.core.shared();
        let aliases = self.aliases();
        let named: Vec<(String, StatePath)> = list
            .outer
            .iter()
            .map(|p| ("params".to_owned(), p.clone()))
            .collect();
        let scope = Scope {
            named: &named,
            ..Scope::new(&shared.state, &aliases)
        };
        let targets = self.target_views();
        let found = match compose::expand(&list.for_each, &scope, self.evaluator.as_ref(), &targets)
        {
            Ok(found) => found,
            Err(e) => {
                tracing::warn!(list = %list.id, "forEach failed; its items stay as they were: {e}");
                return None;
            }
        };
        self.set_too_many(list, found.dropped);
        let offset_at = list.offset_at();
        let offset = shared
            .state
            .value(&offset_at)
            .map(|v| expr::to_json(&v))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let mut reads = found.reads;
        reads.insert(offset_at);
        follow_targets(&list.for_each, &mut reads);
        let offset = offset.min(list.max_offset(found.items.len()));
        Some((
            ListItems {
                items: found.items,
                offset,
            },
            reads,
        ))
    }

    /// `<home>.tooMany`: how many items are past the limit, while there are
    /// any (composition spec §4).
    fn set_too_many(&self, list: &List, dropped: usize) {
        let state = &self.core.shared().state;
        let at = list.home.key("tooMany");
        let now = (dropped > 0).then(|| Value::from(dropped as u64));
        if state.value(&at) == now {
            return;
        }
        if dropped > 0 {
            tracing::warn!(
                list = %list.id,
                "forEach has {dropped} items past the limit of {}; they aren't instanced",
                compose::MAX_ITEMS
            );
        }
        let meta = Meta {
            ts: clock::epoch_ms(),
            seq: self.core.shared().journal.last_seq().unwrap_or(0),
            quality: Quality::Good,
            source: Source::Core,
        };
        state.mutate(|tree| match &now {
            Some(v) => ((), tree.set(&at, v, &meta)),
            None => ((), tree.delete(&at)),
        });
    }

    /// The newest entry among the leaves at or below `reads`.
    fn latest_seq(&self, reads: &BTreeSet<StatePath>) -> Option<Seq> {
        self.core.shared().state.read(|tree| {
            reads
                .iter()
                .flat_map(|r| tree.leaves_under(r).map(|(_, leaf)| leaf.meta.seq))
                .filter(|s| *s > 0)
                .max()
        })
    }

    /// Scrolls a `forEach` child with `overflow: "scroll"` (core actions
    /// spec §3.1): its offset, by `by` from where it is or to `to`, kept
    /// within its items. Journaled as a core patch, caused by `cause`.
    pub(crate) fn scroll(
        &self,
        component: &str,
        child: &str,
        to: Option<i64>,
        by: Option<i64>,
        origin: Origin,
        cause: Option<Seq>,
    ) -> Result<u64, ScrollError> {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let (list, items) = {
            let components = read(&self.components);
            let c = components
                .get(component)
                .filter(|c| c.show.is_some())
                .ok_or_else(|| ScrollError::UnknownComponent(component.to_owned()))?;
            let id = format!("{}/{child}", c.id);
            let list = c
                .lists
                .iter()
                .find(|l| l.id == id)
                .cloned()
                .ok_or_else(|| ScrollError::UnknownChild(child.to_owned()))?;
            let items = c.items.get(&id).cloned().unwrap_or_default();
            (list, items)
        };
        let max = list.max_offset(items.items.len()) as i64;
        let offset = (to.unwrap_or(items.offset as i64) + by.unwrap_or(0)).clamp(0, max) as u64;
        let at = list.offset_at();
        let value = Value::from(offset);
        let entry = NewEntry::new(
            origin,
            Record::StatePatch(StatePatchRecord {
                ops: vec![JournalOp::Set {
                    path: at.clone(),
                    value: value.clone(),
                    reducer: None,
                }],
                replaces: None,
                device_ts: None,
            }),
        )
        .cause(cause);
        let shared = self.core.shared();
        shared.state.mutate(|tree| {
            let seq = match shared.journal.append(entry) {
                Ok(e) => e.seq,
                Err(e) => {
                    tracing::error!(list = %list.id, "cannot journal a scroll: {e}");
                    return ((), Dirty::new());
                }
            };
            let meta = Meta {
                ts: clock::epoch_ms(),
                seq,
                quality: Quality::Good,
                source: Source::Core,
            };
            ((), tree.set(&at, &value, &meta))
        });
        // Drawn before the action answers.
        let dirty = Dirty::from([at]);
        self.sync_lists(Some(&dirty))
            .map_err(|e| ScrollError::Internal(e.to_string()))?;
        Ok(offset)
    }
}

/// Why a scroll failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScrollError {
    #[error("no shown component {0}")]
    UnknownComponent(String),
    #[error("no child with forEach at {0}")]
    UnknownChild(String),
    #[error("{0}")]
    Internal(String),
}

/// A list over targets is listed again when connections come and go:
/// `sys.connections` changes with them (plugin protocol spec §13.9).
fn follow_targets(for_each: &compose::ForEach, reads: &mut BTreeSet<StatePath>) {
    if matches!(for_each.from, compose::ItemsFrom::Targets(_)) {
        reads.insert(StatePath::new(
            "sys",
            vec![covalence_protocol::state::PathSegment::Key(
                "connections".into(),
            )],
        ));
    }
}

/// Keeps every shown component's lists in step with what they read.
pub(crate) fn spawn(app: &Arc<App>) {
    let weak = Arc::downgrade(app);
    let mut feed = app.core.shared().state.subscribe();
    tokio::spawn(async move {
        loop {
            let mut dirty = match feed.recv().await {
                Ok(dirty) => Some((*dirty).clone()),
                Err(broadcast::error::RecvError::Lagged(_)) => None,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            loop {
                match feed.try_recv() {
                    Ok(more) => {
                        if let Some(d) = &mut dirty {
                            d.extend(more.iter().cloned());
                        }
                    }
                    Err(broadcast::error::TryRecvError::Lagged(_)) => dirty = None,
                    Err(_) => break,
                }
            }
            let Some(app) = weak.upgrade() else {
                return;
            };
            let _saving = app.saving.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = app.sync_lists(dirty.as_ref()) {
                tracing::error!("cannot apply a list's items: {e}");
            }
        }
    });
}
