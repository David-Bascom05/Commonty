//! The folded cells, and how one write merges into them.
use crate::batch::{Extra, Kind, Op, OpRef, Stamp};
use crate::rules;
use crate::checkpoint::Base;
use crate::RecordId;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The field that marks a record deleted: `[1]` deleted, anything else not
pub const DELETED: &str = "deleted";

/// A cell. A kind is part of its name, so versions of an app that merge one
/// field differently never fold into each other in an order-dependent way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub table: Arc<str>,
    pub record: RecordId,
    pub field: Arc<str>,
    pub member: Vec<u8>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub num: u64,
    pub at: OpRef,
    pub time: u64,
    pub bytes: Vec<u8>,
    pub extra: Option<Box<Extra>>,
}

fn stamp(s: Stamp) -> rules::Stamp {
    // so read, two logs stand in the order of their bytes
    rules::Stamp { num: s.num, log: u128::from_be_bytes(s.at.log), n: s.at.n, index: s.at.index }
}

impl Value {
    fn ranked(&self) -> rules::Ranked {
        let own = Stamp { num: self.num, at: self.at };
        let first = self.extra.as_ref().and_then(|e| e.first);
        rules::Ranked { own: stamp(own), repeats: first.is_some(), first: stamp(first.unwrap_or(own)) }
    }

    /// Git's order, the number and then a fixed tie-break; a write that repeats
    /// one stands right after that one
    pub fn order(&self, other: &Value) -> Ordering {
        match (rules::gives_way(self.ranked(), other.ranked()), rules::gives_way(other.ranked(), self.ranked())) {
            (true, _) => Ordering::Less,
            (_, true) => Ordering::Greater,
            _ => Ordering::Equal,
        }
    }

    /// The write this is, or the one it repeats
    pub fn first(&self) -> Stamp {
        let own = Stamp { num: self.num, at: self.at };
        self.extra.as_ref().and_then(|e| e.first).filter(|f| f.num < self.num).unwrap_or(own)
    }
}

/// Every cell's values, in stamp order. A cell with none is not kept. The cells
/// of a checkpoint stay in its pages and are read as they are asked for; only
/// the changes to them are held here.
#[derive(Clone, Default)]
pub struct Cells {
    /// what differs from `base`; no values: a cell of the base that is gone
    changed: BTreeMap<Key, Vec<Value>>,
    base: Option<Arc<Base>>,
    names: BTreeSet<Arc<str>>,
}

impl PartialEq for Cells {
    fn eq(&self, other: &Cells) -> bool {
        let all = |c: &Cells| {
            let mut out = Vec::new();
            c.each(|k, v| out.push((k.clone(), v.to_vec())));
            out
        };
        all(self) == all(other)
    }
}
impl Eq for Cells {}

/// Records with all their cells
pub type Marked = BTreeMap<(Arc<str>, RecordId), Vec<(Key, Vec<Value>)>>;

impl std::fmt::Debug for Cells {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut map = f.debug_map();
        self.each(|k, v| {
            map.entry(k, &v);
        });
        map.finish()
    }
}

/// The value a cell of this kind shows: the newest by time for `Newest`, else
/// the greatest stamp
pub fn shown(kind: Kind, values: &[Value]) -> Option<&Value> {
    match kind {
        Kind::Newest => values.iter().max_by(|a, b| a.time.cmp(&b.time).then_with(|| a.order(b))),
        _ => values.last(),
    }
}

/// Whether these cells of one record mark it deleted
pub fn marks_deleted<'a>(cells: impl IntoIterator<Item = (&'a Key, &'a [Value])>) -> bool {
    cells.into_iter().any(|(k, v)| &*k.field == DELETED && k.kind == Kind::Latest && v.last().is_some_and(|v| v.bytes == [1]))
}

impl Cells {
    /// The cells of a checkpoint, none changed yet
    pub(crate) fn of_base(base: Arc<Base>) -> Cells {
        Cells { base: Some(base), ..Cells::default() }
    }

    pub(crate) fn base(&self) -> Option<&Base> {
        self.base.as_deref()
    }

    /// The root of the base's list
    pub(crate) fn root(&self) -> Option<Vec<u8>> {
        self.base.as_ref().map(|b| b.root())
    }

    /// What differs from the base; no values: gone
    pub(crate) fn changed(&self) -> &BTreeMap<Key, Vec<Value>> {
        &self.changed
    }

    pub fn name(&mut self, name: &str) -> Arc<str> {
        if let Some(n) = self.names.get(name) {
            return n.clone();
        }
        let n: Arc<str> = name.into();
        self.names.insert(n.clone());
        n
    }

    pub fn key(&mut self, op: &Op) -> Key {
        Key { table: self.name(&op.table), record: op.record, field: self.name(&op.field), member: op.member.clone(), kind: op.kind }
    }

