//! An address looked for (docs/design/photos-dates.md): the town in the list
//! built into the app, then the street and the house number in the map's own
//! tiles round it. No service is asked: a box learns as much as from looking at
//! the map there.
use crate::map::{apart, layer, place_at, zigzag, Feature};
use crate::towns::{fold, Town, Towns};
use commonty_app_device::device::Device;
use commonty_photos_core::library::Place;

/// A street found, by its name as the map has it, the number where that is
/// known, and where that is.
#[derive(Clone, Debug, PartialEq)]
pub struct Found { pub name: String, pub number: Option<String>, pub place: Place }

/// What was typed, as a street, a number in it, and the towns it may be in.
pub struct Asked<'a> { pub street: String, pub number: Option<String>, pub towns: Vec<&'a Town> }

// how many towns of one name are looked at, and how far round each, in km
const TOWNS: usize = 2;
const ROUND: f64 = 4.0;
// a number this near to the street belongs to it
const BESIDE: f64 = 0.08;
const LONGEST: std::time::Duration = std::time::Duration::from_secs(5);

/// "12 Main St, Springfield, Illinois", or without the commas. None for what
/// names no street in a town.
pub fn asked<'a>(towns: &'a Towns, typed: &str) -> Option<Asked<'a>> {
    if typed.len() > 200 { return None; }
    let named = |of: &str| -> Vec<&'a Town> { let n = fold(of.split(',').next().unwrap_or_default()); towns.find(of, 5).into_iter().filter(|t| fold(&t.name) == n).take(TOWNS).collect() };
    let (street, of) = match typed.split_once(',') {
        Some((s, t)) => (s.to_string(), named(t)),
        None => {
            let words: Vec<&str> = typed.split_whitespace().collect();
            // the longest name a town has at the end: "Main Street New York"
            (1..=3.min(words.len().saturating_sub(1))).rev().find_map(|n| {
                let (s, t) = words.split_at(words.len() - n);
                // ("Main Street" is no Main in the town of Street)
                let t = if KINDS.contains(&same(&t.join(" ")).as_str()) { Vec::new() } else { named(&t.join(" ")) };
                (!t.is_empty()).then(|| (s.join(" "), t))
            })?
        }
    };
    let (numbers, name): (Vec<&str>, Vec<&str>) = street.split_whitespace().partition(|w| w.starts_with(|c: char| c.is_ascii_digit()) && w.len() <= 6 && !ordinal(w));
    (!of.is_empty() && !name.is_empty()).then(|| Asked { street: same(&name.join(" ")), number: numbers.first().map(|n| n.to_lowercase()), towns: of })
}
const KINDS: [&str; 9] = ["street", "road", "avenue", "boulevard", "drive", "lane", "square", "place", "court"];
// 5th Avenue's 5th is no house number
fn ordinal(w: &str) -> bool { ["st", "nd", "rd", "th"].iter().any(|e| w.to_lowercase().ends_with(e)) }

// a street's name to compare by: written out, without accents
fn same(name: &str) -> String {
    let low = fold(name);
    let words: Vec<String> = low.split_whitespace().map(|w| {
        let w = w.trim_end_matches('.');
        let whole = match w { "st" | "str" => "street", "rd" => "road", "ave" | "av" => "avenue", "blvd" => "boulevard", "dr" => "drive", "ln" => "lane", "sq" => "square", "pl" => "place", "ct" => "court", "hwy" => "highway", _ => w };
        // German ones are one word: Hauptstr. is Hauptstrasse
        if whole == w && w.len() > 5 && w.ends_with("str") { format!("{w}asse") } else { whole.to_string() }
    }).collect();
    words.join(" ")
}

