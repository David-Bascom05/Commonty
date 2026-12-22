//! The reference: what every device should show, from every batch ever
//! written and the final access list. Written the obvious way, sharing no
//! folding with the core.
use commonty_records::{Access, Batch, Kind, OpRef};
use std::collections::{BTreeMap, BTreeSet};

/// table, record, field, member, kind
pub type CellName = (String, [u8; 16], String, Vec<u8>, Kind);
/// each cell's values as (stamp, bytes)
pub type View = BTreeMap<CellName, Vec<(OpRef, Vec<u8>)>>;

pub fn expected(written: &[Batch], access: &Access) -> View {
    let counted: Vec<&Batch> = written.iter().filter(|b| b.n < access.upto(&b.log)).collect();
    let mut replaced = BTreeSet::new();
    for b in &counted {
        for op in b.ops.iter().filter(|o| o.kind.replaces()) {
            for r in &op.replaces {
                replaced.insert(((op.table.clone(), op.record, op.field.clone(), op.member.clone(), op.kind), *r));
            }
        }
    }
    let mut cells: BTreeMap<CellName, Vec<(u64, OpRef, Vec<u8>)>> = BTreeMap::new();
    for b in &counted {
        for (i, op) in b.ops.iter().enumerate() {
            let name = (op.table.clone(), op.record, op.field.clone(), op.member.clone(), op.kind);
            let at = OpRef { log: b.log, n: b.n, index: i as u32 };
            if op.kind.replaces() && (op.value.is_none() || replaced.contains(&(name.clone(), at))) {
                continue;
            }
            cells.entry(name).or_default().push((b.num, at, op.value.clone().unwrap_or_default()));
        }
    }
    let mut out = View::new();
    for (name, mut values) in cells {
        values.sort_by_key(|v| (v.0, v.1.log, v.1.n, v.1.index));
        if !name.4.replaces() {
            values.drain(..values.len() - 1);
        }
        out.insert(name, values.into_iter().map(|v| (v.1, v.2)).collect());
    }
    visible(out)
}

/// Without deleted records, which a clean-up may have forgotten
pub fn visible(mut view: View) -> View {
    let gone: BTreeSet<(String, [u8; 16])> =
        view.iter().filter(|(k, v)| k.2 == "deleted" && v.last().is_some_and(|v| v.1 == [1])).map(|(k, _)| (k.0.clone(), k.1)).collect();
    view.retain(|k, _| !gone.contains(&(k.0.clone(), k.1)));
    view
}

pub fn of(cells: &commonty_records::Cells) -> View {
    visible(
        cells
            .map
            .iter()
            .map(|(k, v)| ((k.table.to_string(), k.record, k.field.to_string(), k.member.clone(), k.kind), v.iter().map(|v| (v.at, v.bytes.clone())).collect()))
            .collect(),
    )
}
