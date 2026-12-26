//! The colours a STEP file gives its faces, which the reader does not hand on:
//! it gives the solids' alone.
use forge_step::part21::{File, Limits, Record, Value};
use std::collections::BTreeMap;

/// By what has it: a face, or another thing of the file
pub type Colours = BTreeMap<u32, [u8; 3]>;

pub fn bytes(c: [f64; 3]) -> [u8; 3] { c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8) }

fn number(v: Option<&Value>) -> Option<f64> {
    match v { Some(Value::Real(x)) => Some(*x), Some(Value::Int(i)) => Some(*i as f64), _ => None }
}

// what a style comes to, some references further on: AP214's chain is five
// long. Its steps are counted, as one file's styles may name each other
fn colour(f: &File<'_>, styles: &Value) -> Option<[u8; 3]> {
    let mut left = 200;
    let mut now = vec![*styles];
    for _ in 0..12 {
        let mut next = Vec::new();
        for v in now {
            left -= 1;
            if left < 0 { return None; }
            match v {
                Value::List(at, n) => next.extend(f.run(at, n).iter().take(50)),
                Value::Ref(id) => {
                    let Some(r) = f.records_of(id).and_then(|r| r.first()) else { continue };
                    let a = f.args(r);
                    if f.name(r) == "COLOUR_RGB" { return Some(bytes([number(a.get(1))?, number(a.get(2))?, number(a.get(3))?])); }
                    next.extend(a.iter().take(50));
                }
                _ => {}
            }
        }
        now = next;
    }
    None
}

pub fn colours(text: &[u8], limits: &Limits) -> Colours {
    let mut out = Colours::new();
    if !text.windows(10).any(|w| w == b"COLOUR_RGB") { return out; }
    let Ok(f) = forge_step::part21::parse(text, limits) else { return out };
    for &(_, at, n) in &f.ids {
        let Some(r): Option<&Record> = f.records.get(at as usize..(at + n) as usize).and_then(|r| r.first()) else { continue };
        // one that takes another's place has the last word
        let over = match f.name(r) { "STYLED_ITEM" => false, "OVER_RIDING_STYLED_ITEM" => true, _ => continue };
        let (Some(styles), Some(Value::Ref(item))) = (f.args(r).get(1), f.args(r).get(2)) else { continue };
        let Some(c) = colour(&f, styles) else { continue };
        if over { out.insert(*item, c); } else { out.entry(*item).or_insert(c); }
    }
    out
}