    /// The values of one cell
    pub fn get(&self, key: &Key) -> Option<Cow<'_, [Value]>> {
        match self.changed.get(key) {
            Some(v) => (!v.is_empty()).then_some(Cow::Borrowed(v.as_slice())),
            None => self.base.as_ref()?.get(key).map(Cow::Owned),
        }
    }

    /// Merges write `at`, numbered `num`. Writes of one set, in any order in
    /// which each comes after those it replaces, leave the same cells.
    pub fn apply(&mut self, op: &Op, num: u64, at: OpRef) {
        let key = self.key(op);
        let value = |bytes: &[u8]| Value { num, at, time: op.time, bytes: bytes.to_vec(), extra: op.extra.clone() };
        let base = self.base.as_ref();
        let in_base = || base.and_then(|b| b.get(&key));
        let values = self.changed.entry(key.clone()).or_insert_with(|| in_base().unwrap_or_default());
        if !op.kind.replaces() {
            let new = value(op.value.as_deref().unwrap_or_default());
            if values.first().is_none_or(|old| old.order(&new).is_lt()) {
                *values = vec![new];
            }
            return;
        }
        values.retain(|v| !op.replaces.contains(&v.at));
        if let Some(bytes) = &op.value {
            let new = value(bytes);
            let i = values.partition_point(|v| v.order(&new).is_lt());
            // nearly every cell has one value, and a Vec's first push makes
            // room for four
            values.reserve_exact(1);
            values.insert(i, new);
        }
        if values.is_empty() && in_base().is_none() {
            self.changed.remove(&key);
        }
    }

    pub fn is_deleted(&self, table: &str, record: &RecordId) -> bool {
        marks_deleted(self.record(table, record).iter().map(|(k, v)| (k, &**v)))
    }

    /// The cells of one record, in order
    pub fn record(&self, table: &str, record: &RecordId) -> Vec<(Key, Cow<'_, [Value]>)> {
        let from = Key { table: table.into(), record: *record, field: "".into(), member: Vec::new(), kind: Kind::Latest };
        let of_it = |k: &Key| *k.table == *table && k.record == *record;
        let mut out = Vec::new();
        let mut changed = self.changed.range(&from..).take_while(|(k, _)| of_it(k)).peekable();
        if let Some(base) = &self.base {
            base.scan(Some((table, record)), &mut |key, values| {
                if !of_it(&key) {
                    return false;
                }
                let mut replaced = false;
                while let Some((k, v)) = changed.next_if(|(k, _)| **k <= key) {
                    replaced |= *k == key;
                    if !v.is_empty() {
                        out.push((k.clone(), Cow::Borrowed(v.as_slice())));
                    }
                }
                if !replaced {
                    out.push((key, Cow::Owned(values)));
                }
                true
            });
        }
        out.extend(changed.filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), Cow::Borrowed(v.as_slice()))));
        out
    }

    /// Every cell, in order
    pub fn each(&self, mut f: impl FnMut(&Key, &[Value])) {
        let mut changed = self.changed.iter().peekable();
        if let Some(base) = &self.base {
            base.scan(None, &mut |key, values| {
                let mut replaced = false;
                while let Some((k, v)) = changed.next_if(|(k, _)| **k <= key) {
                    replaced |= *k == key;
                    if !v.is_empty() {
                        f(k, v);
                    }
                }
                if !replaced {
                    f(&key, &values);
                }
                true
            });
        }
        for (k, v) in changed.filter(|(_, v)| !v.is_empty()) {
            f(k, v);
        }
    }

    /// Every record that was deleted once, brought back or not, as it is now
    pub fn marked(&self) -> Marked {
        let mut ids = BTreeSet::new();
        self.each(|k, _| {
            if &*k.field == DELETED && k.kind == Kind::Latest {
                ids.insert((k.table.clone(), k.record));
            }
        });
        ids.into_iter().map(|(table, id)| {
            let cells = self.record(&table, &id).into_iter().map(|(k, v)| (k, v.into_owned())).collect();
            ((table, id), cells)
        }).collect()
    }

    /// The records deleted by a write that is `under`
    pub fn deleted_under(&self, under: impl Fn(&OpRef) -> bool) -> BTreeSet<(Arc<str>, RecordId)> {
        let mut out = BTreeSet::new();
        self.each(|k, v| {
            if &*k.field == DELETED && k.kind == Kind::Latest && v.last().is_some_and(|v| v.bytes == [1] && under(&v.at)) {
                out.insert((k.table.clone(), k.record));
            }
        });
        out
    }

    /// Forgets those
    pub fn forget(&mut self, under: impl Fn(&OpRef) -> bool) -> bool {
        let gone = self.deleted_under(under);
        for (table, record) in &gone {
            let keys: Vec<Key> = self.record(table, record).into_iter().map(|x| x.0).collect();
            for key in keys {
                if self.base.as_ref().and_then(|b| b.get(&key)).is_some() {
                    self.changed.insert(key, Vec::new());
                } else {
                    self.changed.remove(&key);
                }
            }
        }
        !gone.is_empty()
    }
}
