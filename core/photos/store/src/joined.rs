//! A pack of grid pictures as two devices left it, joined. Everything else two
//! devices change of a photo or an album is in the records (facts.rs)
use std::collections::BTreeSet;

/// Two copies of a pack of grid pictures: those either device added are in
/// it, and one either took out is not
pub fn pack(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    use commonty_photos_core::pack::{build, ids, table, tiles};
    let was: BTreeSet<[u8; 32]> = match base { Some(p) => ids(p).ok()?.into_iter().collect(), None => BTreeSet::new() };
    let held = |p: &[u8]| table(p).ok().map(|t| t.into_iter().map(|(id, _)| id).collect::<BTreeSet<_>>());
    let (in_a, in_b) = (held(a)?, held(b)?);
    // by id, and of two pictures of one photo the greater: one result,
    // whichever way round
    let mut all: std::collections::BTreeMap<[u8; 32], Vec<u8>> = Default::default();
    for (id, t) in tiles(a).ok()?.into_iter().chain(tiles(b).ok()?) {
        if was.contains(&id) && !(in_a.contains(&id) && in_b.contains(&id)) { continue; }
        let there = all.entry(id).or_default();
        if t > *there { *there = t; }
    }
    Some(build(&all.iter().map(|(id, t)| (*id, t.as_slice())).collect::<Vec<_>>()))
}
