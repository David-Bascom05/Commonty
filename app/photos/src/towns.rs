//! The towns of the world by name, built into the app (photos.md, Dates and
//! places: the spec): looking for one, and the one nearest a place. Nothing
//! about where a photo was taken is asked of a box or the network. The list is
//! GeoNames' (map/VENDOR), made by map/towns.py.
use commonty_photos_core::library::Place;
use std::collections::HashMap;

static FILE: &[u8] = include_bytes!("../map/towns.tsv.gz");
// larger than the list is, smaller than harm
const MOST: u64 = 32 << 20;

/// A town: its region and country tell it from others of its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Town { pub name: &'static str, pub region: &'static str, pub country: &'static str, pub place: Place, pub people: u32 }

struct Towns {
    // by people, most first
    all: Vec<Town>,
    // each name as it is looked for, in the same order, a line each
    folded: Vec<Box<str>>,
    // which towns are in each tenth of a degree
    cells: HashMap<(i16, i16), Vec<u32>>,
}

/// A name as people type it: small letters, without their marks.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' | 'ạ' | 'ả' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'ǎ' => out.push('a'),
            'æ' => out.push_str("ae"),
            'ç' | 'ć' | 'č' | 'ċ' | 'ĉ' => out.push('c'),
            'ď' | 'đ' | 'ð' | 'ḍ' | 'ḏ' => out.push('d'),
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ẹ' | 'ẻ' | 'ẽ' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'ə' => out.push('e'),
            'ğ' | 'ģ' | 'ġ' | 'ĝ' | 'ǧ' => out.push('g'),
            'ħ' | 'ḥ' | 'ḩ' | 'ĥ' | 'ẖ' => out.push('h'),
            'ì'..='ï' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ỉ' | 'ị' | 'ĩ' => out.push('i'),
            'ķ' | 'ḵ' | 'ḳ' => out.push('k'),
            'ł' | 'ľ' | 'ļ' | 'ĺ' | 'ḷ' => out.push('l'),
            'ñ' | 'ń' | 'ň' | 'ņ' | 'ṅ' | 'ṇ' | 'ŋ' => out.push('n'),
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ọ' | 'ỏ' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' => out.push('o'),
            'œ' => out.push_str("oe"),
            'ř' | 'ŕ' | 'ŗ' | 'ṛ' => out.push('r'),
            'ś' | 'š' | 'ş' | 'ș' | 'ŝ' | 'ṣ' | 'ṡ' => out.push('s'),
            'ß' => out.push_str("ss"),
            'ť' | 'ţ' | 'ț' | 'ṭ' | 'ṯ' | 'ŧ' => out.push('t'),
            'þ' => out.push_str("th"),
            'ù'..='ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ụ' | 'ủ' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' | 'ũ' | 'ǔ' => out.push('u'),
            'ŵ' => out.push('w'),
            'ý' | 'ÿ' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' | 'ŷ' => out.push('y'),
            'ź' | 'ž' | 'ż' | 'ẓ' | 'ẕ' => out.push('z'),
            // a mark of its own, over the letter before it
            '\u{300}'..='\u{36f}' | '\'' | '’' | '‘' | 'ʼ' | 'ʻ' | '`' | '.' => {}
            '-' | '/' | '(' | ')' | '–' => out.push(' '),
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cell(lat: f64, lon: f64) -> (i16, i16) { ((lat * 10.0).floor() as i16, (lon * 10.0).floor() as i16) }

// the same for everyone, so kept as it is
fn towns() -> &'static Towns {
    static ALL: std::sync::OnceLock<Towns> = std::sync::OnceLock::new();
    ALL.get_or_init(|| read(Box::leak(commonty_photos_store::pmtiles::gunzip(FILE, MOST).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default().into_boxed_str())))
}
fn read(text: &'static str) -> Towns {
    let (mut countries, mut regions) = (HashMap::new(), HashMap::new());
    let mut t = Towns { all: Vec::new(), folded: Vec::new(), cells: HashMap::new() };
    for line in text.lines() {
        let f: Vec<&'static str> = line.split('\t').collect();
        match f[..] {
            ["c", code, name] => { countries.insert(code, name); }
            ["r", country, code, name] => { regions.insert((country, code), name); }
            [name, country, region, lat, lon, people] => {
                let (Ok(lat), Ok(lon)) = (lat.parse::<f64>(), lon.parse::<f64>()) else { continue };
                let place = Place { lat: lat / 1000.0, lon: lon / 1000.0 };
                t.cells.entry(cell(place.lat, place.lon)).or_default().push(t.all.len() as u32);
                t.folded.push(fold(name).into_boxed_str());
                t.all.push(Town { name, region: regions.get(&(country, region)).copied().unwrap_or(""), country: countries.get(country).copied().unwrap_or(country), place, people: people.parse().unwrap_or(0) });
            }
            _ => {}
        }
    }
    t
}

