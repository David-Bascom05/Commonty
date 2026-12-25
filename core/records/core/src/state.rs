//! The folded cells, and how one write merges into them.
use crate::batch::{Kind, Op, OpRef};
use crate::{LogId, RecordId};
use std::collections::BTreeMap;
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
}

impl Value {
    /// Git's order: the number, then a fixed tie-break
    pub fn stamp(&self) -> (u64, LogId, u64, u32) {
        (self.num, self.at.log, self.at.n, self.at.index)
    }
}

/// Every cell's values, in stamp order. A cell with none is not kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    pub map: BTreeMap<Key, Vec<Value>>,
    names: std::collections::BTreeSet<Arc<str>>,
}

impl Cells {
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

    /// Merges write `at`, numbered `num`. Writes of one set, in any order in
    /// which each comes after those it replaces, leave the same cells.
    pub fn apply(&mut self, op: &Op, num: u64, at: OpRef) {
        let key = self.key(op);
        let value = |bytes: &[u8]| Value { num, at, time: op.time, bytes: bytes.to_vec() };
        if !op.kind.replaces() {
            let new = value(op.value.as_deref().unwrap_or_default());
            let values = self.map.entry(key).or_default();
            if values.first().is_none_or(|old| old.stamp() < new.stamp()) {
                *values = vec![new];
            }
            return;
        }
        let values = self.map.entry(key.clone()).or_default();
        values.retain(|v| !op.replaces.contains(&v.at));
        if let Some(bytes) = &op.value {
            let new = value(bytes);
            let i = values.partition_point(|v| v.stamp() < new.stamp());
            // nearly every cell has one value, and a Vec's first push makes
            // room for four
            values.reserve_exact(1);
            values.insert(i, new);
        }
        if values.is_empty() {
            self.map.remove(&key);
        }
    }

    pub fn is_deleted(&self, table: &str, record: &RecordId) -> bool {
        self.record(table, record).any(|(k, v)| &*k.field == DELETED && k.kind == Kind::Latest && v.last().is_some_and(|v| v.bytes == [1]))
    }

    /// The cells of one record
    pub fn record<'a>(&'a self, table: &str, record: &RecordId) -> impl Iterator<Item = (&'a Key, &'a Vec<Value>)> + 'a {
        let from = Key { table: table.into(), record: *record, field: "".into(), member: Vec::new(), kind: Kind::Latest };
        let (table, record) = (from.table.clone(), *record);
        self.map.range(from..).take_while(move |(k, _)| k.table == table && k.record == record)
    }

    /// The value a cell shows: the newest by time for `Newest`, else the greatest stamp
    pub fn shown(&self, key: &Key) -> Option<&Value> {
        let values = self.map.get(key)?;
        match key.kind {
            Kind::Newest => values.iter().max_by_key(|v| (v.time, v.stamp())),
            _ => values.last(),
        }
    }

    /// The records deleted by a write that is `under`
    pub fn deleted_under(&self, under: impl Fn(&OpRef) -> bool) -> std::collections::BTreeSet<(Arc<str>, RecordId)> {
        self.map
            .iter()
            .filter(|(k, v)| &*k.field == DELETED && k.kind == Kind::Latest && v.last().is_some_and(|v| v.bytes == [1] && under(&v.at)))
            .map(|(k, _)| (k.table.clone(), k.record))
            .collect()
    }

    /// Forgets those
    pub fn forget(&mut self, under: impl Fn(&OpRef) -> bool) -> bool {
        let gone = self.deleted_under(under);
        if gone.is_empty() {
            return false;
        }
        self.map.retain(|k, _| !gone.contains(&(k.table.clone(), k.record)));
        true
    }
}
