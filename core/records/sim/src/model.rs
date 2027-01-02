//! The reference: what a device should show, from the batches it counts.
//! Written the obvious way, sharing no folding with the core.
use commonty_records::{Access, Batch, Kind, OpRef};
use std::collections::{BTreeMap, BTreeSet};

/// table, record, field, member, kind
pub type CellName = (String, [u8; 16], String, Vec<u8>, Kind);

/// One value of a cell, and whether it is the one an app is shown
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub at: OpRef,
    pub bytes: Vec<u8>,
    pub shown: bool,
}

pub type View = BTreeMap<CellName, Vec<Held>>;

pub fn expected(written: &[Batch], access: &Access) -> View {
    visible(all(written.iter().filter(|b| b.n < access.upto(&b.log))))
}

struct One<'a> {
    num: u64,
    at: OpRef,
    time: u64,
    bytes: &'a [u8],
    /// the write it repeats, if that is older
    first: Option<(u64, OpRef)>,
}

/// Every cell these batches make, those of deleted records too
pub fn all<'a>(counted: impl Iterator<Item = &'a Batch> + Clone) -> View {
    // a count under a name that is not its writer's
    let forged = |b: &Batch, op: &commonty_records::Op| op.kind == Kind::Counter && !op.member.starts_with(&b.log);
    let name = |op: &commonty_records::Op| (op.table.clone(), op.record, op.field.clone(), op.member.clone(), op.kind);
    let mut replaced = BTreeSet::new();
    for b in counted.clone() {
        for op in b.ops.iter().filter(|o| o.kind.replaces()) {
            // nobody replaces what they had not seen
            replaced.extend(op.replaces.iter().filter(|r| r.log == b.log || r.n < b.saw(&r.log)).map(|r| (name(op), *r)));
        }
    }
    let mut cells: BTreeMap<CellName, Vec<One>> = BTreeMap::new();
    for b in counted {
        for (i, op) in b.ops.iter().enumerate() {
            let at = OpRef { log: b.log, n: b.n, index: i as u32 };
            if forged(b, op) || op.kind.replaces() && (op.value.is_none() || replaced.contains(&(name(op), at))) {
                continue;
            }
            cells.entry(name(op)).or_default().push(One { num: b.num, at, time: op.time, bytes: op.value.as_deref().unwrap_or_default(), first: op.first().map(|f| (f.num, f.at)).filter(|f| f.0 < b.num) });
        }
    }
    let mut out = View::new();
    for (name, mut values) in cells {
        let stamp = |v: &One| { let own = (v.num, v.at); (v.first.unwrap_or(own), own) };
        values.sort_by_key(stamp);
        if !name.4.replaces() {
            values.drain(..values.len() - 1);
        }
        let shown = match name.4 {
            // by the writers' clocks, and between two at once the later stamp
            Kind::Newest => values.iter().enumerate().max_by_key(|(_, v)| (v.time, stamp(v))).map(|x| x.0),
            _ => values.len().checked_sub(1),
        };
        out.insert(name, values.into_iter().enumerate().map(|(i, v)| Held { at: v.at, bytes: v.bytes.to_vec(), shown: Some(i) == shown }).collect());
    }
    out
}

/// Whether the record is marked deleted in this view
pub fn deleted(view: &View, table: &str, record: &[u8; 16]) -> bool {
    view.iter().any(|(k, v)| k.0 == table && k.1 == *record && k.2 == "deleted" && v.last().is_some_and(|v| v.bytes == [1]))
}

/// Without deleted records, which a clean-up may have forgotten
pub fn visible(mut view: View) -> View {
    let gone: BTreeSet<(String, [u8; 16])> =
        view.iter().filter(|(k, v)| k.2 == "deleted" && v.last().is_some_and(|v| v.bytes == [1])).map(|(k, _)| (k.0.clone(), k.1)).collect();
    view.retain(|k, _| !gone.contains(&(k.0.clone(), k.1)));
    view
}

pub fn of(cells: &commonty_records::Cells) -> View {
    let mut all = View::new();
    cells.each(|k, v| {
        let shown = commonty_records::state::shown(k.kind, v).map(|s| s.at);
        let held = v.iter().map(|v| Held { at: v.at, bytes: v.bytes.clone(), shown: Some(v.at) == shown }).collect();
        all.insert((k.table.to_string(), k.record, k.field.to_string(), k.member.clone(), k.kind), held);
    });
    visible(all)
}
