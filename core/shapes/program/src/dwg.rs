//! A DWG drawing's model space as ForgeCAD draws it, blocks, line types,
//! hatching and texts worked out, all little-endian: "CDWG", 1, then
//!   f64 a unit in mm, or 0 where it isn't said
//!   u32 layers: u32 length and UTF-8 of its name, 3 x u8 colour, u8 off
//!   u32 items:  u32 the entity it is part of, u32 layer, 3 x u8 colour,
//!               u8 kind: 0 a line, 1 one that closes, 2 an area, 3 a line for
//!               every two points; u32 rings, each u32 points and 2 x f64 a point
//!   u32 entities there is no picture of
//! app/web/shared/preview/read/dwg.js reads it, and believes none of it.
use forge_dwg::file::{read, Drawing};
use forge_dwg::fonts::FontSet;
use forge_dwg::header::Val;
use forge_dwg::scene::{build, plan, Options, Prim, Space};
use std::collections::BTreeSet;

const ITEMS: usize = 2_000_000;
const POINTS: usize = 4_000_000; // 16 bytes each: what is said has its own limit
const LAYERS: usize = 20_000;

/// Why there is none
pub enum No { Unread, Old, TooMuch }

// what is seen of these is part of another, or nothing by its nature
const QUIET: [&str; 11] = ["Text", "MText", "Attrib", "AttDef", "Block", "EndBlk", "SeqEnd", "Insert", "MInsert", "Viewport", "Wipeout"];

fn unit(d: &Drawing) -> f64 {
    let Some(Val::I(n)) = d.header.get("INSUNITS") else { return 0.0 };
    match n { 1 => 25.4, 2 => 304.8, 4 => 1.0, 5 => 10.0, 6 => 1000.0, 7 => 1e6, 8 => 25.4e-6, 9 => 0.0254, 10 => 914.4, 13 => 0.001, 14 => 100.0, _ => 0.0 }
}

pub fn written(file: &[u8]) -> Result<Vec<u8>, No> {
    // since AutoCAD 2000 (AC1015); an older one is told by the same letters
    if let Some(n) = file.get(..6).and_then(|m| std::str::from_utf8(m).ok()?.strip_prefix("AC")?.parse::<u32>().ok()) && n < 1015 { return Err(No::Old); }
    let d = read(file).map_err(|_| No::Unread)?;
    let (fonts, mut how) = (FontSet::new(), Options { chord: 0.0, all_layers: true });
    // as fine as its size asks, in steps: a line more doesn't cut every circle anew
    let fine = plan(&d, Space::Model, &fonts, &how).chord;
    if fine.is_finite() && fine > 0.0 { how.chord = 8f64.powf(fine.log(8.0).floor()); }
    let scene = build(&d, Space::Model, &fonts, &how);
    if scene.layers.len() > LAYERS || scene.items.len() > ITEMS { return Err(No::TooMuch); }

    let mut out = b"CDWG\x01\0\0\0".to_vec();
    let number = |out: &mut Vec<u8>, n: usize| out.extend((n as u32).to_le_bytes());
    out.extend(unit(&d).to_le_bytes());
    number(&mut out, scene.layers.len());
    for l in &scene.layers {
        let name: String = l.name.chars().take(200).collect();
        number(&mut out, name.len());
        out.extend(name.as_bytes());
        out.extend(l.rgb);
        out.push(u8::from(!l.on || l.frozen));
    }
    // a mask hides what was drawn before it, whatever the layer: layers here are
    // drawn one after the other, so it would hide what it must not
    let items: Vec<_> = scene.items.iter().filter(|i| !matches!(i.prim, Prim::Mask { .. })).collect();
    number(&mut out, items.len());
    let mut points = 0;
    for i in &items {
        let one;
        let (kind, rings) = match &i.prim {
            Prim::Path { pts, closed } => { one = [pts.clone()]; (u8::from(*closed), &one[..]) }
            Prim::Segments { pts } => { one = [pts.clone()]; (3, &one[..]) }
            Prim::Fill { rings } | Prim::Mask { rings } => (2, &rings[..]),
        };
        number(&mut out, i.entity as usize);
        number(&mut out, i.layer);
        out.extend(i.rgb);
        out.push(kind);
        number(&mut out, rings.len());
        for r in rings {
            points += r.len();
            if points > POINTS { return Err(No::TooMuch); }
            number(&mut out, r.len());
            for v in r.iter().flatten() { out.extend(v.to_le_bytes()); }
        }
    }
    let seen: BTreeSet<u32> = scene.items.iter().map(|i| i.entity).collect();
    let left = d.objects.iter().filter(|(h, o)| o.ent.as_ref().is_some_and(|e| e.entmode == 2) && !seen.contains(h) && !QUIET.contains(&o.data.name().as_str())).count();
    number(&mut out, left);
    Ok(out)
}
