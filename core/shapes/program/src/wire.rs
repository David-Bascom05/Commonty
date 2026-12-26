//! What is handed on, all little-endian: "CSHP", 1, then the parts and where
//! each stands. A text is its length and its UTF-8.
//!   u32 parts:  text name, u8 has a colour, 3 x u8 colour,
//!               u32 corners, 3 x f32 each; u32 triangles, 3 x u32 each;
//!               u32 colours of its faces, 3 x u8 each, and where there are any
//!               a u8 for each triangle: 0 the part's own, else which of them
//!   u32 placed: u32 part, 12 x f64 (three axes, then where, in mm), u32 names, a text each
//!   u32 parts of the file there is no picture of
//! app/web/shared/preview/read/shapes.js reads it, and believes none of it.
use crate::fg::Said;
use crate::paint::{bytes, Colours};
use forge_step::read::{Imported, Solid};
use forge_topo::Name;
use std::collections::BTreeMap;

const TRIANGLES: usize = 4_000_000;
const PARTS: usize = 10_000;
const PLACED: usize = 20_000;
const DEEP: usize = 32;

pub struct TooMuch;

fn number(out: &mut Vec<u8>, n: usize) -> Result<(), TooMuch> { out.extend(u32::try_from(n).map_err(|_| TooMuch)?.to_le_bytes()); Ok(()) }
fn text(out: &mut Vec<u8>, s: &str) -> Result<(), TooMuch> {
    let short: String = s.chars().take(200).collect();
    number(out, short.len())?;
    out.extend(short.as_bytes());
    Ok(())
}

/// A part's faces that have a colour of their own: the colours, and each
/// triangle's. A face goes by the name the reader gave it, which a piece of it
/// keeps (forge-step's `Build`, forge-topo's `Name::whole`)
fn painted(s: &Solid, triangles: &[u32], colours: &Colours) -> (Vec<[u8; 3]>, Vec<u8>) {
    let salt = Name::feature(u64::from(s.entity)).with_str("step");
    let of: BTreeMap<Name, [u8; 3]> = colours.iter().map(|(id, c)| (salt.with(u64::from(*id)).whole(), *c)).collect();
    let mut all: Vec<[u8; 3]> = Vec::new();
    let faces: Vec<u8> = s.body.face_ids().map(|f| {
        let Some(c) = of.get(&s.body.face(f).name.whole()) else { return 0 };
        let at = all.iter().position(|x| x == c).unwrap_or_else(|| { if all.len() < 255 { all.push(*c); } all.len() - 1 });
        at as u8 + 1
    }).collect();
    if all.is_empty() { return (all, vec![]); }
    let each = triangles.iter().map(|f| faces.get(*f as usize).copied().unwrap_or(0)).collect();
    (all, each)
}

pub fn written(read: Imported, colours: &Colours, said: &Said, lost: bool) -> Result<Vec<u8>, TooMuch> {
    let mut out = b"CSHP\x01\0\0\0".to_vec();
    let (mut at, mut each) = (BTreeMap::new(), Vec::new());
    let mut left = read.refusals.len();
    for s in &read.solids {
        match &s.mesh { Some(m) if !m.triangles.is_empty() => { at.insert(s.entity, (each.len(), m.triangles.len())); each.push((s, m)); } _ => left += 1 }
    }
    if each.len() > PARTS || each.iter().map(|(_, m)| m.triangles.len()).sum::<usize>() > TRIANGLES { return Err(TooMuch); }
    // a solid without a name goes by its product's
    let product: BTreeMap<u32, &str> = read.occurrences.iter().filter_map(|o| Some((o.solid, o.path.last()?.as_str()))).collect();
    number(&mut out, each.len())?;
    for (s, m) in &each {
        let name = if s.name.is_empty() { product.get(&s.entity).copied().unwrap_or_default() } else { &s.name };
        text(&mut out, name)?;
        let colour = s.colour.map(bytes).or_else(|| said.colours.get(name).copied());
        out.push(u8::from(colour.is_some()));
        out.extend(colour.unwrap_or_default());
        number(&mut out, m.positions.len())?;
        for p in &m.positions { for v in [p.x, p.y, p.z] { out.extend((v as f32).to_le_bytes()); } }
        number(&mut out, m.triangles.len())?;
        for t in &m.triangles { for i in t { out.extend(i.to_le_bytes()); } }
        let (all, triangles) = painted(s, &m.face_of, colours);
        number(&mut out, all.len())?;
        out.extend(all.as_flattened());
        out.extend(&triangles);
    }
    // where each stands: as the assembly has it, and a solid it does not name, as
    // it is; but where places are lost, that one is not shown to stand anywhere
    let used: std::collections::BTreeSet<u32> = read.occurrences.iter().map(|o| o.solid).collect();
    let mut placed: Vec<(usize, [f64; 12], Vec<&str>)> = Vec::new();
    let mut drawn = 0usize;
    for o in &read.occurrences {
        let Some(&(part, n)) = at.get(&o.solid) else { continue };
        drawn += n;
        if placed.len() >= PLACED || drawn > TRIANGLES { return Err(TooMuch); }
        let (f, c) = (&o.frame, |v: forge_math::Vec3| [v.x, v.y, v.z]);
        let [x, y, z] = [c(f.x().into()), c(f.y().into()), c(f.z().into())];
        placed.push((part, [x[0], x[1], x[2], y[0], y[1], y[2], z[0], z[1], z[2], f.origin.x, f.origin.y, f.origin.z], o.instance_path.iter().take(DEEP).map(|n| said.uses.get(n).unwrap_or(n).as_str()).collect()));
    }
    // by its own number: a body Parasolid places twice is two solids of one entity
    for (k, (s, _)) in each.iter().enumerate() {
        if used.contains(&s.entity) { continue; }
        if lost { left += 1; continue; }
        placed.push((k, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0], vec![]));
    }
    number(&mut out, placed.len())?;
    for (part, m, names) in placed {
        number(&mut out, part)?;
        for v in m { out.extend(v.to_le_bytes()); }
        number(&mut out, names.len())?;
        for n in names { text(&mut out, n)?; }
    }
    number(&mut out, left)?;
    Ok(out)
}