/// The streets of that name round its towns, nearest to the middle first, at
/// most `most`. `tile` gives the map's at its deepest zoom `z`.
pub fn find(a: &Asked, z: u8, most: usize, tile: &dyn Fn(u32, u32) -> Option<Vec<u8>>) -> Vec<(Found, String)> {
    let mut all = Vec::new();
    for t in &a.towns {
        let mid = (t.place.lat, t.place.lon);
        let mut lines: Vec<(String, Vec<(f64, f64)>)> = Vec::new();
        let mut numbers: Vec<(f64, f64)> = Vec::new();
        for (x, y) in round(mid, z) {
            let Some(b) = tile(x, y) else { continue };
            for f in layer(&b, "roads") {
                let Some(name) = f.of("name").filter(|n| same(n) == a.street) else { continue };
                let drawn: Vec<(f64, f64)> = points(&f).into_iter().map(|(px, py)| place_at(z, x, y, px, py)).collect();
                match lines.iter_mut().find(|(n, _)| n == name) { Some((_, l)) => l.extend(drawn), None => lines.push((name.to_string(), drawn)) }
            }
            if let Some(n) = &a.number {
                for f in layer(&b, "buildings") {
                    if f.of("addr_housenumber").or_else(|| f.of("housenumber")).is_none_or(|h| h.to_lowercase() != *n) { continue; }
                    let p = points(&f);
                    if p.is_empty() { continue; }
                    let (sx, sy) = p.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
                    numbers.push(place_at(z, x, y, sx / p.len() as f64, sy / p.len() as f64));
                }
            }
        }
        for (name, line) in lines {
            let beside = |p: &(f64, f64)| line.iter().map(|q| apart(*p, *q)).fold(f64::INFINITY, f64::min);
            let house = numbers.iter().map(|p| (beside(p), *p)).filter(|(d, _)| *d <= BESIDE).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p);
            // the point of the street nearest to its own middle, so it lies on it
            let n = line.len().max(1) as f64;
            let c = line.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / n, s.1 + p.1 / n));
            let Some(on) = house.or_else(|| line.iter().copied().min_by(|a, b| apart(*a, c).total_cmp(&apart(*b, c)))) else { continue };
            let of = [&*t.name, &*t.region, &*t.country].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
            all.push((apart(mid, on), Found { name, number: house.and(a.number.clone()), place: Place { lat: on.0, lon: on.1 } }, of));
        }
        // the largest town that has it
        if !all.is_empty() { break; }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().take(most).map(|(_, f, of)| (f, of)).collect()
}

/// An address on this device's map: none without the detailed map, or where no
/// such street is found in a few seconds.
pub fn address(device: &Device, towns: &Towns, typed: &str, most: usize) -> Vec<(Found, String)> {
    let Some(a) = asked(towns, typed) else { return Vec::new() };
    let Some((map, z)) = crate::map::deepest(device) else { return Vec::new() };
    let began = std::time::Instant::now();
    find(&a, z, most, &|x, y| if began.elapsed() > LONGEST { None } else { map.tile(z, x, y).ok().flatten() })
}