/// The towns whose name begins with what was typed, the larger first, those
/// of that very name before the rest. After a comma: its region or country,
/// "springfield, ill".
pub fn find(typed: &str, most: usize) -> Vec<Town> {
    let mut parts = typed.split(',').map(fold);
    let name = parts.next().unwrap_or_default();
    let more: Vec<String> = parts.filter(|p| !p.is_empty()).collect();
    if name.is_empty() || typed.len() > 200 { return Vec::new(); }
    let t = towns();
    let fits = |x: &Town| more.iter().all(|m| fold(x.region).starts_with(m) || fold(x.country).starts_with(m) || short(x.country).contains(&m.as_str()));
    let (mut same, mut begins) = (Vec::new(), Vec::new());
    for (x, folded) in t.all.iter().zip(&t.folded) {
        if !folded.starts_with(name.as_str()) || !fits(x) { continue; }
        if folded.len() == name.len() { same.push(*x); } else if begins.len() < most { begins.push(*x); }
        if same.len() >= most { break; }
    }
    same.extend(begins);
    same.truncate(most);
    same
}
// how people write them
fn short(country: &str) -> &'static [&'static str] {
    match country { "United States" => &["usa", "us"], "United Kingdom" => &["uk", "gb", "england", "scotland", "wales"], _ => &[] }
}

const NEAR_KM: f64 = 15.0;
/// The town nearest a place, within 15 km.
pub fn nearest(lat: f64, lon: f64) -> Option<&'static Town> {
    if !(-85.0..=85.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) { return None; }
    let t = towns();
    let (up, wide) = (NEAR_KM / 111.0, NEAR_KM / (111.0 * lat.to_radians().cos()));
    let (from, to) = (cell(lat - up, lon - wide), cell(lat + up, lon + wide));
    (from.0..=to.0).flat_map(|a| (from.1..=to.1).map(move |b| (a, b)))
        // round the date line
        .map(|(a, b)| (a, if b < -1800 { b + 3600 } else if b >= 1800 { b - 3600 } else { b }))
        .filter_map(|c| t.cells.get(&c)).flatten().filter_map(|n| t.all.get(*n as usize))
        .map(|x| (crate::map::apart((lat, lon), (x.place.lat, x.place.lon)), x))
        .filter(|(km, _)| *km <= NEAR_KM).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, x)| x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_town_is_found_as_it_is_typed_the_larger_first() {
        let first = |t: &str| find(t, 5).first().map(|t| (t.name, t.region, t.country));
        assert_eq!(first("bost"), Some(("Boston", "Massachusetts", "United States")));
        assert_eq!(first("Boston, UK"), Some(("Boston", "England", "United Kingdom")));
        assert_eq!(first("springfield, ill"), Some(("Springfield", "Illinois", "United States")));
        assert_eq!(first("zurich").map(|t| t.0), Some("Zürich"));
        assert_eq!(first("SAO PAULO").map(|t| t.0), Some("São Paulo"));
        // one of a few hundred people, and one that begins like a larger town
        assert!(find("Hallstatt", 5).iter().any(|t| t.country == "Austria" && t.people < 1000));
        assert_eq!(first("York, England").map(|t| t.0), Some("York"));
        assert!(find("", 5).is_empty() && find(",", 5).is_empty() && find("qqqqzz", 5).is_empty() && find(&"a".repeat(300), 5).is_empty());
        assert_eq!(find("san", 7).len(), 7);
    }

    #[test]
    fn a_place_is_near_its_own_town_and_the_sea_near_none() {
        let near = |lat, lon| nearest(lat, lon).map(|t| t.name);
        assert_eq!(near(47.562, 13.649), Some("Hallstatt"));
        assert_eq!(near(0.0, -30.0), None);
        for (lat, lon) in [(f64::NAN, 0.0), (0.0, f64::NAN), (90.0, 0.0), (0.0, 181.0)] { assert_eq!(near(lat, lon), None); }
        // either side of the date line, in Fiji
        assert_eq!(nearest(-16.8, 179.99).map(|t| t.country), nearest(-16.8, -179.99).map(|t| t.country));
    }

    #[test]
    fn every_town_is_read_with_its_country() {
        let t = towns();
        assert!(t.all.len() > 220_000, "{}", t.all.len());
        assert!(t.all.iter().all(|t| t.country.len() > 2 && (-90.0..=90.0).contains(&t.place.lat) && (-180.0..=180.0).contains(&t.place.lon)));
    }
}
