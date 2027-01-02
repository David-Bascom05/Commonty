//! The towns of the world by name, built into the app (photos.md, Dates and
//! places: the spec): looking for one, and the one nearest a place. Nothing
//! about where a photo was taken is asked of a box or the network. The list is
//! GeoNames' (map/VENDOR), made by map/towns.py.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_photos_core::library::Place;
use std::collections::HashMap;
use std::sync::Arc;

static FILE: &[u8] = include_bytes!("../map/towns.tsv.gz");
// larger than the list is, smaller than harm
const MOST: u64 = 32 << 20;

/// A town: its region and country tell it from others of its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Town { pub name: Box<str>, pub region: Arc<str>, pub country: Arc<str>, pub place: Place, pub people: u32 }

/// All of them, read at the first need and let go at the lock.
#[derive(Default)]
pub struct Towns {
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

#[derive(Default)]
struct Kept(Option<Arc<Towns>>);
impl OfSitting for Kept {
    const APP: &'static str = "photos";
}

/// The list; none of it while the app is locked.
pub fn towns(device: &Device) -> Arc<Towns> {
    let all = || Arc::new(built_in());
    device.this_sitting().and_then(|s| s.memory(|k: &mut Kept| k.0.clone())).flatten().unwrap_or_else(|| {
        let Some(s) = device.this_sitting() else { return Arc::default() };
        // read outside the memory's lock: it takes a moment
        let read = all();
        s.memory(|k: &mut Kept| k.0.get_or_insert(read).clone()).unwrap_or_default()
    })
}
pub(crate) fn built_in() -> Towns { commonty_photos_store::pmtiles::gunzip(FILE, MOST).ok().and_then(|b| String::from_utf8(b).ok()).map(|t| read(&t)).unwrap_or_default() }
fn read(text: &str) -> Towns {
    let mut countries: HashMap<&str, Arc<str>> = HashMap::new();
    let mut regions: HashMap<(&str, &str), Arc<str>> = HashMap::new();
    let (mut t, none) = (Towns::default(), Arc::<str>::from(""));
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[..] {
            ["c", code, name] => { countries.insert(code, name.into()); }
            ["r", country, code, name] => { regions.insert((country, code), name.into()); }
            [name, country, region, lat, lon, people] => {
                let (Ok(lat), Ok(lon)) = (lat.parse::<f64>(), lon.parse::<f64>()) else { continue };
                let place = Place { lat: lat / 1000.0, lon: lon / 1000.0 };
                t.cells.entry(cell(place.lat, place.lon)).or_default().push(t.all.len() as u32);
                t.folded.push(fold(name).into_boxed_str());
                t.all.push(Town { name: name.into(), region: regions.get(&(country, region)).unwrap_or(&none).clone(), country: countries.get(country).unwrap_or(&none).clone(), place, people: people.parse().unwrap_or(0) });
            }
            _ => {}
        }
    }
    t
}

// how people write them
fn short(country: &str) -> &'static [&'static str] {
    match country { "United States" => &["usa", "us"], "United Kingdom" => &["uk", "gb", "england", "scotland", "wales"], _ => &[] }
}

const NEAR_KM: f64 = 15.0;

impl Towns {
    /// The towns whose name begins with what was typed, the larger first; one
    /// of that very name counts as twenty times its people, and the largest of
    /// those is always there. After a comma: its region or country,
    /// "springfield, ill".
    pub fn find(&self, typed: &str, most: usize) -> Vec<&Town> {
        let mut parts = typed.split(',').map(fold);
        let name = parts.next().unwrap_or_default();
        let more: Vec<String> = parts.filter(|p| !p.is_empty()).collect();
        if name.is_empty() || typed.len() > 200 { return Vec::new(); }
        let fits = |x: &Town| more.iter().all(|m| fold(&x.region).starts_with(m) || fold(&x.country).starts_with(m) || short(&x.country).contains(&m.as_str()));
        let (mut same, mut begins) = (Vec::new(), Vec::new());
        for (x, folded) in self.all.iter().zip(&self.folded) {
            if !folded.starts_with(name.as_str()) || !fits(x) { continue; }
            // most people first already
            let into = if folded.len() == name.len() { &mut same } else { &mut begins };
            if into.len() < most { into.push(x); }
        }
        let (first, exact) = (same.first().copied(), same.len());
        let mut all: Vec<(bool, &Town)> = same.into_iter().chain(begins).enumerate().map(|(n, x)| (n < exact, x)).collect();
        all.sort_by_key(|(same, x)| std::cmp::Reverse(u64::from(x.people.max(1)) * if *same { 20 } else { 1 }));
        all.truncate(most);
        if let (Some(x), false) = (first, all.iter().any(|(same, _)| *same)) { if let Some(last) = all.last_mut() { *last = (true, x); } }
        all.into_iter().map(|(_, x)| x).collect()
    }