// the tiles round a place, the nearest first
fn round((lat, lon): (f64, f64), z: u8) -> Vec<(u32, u32)> {
    let n = f64::from(1u32 << z);
    let (x, y) = ((lon + 180.0) / 360.0 * n, (1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0 * n);
    let r = ROUND / (40_075.0 * lat.to_radians().cos().max(0.05) / n);
    let far = |tx: i64, ty: i64| (tx as f64 + 0.5 - x).hypot(ty as f64 + 0.5 - y);
    let (from, to) = (|v: f64| (v - r).floor() as i64, |v: f64| (v + r).floor() as i64);
    let mut all: Vec<(i64, i64)> = (from(x)..=to(x)).flat_map(|tx| (from(y)..=to(y)).map(move |ty| (tx, ty))).filter(|&(tx, ty)| ty >= 0 && ty < n as i64 && far(tx, ty) <= r + 0.5).collect();
    all.sort_by(|a, b| far(a.0, a.1).total_cmp(&far(b.0, b.1)));
    all.into_iter().map(|(tx, ty)| (tx.rem_euclid(n as i64) as u32, ty as u32)).collect()
}

// where a feature is drawn in its tile, from 0 to 1: every point of its lines,
// and those between that are far apart, so that what stands beside it is near one
fn points(f: &Feature) -> Vec<(f64, f64)> {
    let (mut out, mut at, mut x, mut y) = (Vec::new(), 0, 0.0, 0.0);
    while let Some(head) = f.drawn.get(at) {
        at += 1;
        let (kind, n) = (head & 7, usize::try_from(head >> 3).unwrap_or(usize::MAX));
        if kind == 7 { continue; }
        if kind != 1 && kind != 2 { break; }
        for _ in 0..n {
            let (Some(dx), Some(dy)) = (f.drawn.get(at), f.drawn.get(at + 1)) else { return out };
            at += 2;
            let (dx, dy) = (zigzag(*dx) / f.extent, zigzag(*dy) / f.extent);
            let parts = if kind == 2 { ((dx.hypot(dy) / 0.03).ceil()).clamp(1.0, 50.0) as u32 } else { 1 };
            for k in 1..=parts { let s = f64::from(k) / f64::from(parts); out.push((x + dx * s, y + dy * s)); }
            (x, y) = (x + dx, y + dy);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // a tile as the map has them: layers of things with words and a drawing
    fn put(out: &mut Vec<u8>, mut n: u64) { while n > 127 { out.push(n as u8 | 128); n >>= 7; } out.push(n as u8); }
    fn bytes(out: &mut Vec<u8>, field: u64, b: &[u8]) { put(out, field << 3 | 2); put(out, b.len() as u64); out.extend(b); }
    type Thing<'a> = (&'a [(&'a str, &'a str)], &'a [(i64, i64)]);
    fn tile(layers: &[(&str, &[Thing])]) -> Vec<u8> {
        let mut t = Vec::new();
        for (name, things) in layers {
            let (mut l, mut words) = (Vec::new(), Vec::new());
            bytes(&mut l, 1, name.as_bytes());
            for (tags, line) in *things {
                let (mut f, mut g, mut d) = (Vec::new(), Vec::new(), Vec::new());
                for (k, v) in *tags { put(&mut g, words.len() as u64); put(&mut g, words.len() as u64); words.push((*k, *v)); }
                bytes(&mut f, 2, &g);
                let (mut x, mut y) = (0, 0);
                for (n, p) in line.iter().enumerate() {
                    if n == 0 { put(&mut d, 1 << 3 | 1); } else if n == 1 { put(&mut d, (line.len() as u64 - 1) << 3 | 2); }
                    for v in [p.0 - x, p.1 - y] { put(&mut d, ((v << 1) ^ (v >> 63)) as u64); }
                    (x, y) = *p;
                }
                bytes(&mut f, 4, &d);
                bytes(&mut l, 2, &f);
            }
            for (k, _) in &words { bytes(&mut l, 3, k.as_bytes()); }
            for (_, v) in &words { let mut b = Vec::new(); bytes(&mut b, 1, v.as_bytes()); bytes(&mut l, 4, &b); }
            bytes(&mut t, 3, &l);
        }
        t
    }

    #[test]
    fn an_address_is_read_as_people_write_it() {
        let towns = crate::towns::built_in();
        for (typed, street, number, town) in [
            ("12 Main St, Springfield, Illinois", "main street", Some("12"), "Springfield"), ("Hauptstr. 7a, Halle (Saale)", "hauptstrasse", Some("7a"), "Halle (Saale)"),
            ("Hauptstraße, Obertraun", "hauptstrasse", None, "Obertraun"), ("5th Avenue New York City", "5th avenue", None, "New York City"), ("350 5th Ave, New York City", "5th avenue", Some("350"), "New York City"),
        ] {
            let a = asked(&towns, typed).unwrap_or_else(|| panic!("{typed}"));
            assert_eq!((a.street.as_str(), a.number.as_deref(), &*a.towns[0].name), (street, number, town), "{typed}");
        }
        for none in ["Springfield", "Main Street", "12, Springfield", "", ",", "Main Street, Nowhereville"] { assert!(asked(&towns, none).is_none(), "{none}"); }
    }

    #[test]
    fn a_street_and_its_number_are_found_in_the_tiles_round_the_town() {
        let towns = crate::towns::built_in();
        let a = asked(&towns, "12 Hauptstr., Obertraun").unwrap();
        let mid = a.towns[0].place.clone();
        let all = round((mid.lat, mid.lon), 15);
        assert!(all.len() > 20 && all.len() < 120, "{}", all.len());
        // the street in the middle tile, its 12 beside it; another 12 far off it,
        // in another street of the same tile
        let main: Thing = (&[("kind", "minor_road"), ("name", "Hauptstraße")], &[(0, 1000), (4096, 1000)]);
        let other: Thing = (&[("name", "Seestraße")], &[(0, 4000), (4096, 4000)]);
        type House = (Vec<(&'static str, &'static str)>, Vec<(i64, i64)>);
        let house = |n: &'static str, x: i64, y: i64| -> House { (vec![("kind", "address"), ("addr_housenumber", n)], vec![(x, y)]) };
        let (right, wrong, seven) = (house("12", 2500, 1100), house("12", 500, 3900), house("7", 1000, 1100));
        let b = tile(&[("roads", &[main, other]), ("buildings", &[(&wrong.0, &wrong.1), (&seven.0, &seven.1), (&right.0, &right.1)])]);
        let one = |x: u32, y: u32| ((x, y) == all[0]).then(|| b.clone());
        let found = find(&a, 15, 5, &one);
        assert_eq!(found.len(), 1);
        let (f, of) = &found[0];
        let at = place_at(15, all[0].0, all[0].1, 2500.0 / 4096.0, 1100.0 / 4096.0);
        assert_eq!((f.name.as_str(), f.number.as_deref(), of.contains("Obertraun")), ("Hauptstraße", Some("12"), true));
        assert!(apart(at, (f.place.lat, f.place.lon)) < 0.001, "{f:?} {at:?}");
        // a number the map hasn't: the street, and no number said
        let a = asked(&towns, "99 Hauptstraße, Obertraun").unwrap();
        let f = find(&a, 15, 5, &one).remove(0).0;
        let (lat, _) = place_at(15, all[0].0, all[0].1, 0.5, 1000.0 / 4096.0);
        assert_eq!(f.number, None);
        assert!((f.place.lat - lat).abs() < 1e-9, "on the street");
        // no such street, no map, and a tile that is no tile
        assert!(find(&asked(&towns, "Nowhere Lane, Obertraun").unwrap(), 15, 5, &one).is_empty());
        assert!(find(&a, 15, 5, &|_, _| None).is_empty());
        for n in 0..b.len() { let _ = find(&a, 15, 5, &|x, y| ((x, y) == all[0]).then(|| b[..n].to_vec())); }
    }
}