    /// The town nearest a place, within 15 km.
    pub fn nearest(&self, lat: f64, lon: f64) -> Option<&Town> {
        if !(-85.0..=85.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) { return None; }
        let (up, wide) = (NEAR_KM / 111.0, NEAR_KM / (111.0 * lat.to_radians().cos()));
        let (from, to) = (cell(lat - up, lon - wide), cell(lat + up, lon + wide));
        (from.0..=to.0).flat_map(|a| (from.1..=to.1).map(move |b| (a, b)))
            // round the date line
            .map(|(a, b)| (a, if b < -1800 { b + 3600 } else if b >= 1800 { b - 3600 } else { b }))
            .filter_map(|c| self.cells.get(&c)).flatten().filter_map(|n| self.all.get(*n as usize))
            .map(|x| (crate::map::apart((lat, lon), (x.place.lat, x.place.lon)), x))
            .filter(|(km, _)| *km <= NEAR_KM).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, x)| x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_town_is_found_as_it_is_typed_the_larger_first() {
        let all = built_in();
        let find = |t: &str, n| all.find(t, n);
        let first = |t: &str| find(t, 5).first().map(|t| (&*t.name, &*t.region, &*t.country));
        assert_eq!(first("bost"), Some(("Boston", "Massachusetts", "United States")));
        assert_eq!(first("Boston, UK"), Some(("Boston", "England", "United Kingdom")));
        assert_eq!(first("springfield, ill"), Some(("Springfield", "Illinois", "United States")));
        assert_eq!(first("zurich").map(|t| t.0), Some("Zürich"));
        assert_eq!(first("SAO PAULO").map(|t| t.0), Some("São Paulo"));
        assert!(find("bost", 5).iter().any(|t| &*t.name == "Bost"), "the small one of that name too");
        // one of a few hundred people, and one that begins like a larger town
        assert!(find("Obertraun", 5).iter().any(|t| &*t.country == "Austria" && t.people < 1000));
        assert_eq!(first("York, England").map(|t| t.0), Some("York"));
        assert!(find("", 5).is_empty() && find(",", 5).is_empty() && find("qqqqzz", 5).is_empty() && find(&"a".repeat(300), 5).is_empty());
        assert_eq!(find("san", 7).len(), 7);
    }

    #[test]
    fn a_place_is_near_its_own_town_and_the_sea_near_none() {
        let all = built_in();
        let near = |lat, lon| all.nearest(lat, lon).map(|t| &*t.name);
        assert_eq!(near(47.557, 13.686), Some("Obertraun"));
        assert_eq!(near(0.0, -30.0), None);
        for (lat, lon) in [(f64::NAN, 0.0), (0.0, f64::NAN), (90.0, 0.0), (0.0, 181.0)] { assert_eq!(near(lat, lon), None); }
        // either side of the date line, in Fiji
        assert_eq!(all.nearest(-16.8, 179.99).map(|t| &t.country), all.nearest(-16.8, -179.99).map(|t| &t.country));
    }

    #[test]
    fn every_town_is_read_with_its_country() {
        let t = built_in();
        assert!(t.all.len() > 220_000, "{}", t.all.len());
        assert!(t.all.iter().all(|t| t.country.len() > 2 && (-90.0..=90.0).contains(&t.place.lat) && (-180.0..=180.0).contains(&t.place.lon)));
    }
}
