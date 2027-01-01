//! Google Takeout (photos.md, Import): each photo comes with a JSON file of
//! its own holding what Google kept of it (the date, the place, a
//! description, the people, whether it was archived or in the trash), named
//! after the photo in ways that vary: `IMG_1.JPG.json`,
//! `IMG_1.JPG.supplemental-metadata.json`, the name without ".json" cut at 46
//! UTF-16 units (`IMG_1.JPG.supplemental-me.json`), the copy number moved
//! (`IMG_1(1).JPG` has `IMG_1.JPG(1).json`). An edited copy and the video of
//! a Live or motion photo have none of their own. Folder names and "-edited"
//! are in the language of the account.
use crate::exif::Details;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What Google kept of one photo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sidecar {
    pub taken: Option<i64>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub description: Option<String>,
    pub title: Option<String>,
    pub favourite: bool,
    pub archived: bool,
    pub trashed: bool,
    /// in the Locked Folder
    pub locked: bool,
    /// it came by partner sharing
    pub partner: bool,
    pub people: Vec<String>,
}

/// What a JSON file of an export is.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Photo(Box<Sidecar>),
    /// an album's own details, in its folder
    Album { title: String, about: Option<String> },
    Other,
}

fn text(v: &Value) -> Option<String> { v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string) }
fn time(v: &Value) -> Option<i64> {
    let t = &v["timestamp"];
    // 0 is what Google writes for a date it does not know
    t.as_str().and_then(|s| s.trim().parse().ok()).or_else(|| t.as_i64()).filter(|t| *t != 0)
}

/// Any file called .json; one that does not read is `Other`.
pub fn read(json: &[u8]) -> Json {
    let Ok(v) = serde_json::from_slice::<Value>(json) else { return Json::Other };
    let album = |v: &Value| Json::Album { title: text(&v["title"]).unwrap_or_default(), about: text(&v["description"]) };
    if v["albumData"].is_object() { return album(&v["albumData"]); }
    if !v["photoTakenTime"].is_object() {
        return if v["title"].is_string() && ["access", "date", "description"].iter().any(|k| v.get(k).is_some()) || v.as_object().is_some_and(|o| o.len() == 1 && o.contains_key("title")) { album(&v) } else { Json::Other };
    }
    let on = |k: &str| v[k].as_bool().unwrap_or(false);
    let place = ["geoData", "geoDataExif"].iter().find_map(|k| {
        let (lat, lon) = (v[k]["latitude"].as_f64()?, v[k]["longitude"].as_f64()?);
        ((lat != 0.0 || lon != 0.0) && lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some((lat, lon))
    });
    Json::Photo(Box::new(Sidecar {
        taken: time(&v["photoTakenTime"]),
        lat: place.map(|p| p.0),
        lon: place.map(|p| p.1),
        description: text(&v["description"]),
        title: text(&v["title"]),
        favourite: on("favorited"),
        archived: on("archived"),
        trashed: on("trashed"),
        locked: on("inLockedFolder"),
        partner: v["googlePhotosOrigin"].get("fromPartnerSharing").is_some(),
        people: v["people"].as_array().into_iter().flatten().filter_map(|p| text(&p["name"])).collect::<BTreeSet<_>>().into_iter().take(200).collect(),
    }))
}

/// A photo's JSON alone.
pub fn parse(json: &[u8]) -> Option<Sidecar> {
    match read(json) { Json::Photo(s) => Some(*s), _ => None }
}

/// The zone a photo was taken in, where its file names none: Google's time
/// is the true one, and the camera's clock beside it was this far off.
pub fn zone(taken: i64, file: &Details) -> Option<i16> {
    if file.offset_minutes.is_some() { return file.offset_minutes; }
    let off = file.taken?.checked_sub(taken)?;
    let quarters = (off + 450).div_euclid(900);
    let near = (off - quarters * 900).abs() <= 2 && (-12 * 4..=14 * 4).contains(&quarters);
    near.then_some((quarters * 15) as i16)
}

// ---- names

const SUPPLEMENT: &str = "supplemental-metadata";
const CUT: usize = 46;
const STILL: [&str; 11] = ["heic", "heif", "jpg", "jpeg", "png", "webp", "gif", "dng", "avif", "jxl", "tiff"];
const MOVING: [&str; 4] = ["mp4", "mov", "m4v", "3gp"];
// "-edited" as the languages have it; what is not here is found by its being
// there more than once (`pair`)
const EDITED: [&str; 38] = ["edited", "bearbeitet", "bewerkt", "modifié", "modifie", "modificato", "modificata", "editado", "editada", "ha editado", "editat", "edytowane", "edytowany",
    "redigerad", "redigeret", "redigert", "muokattu", "upraveno", "upravené", "szerkesztve", "szerkesztett", "düzenlendi", "изменено", "отредактировано", "змінено", "відредаговано",
    "редактирано", "επεξεργασμένο", "επεξεργασία", "編集済み", "已编辑", "编辑", "已編輯", "수정됨", "đã chỉnh sửa", "diedit", "แก้ไขแล้ว", "נערך"];

fn split(path: &str) -> (&str, &str) { path.rsplit_once('/').unwrap_or(("", path)) }
fn ext(name: &str) -> (&str, &str) { name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).unwrap_or((name, "")) }
// "x(12)" -> ("x", 12)
fn number(s: &str) -> (&str, Option<u32>) {
    let n = s.strip_suffix(')').and_then(|r| r.rsplit_once('(')).filter(|(b, d)| !b.is_empty() && !d.is_empty() && d.len() <= 6 && d.bytes().all(|c| c.is_ascii_digit()));
    match n { Some((b, d)) => (b, d.parse().ok()), None => (s, None) }
}
/// Its first `n` UTF-16 units, no half of a pair.
fn cut(s: &str, n: usize) -> &str {
    let mut units = 0;
    let end = s.char_indices().find(|(_, c)| { units += c.len_utf16(); units > n }).map_or(s.len(), |(i, _)| i);
    &s[..end]
}
// a sidecar's name without what Google adds to the photo's
fn without_supplement(body: &str) -> Option<&str> {
    let (base, last) = body.rsplit_once('.').filter(|(b, _)| !b.is_empty())?;
    SUPPLEMENT.starts_with(last).then_some(base)
}
fn is_json(name: &str) -> bool { name.len() > 5 && name.is_char_boundary(name.len() - 5) && name[name.len() - 5..].eq_ignore_ascii_case(".json") }
/// A Pixel's moving half: PXL_1.MP beside PXL_1.MP.jpg, "MP~2" once edited
fn pixel_moving(ext: &str) -> bool {
    let e = ext.to_ascii_lowercase();
    e == "mp" || e == "mv" || e.strip_prefix("mp~").is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}
fn is(list: &[&str], ext: &str) -> bool { list.iter().any(|x| ext.eq_ignore_ascii_case(x)) }

/// Which files of an export belong together, by their paths.
#[derive(Debug, Default, PartialEq)]
pub struct Pairs<'a> {
    /// each photo and video with its JSON
    pub sidecar: BTreeMap<&'a str, &'a str>,
    /// a Live or motion photo's video, with its picture
    pub still: BTreeMap<&'a str, &'a str>,
    /// an edited copy, with the JSON of the one it was made from
    pub edited: BTreeSet<&'a str>,
    /// an edited copy, with the photo it was made from
    pub original: BTreeMap<&'a str, &'a str>,
}

// a name without its ending, and the number after it
type Stem<'a> = (&'a str, Option<u32>);

struct Folder<'a> {
    // by (name, number): the name as it is, and without the supplement
    plain: HashMap<(&'a str, Option<u32>), &'a str>,
    bare: HashMap<(&'a str, Option<u32>), &'a str>,
    // by the photo's name without its extension
    stems: HashMap<Stem<'a>, Vec<(&'a str, &'a str)>>,
    media: Vec<&'a str>,
}

/// Each photo and video with its JSON and its moving half, found among these
/// paths; only files of one folder belong together.
pub fn pair(paths: &[String]) -> Pairs<'_> {
    let mut folders: BTreeMap<&str, Folder> = BTreeMap::new();
    for p in paths {
        let (dir, name) = split(p);
        let f = folders.entry(dir).or_insert_with(|| Folder { plain: HashMap::new(), bare: HashMap::new(), stems: HashMap::new(), media: Vec::new() });
        if !is_json(name) { f.media.push(p); continue; }
        let (body, n) = number(&name[..name.len() - 5]);
        f.plain.entry((body, n)).or_insert(p);
        let bare = without_supplement(body).or_else(|| body.strip_suffix('.').filter(|b| !b.is_empty()));
        if let Some(b) = bare { f.bare.entry((b, n)).or_insert(p); }
        let (stem, e) = ext(bare.unwrap_or(body));
        f.stems.entry((stem, n)).or_default().push((e, p));
    }
    // an unknown language's "-edited": the same ending, of copies beside their originals, twice
    let mut endings: HashMap<String, usize> = HashMap::new();
    let ending = |name: &str| -> Option<String> {
        let (stem, _) = number(ext(name).0);
        let (b, r) = stem.rsplit_once('-')?;
        let letters = !r.is_empty() && !b.is_empty() && r.chars().count() <= 24 && !r.chars().any(|c| c.is_ascii_digit());
        letters.then(|| r.to_lowercase())
    };
    for f in folders.values() {
        for p in &f.media {
            let name = split(p).1;
            let Some(r) = ending(name) else { continue };
            let (stem, n) = number(ext(name).0);
            if own(f, name).is_none() && f.stems.contains_key(&(&stem[..stem.len() - r_len(stem)], n)) { *endings.entry(r).or_default() += 1; }
        }
    }
    let mut out = Pairs::default();
    for f in folders.values() {
        // the pictures by their name without extension and number, for the moving halves
        let mut stills: HashMap<(&str, Option<u32>), &str> = HashMap::new();
        for p in &f.media {
            let (stem, e) = ext(split(p).1);
            if is(&STILL, e) { stills.entry(number(stem)).or_insert(p); stills.entry((stem, None)).or_insert(p); }
        }
        let mut later = Vec::new();
        let mut copies: Vec<(&str, Stem, &str)> = Vec::new();
        for p in &f.media {
            let name = split(p).1;
            let (stem, e) = ext(name);
            let mine = own(f, name);
            if let Some(j) = mine { out.sidecar.insert(p, j); }
            if pixel_moving(e) || (mine.is_none() && is(&MOVING, e)) {
                let (base, n) = number(stem);
                let whole = format!("{base}.{e}");
                let still = if pixel_moving(e) { stills.get(&(whole.as_str(), n)).or_else(|| stills.get(&(base, n))) } else { stills.get(&(base, n)).or_else(|| stills.get(&(stem, None))) };
                if let Some(s) = still { later.push((*p, *s, mine.is_none())); continue; }
            }
            if mine.is_some() { continue; }
            let Some(r) = ending(name) else { continue };
            let known = EDITED.iter().any(|k| *k == r || (r.chars().count() >= 3 && k.starts_with(r.as_str())));
            if !known && endings.get(&r).copied().unwrap_or(0) < 2 { continue; }
            let (base, n) = number(stem);
            // (one of a language known here, its details or not)
            if known || f.stems.contains_key(&(&base[..base.len() - r_len(base)], n)) { copies.push((p, (&base[..base.len() - r_len(base)], n), e)); }
            let Some(of) = f.stems.get(&(&base[..base.len() - r_len(base)], n)) else { continue };
            let j = of.iter().find(|(x, _)| x.eq_ignore_ascii_case(e)).or(of.first()).map(|(_, j)| *j);
            if let Some(j) = j { out.sidecar.insert(p, j); out.edited.insert(p); }
        }
        let alone = |p: &str| !out.edited.contains(p) && !later.iter().any(|(v, _, _)| *v == p);
        for (copy, of, e) in copies {
            let mine = out.sidecar.get(copy);
            // by the details they share, or by its name; one of its own kind first
            let like: Vec<&str> = f.media.iter().copied().filter(|m| *m != copy && alone(m))
                .filter(|m| (mine.is_some() && out.sidecar.get(m) == mine) || number(ext(split(m).1).0) == of).collect();
            if let Some(o) = like.iter().find(|m| ext(split(m).1).1.eq_ignore_ascii_case(e)).or(like.first()) { out.original.insert(copy, o); }
        }
        for (video, still, bare) in later {
            if bare { if let Some(j) = out.sidecar.get(still).copied() { out.sidecar.insert(video, j); } }
            out.still.insert(video, still);
        }
    }
    out
}

// the ending's length with its "-", as it is written
fn r_len(stem: &str) -> usize { stem.rsplit_once('-').map_or(0, |(_, r)| r.len() + 1) }

fn own<'a>(f: &Folder<'a>, name: &str) -> Option<&'a str> {
    let (stem, e) = ext(name);
    let (base, n) = number(stem);
    let moved = if e.is_empty() { base.to_string() } else { format!("{base}.{e}") };
    let at = |name: &str, n: Option<u32>| f.plain.get(&(name, n)).or_else(|| f.bare.get(&(name, n))).copied();
    let long = |name: &str, n: Option<u32>| {
        let units = name.encode_utf16().count();
        // one unit less where the cut fell in the middle of a character
        [CUT, CUT - 1].into_iter().filter(|k| units > *k).find_map(|k| f.plain.get(&(cut(name, k), n)).copied())
    };
    at(name, None)
        .or_else(|| n.and_then(|_| at(&moved, n)))
        .or_else(|| long(name, None))
        .or_else(|| n.and_then(|_| long(&moved, n)))
        // "2234089303984509579.supplemental-metadata.json": a title with no extension
        .or_else(|| f.bare.get(&(base, n)).copied())
}

// ---- folders

// "Photos from 2019" as the languages have it: the year as "#"
const YEARS: [&str; 30] = ["photos from #", "fotos von #", "fotos aus #", "photos de #", "photos du #", "fotos de #", "fotos del #", "foto da #", "foto dal #", "foto del #", "foto_s van #", "foto's van #", "foto's uit #", "foto_s uit #",
    "zdjęcia z #", "foton från #", "billeder fra #", "bilder fra #", "bilder från #", "kuvat vuodelta #", "fotky z roku #", "fotografie z roku #", "фото за # год", "фото за #", "фотографии за # год", "# yılından fotoğraflar", "# 年の写真", "# 年的照片", "#년 사진", "תמונות משנת #"];

/// A folder's name with its year taken out, and the year: "photos from #"
pub fn year(folder: &str) -> Option<(String, i32)> {
    let b = folder.as_bytes();
    let mut found = None;
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() { i += 1; continue; }
        let from = i;
        while i < b.len() && b[i].is_ascii_digit() { i += 1; }
        // one number alone, and a year
        if found.is_some() || i - from != 4 { return None; }
        found = Some((from, folder[from..i].parse::<i32>().ok()?));
    }
    let (at, y) = found.filter(|(_, y)| (1800..=2200).contains(y))?;
    Some((format!("{}#{}", &folder[..at], &folder[at + 4..]).to_lowercase(), y))
}
pub fn known_year(pattern: &str) -> bool { YEARS.contains(&pattern) }

/// The folders of an export that are no albums, by what they are called where
/// no photo in them says it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special { Archive, Trash, Locked }
pub fn special(folder: &str) -> Option<Special> {
    // a second one of a name has its number after it
    let f = folder.trim().trim_end_matches(|c: char| c.is_ascii_digit() || "()".contains(c)).trim_end().to_lowercase();
    let is = |l: &[&str]| l.contains(&f.as_str());
    if is(&["trash", "bin", "papierkorb", "corbeille", "papelera", "lixeira", "lixo", "reciclagem", "cestino", "prullenbak", "kosz", "papperskorgen", "papirkurv", "papirkurven", "roskakori", "koš", "корзина", "кошик", "çöp kutusu", "ゴミ箱", "回收站", "垃圾桶", "휴지통", "אשפה", "paperera"]) { return Some(Special::Trash); }
    if is(&["archive", "archiv", "archivo", "arquivo", "archivio", "archief", "archiwum", "arkiv", "arkisto", "архив", "архів", "arşiv", "アーカイブ", "归档", "档案", "封存", "보관함", "ארכיון", "arxiu"]) { return Some(Special::Archive); }
    if is(&["locked folder", "gesperrter ordner", "dossier verrouillé", "carpeta privada", "carpeta bloqueada", "pasta trancada", "pasta com bloqueio", "cartella bloccata", "cartella privata", "vergrendelde map", "folder zablokowany", "låst mapp", "låst mappe", "запертая папка", "личная папка", "kilitli klasör", "ロックされたフォルダ", "已锁定的文件夹", "잠긴 폴더"]) { return Some(Special::Locked); }
    None
}

/// One file of a download in parts: "takeout-20260102T030405Z-001.zip", or
/// "...Z-3-001.zip"; a browser's second copy "...-001 (1).zip" is the same part.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Part {
    /// the export it is of
    pub export: String,
    /// the name without its number, and what follows it
    pub before: String,
    pub number: u32,
    pub after: String,
}
pub fn is_archive(name: &str) -> bool { let n = name.to_lowercase(); [".zip", ".tgz", ".tar.gz"].iter().any(|e| n.ends_with(e)) }
pub fn part(name: &str) -> Option<Part> {
    let at = [".zip", ".tgz", ".tar.gz"].iter().find(|e| name.to_lowercase().ends_with(*e)).map(|e| name.len() - e.len()).filter(|a| name.is_char_boundary(*a))?;
    let (stem, end) = (number(&name[..at]).0.trim_end(), &name[at..]);
    let (before, n) = stem.rsplit_once('-')?;
    if !before.get(..8)?.eq_ignore_ascii_case("takeout-") || n.len() < 3 || n.len() > 6 || !n.bytes().all(|c| c.is_ascii_digit()) { return None; }
    let export = before[8..].split('-').next()?;
    if export.len() != 16 || !export.ends_with(['Z', 'z']) { return None; }
    Some(Part { export: export.to_uppercase(), before: format!("{before}-"), number: n.parse().ok().filter(|n| *n > 0)?, after: end.to_string() })
}
/// The parts that are not among these, by the numbers between: the last ones
/// of an export cannot be known to be missing.
pub fn missing(parts: &[Part]) -> Vec<String> {
    let mut sets: BTreeMap<(&str, &str), BTreeSet<u32>> = BTreeMap::new();
    for p in parts { sets.entry((&p.before, &p.after)).or_default().insert(p.number); }
    let gaps = |((before, after), have): (&(&str, &str), &BTreeSet<u32>)| {
        let last = have.last().copied().unwrap_or(0).min(10_000);
        (1..last).filter(|n| !have.contains(n)).map(|n| format!("{before}{n:03}{after}")).collect::<Vec<_>>()
    };
    sets.iter().flat_map(gaps).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paired(media: &str, json: &str) -> bool {
        let paths = [format!("d/{media}"), format!("d/{json}")];
        pair(&paths).sidecar.contains_key(paths[0].as_str())
    }

    #[test]
    fn sidecars_are_found_under_every_name_takeout_uses() {
        for (media, json) in [
            ("IMG_1.JPG", "IMG_1.JPG.json"),
            ("IMG_3.HEIC", "IMG_3.HEIC.supplemental-metadata.json"),
            ("shot_20231027_123303_Facebook.jpg", "shot_20231027_123303_Facebook.jpg.supplemen.json"),
            ("MVIMG_20200207_134534~2.jpg", "MVIMG_20200207_134534~2.jpg.supplemental-metad.json"),
            // the copy number moves
            ("IMG_2(1).JPG", "IMG_2.JPG(1).json"),
            ("Scan35(1).jpg", "Scan35.jpg.supplemental-metadata(1).json"),
            ("CLIP0001(10).AVI", "CLIP0001.AVI.supplemental-metadata(10).json"),
            ("IMG_2(1).JPG", "IMG_2(1).JPG.supplemental-metadata.json"),
            // cut in the photo's own name, at 46 units: a smiley is two
            ("PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGINA.jpg", "PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGIN.json"),
            ("05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jpg", "05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jp.json"),
            ("a_ceremony_photographed_by_a_friend_xxxxxxx_xym(494).jpg", "a_ceremony_photographed_by_a_friend_xxxxxxx_xy(494).json"),
            ("😀😃😄😁😆😅😂🤣🥲😊😇🙂🙃😉😌😍🥰😘😗😙😚😋😛😝.jpg", "😀😃😄😁😆😅😂🤣🥲😊😇🙂🙃😉😌😍🥰😘😗😙😚😋😛.json"),
            // a title that had no extension
            ("2234089303984509579.jpg", "2234089303984509579.supplemental-metadata.json"),
            // edited copies, in any language, cut short too
            ("IMG_4-edited.jpg", "IMG_4.jpg.json"),
            ("IMG_4-bearbeitet(1).jpg", "IMG_4.HEIC.supplemental-metadata(1).json"),
            ("IMG_4-MODIFIÉ.jpg", "IMG_4.jpg.json"),
            ("IMG_4-編集済み.jpg", "IMG_4.jpg.json"),
            ("IMG_4-edi.jpg", "IMG_4.jpg.json"),
        ] { assert!(paired(media, json), "{media} with {json}"); }
        for (media, json) in [
            ("IMG_2.JPG", "IMG_2.JPG(1).json"),
            ("IMG_2(1).JPG", "IMG_2.JPG.json"),
            ("IMG_2(2).JPG", "IMG_2.JPG(1).json"),
            ("PXL_1.jpg", "PXL_2.jpg.json"),
            ("beach-sunset.jpg", "beach.jpg.json"),
            ("IMG_4-5.jpg", "IMG_4.jpg.json"),
        ] { assert!(!paired(media, json), "{media} without {json}"); }
        // another folder's is not this one's
        assert!(pair(&["a/1.jpg".into(), "b/1.jpg.json".into()]).sidecar.is_empty());
    }

    #[test]
    fn an_edited_copy_has_the_photo_it_was_made_from() {
        let paths: Vec<String> = ["IMG_1.HEIC", "IMG_1.HEIC.json", "IMG_1.MOV", "IMG_1-edited.jpg", "IMG_2.jpg", "IMG_2-bearbeitet.jpg", "IMG_3.jpg", "IMG_3.jpg.json", "IMG_3(1).jpg", "IMG_3.jpg(1).json",
            "IMG_3-edited(1).jpg", "IMG_4-edited.jpg", "self-edited.jpg", "a-trip.jpg", "a.jpg"].iter().map(|n| format!("d/{n}")).collect();
        let p = pair(&paths);
        let of: Vec<(&str, &str)> = p.original.iter().map(|(c, o)| (&c[2..], &o[2..])).collect();
        assert_eq!(of, [("IMG_1-edited.jpg", "IMG_1.HEIC"), ("IMG_2-bearbeitet.jpg", "IMG_2.jpg"), ("IMG_3-edited(1).jpg", "IMG_3(1).jpg")]);
    }

    #[test]
    fn an_unknown_languages_edited_is_known_by_being_there_twice() {
        let of = |n: usize| {
            let paths: Vec<String> = (0..n).flat_map(|i| [format!("d/{i}.jpg"), format!("d/{i}-berubah.jpg"), format!("d/{i}.jpg.json")]).collect();
            pair(&paths).edited.len()
        };
        assert_eq!((of(1), of(2)), (0, 2));
    }

    #[test]
    fn a_moving_half_goes_with_its_picture_and_a_clip_of_its_own_does_not() {
        let paths: Vec<String> = ["IMG_1.HEIC", "IMG_1.MP4", "IMG_1.HEIC.supplemental-metadata.json", "IMG_1(1).HEIC", "IMG_1(1).MP4", "IMG_1.HEIC.supplemental-metadata(1).json",
            "PXL_2.MP.jpg", "PXL_2.MP", "PXL_2.MP.jpg.json", "PXL_3.MP~2.jpg", "PXL_3.MP~2", "DSC_4.JPG", "DSC_4.MOV", "DSC_4.JPG.json", "DSC_4.MOV.json", "IMG_5.MP4"].iter().map(|n| format!("d/{n}")).collect();
        let p = pair(&paths);
        let still: Vec<(&str, &str)> = p.still.iter().map(|(v, s)| (&v[2..], &s[2..])).collect();
        assert_eq!(still, [("IMG_1(1).MP4", "IMG_1(1).HEIC"), ("IMG_1.MP4", "IMG_1.HEIC"), ("PXL_2.MP", "PXL_2.MP.jpg"), ("PXL_3.MP~2", "PXL_3.MP~2.jpg")]);
        assert_eq!(p.sidecar["d/IMG_1(1).MP4"], "d/IMG_1.HEIC.supplemental-metadata(1).json");
        assert_eq!(p.sidecar["d/DSC_4.MOV"], "d/DSC_4.MOV.json");
    }

    #[test]
    fn a_sidecar_gives_what_google_kept() {
        let s = parse(br#"{"title":"IMG_1.JPG","description":"Grandma's 90th","photoTakenTime":{"timestamp":"1688501712","formatted":"x"},
            "geoData":{"latitude":0.0,"longitude":0.0,"altitude":0.0},"geoDataExif":{"latitude":42.36,"longitude":-71.06,"altitude":3.0},"favorited":true,
            "archived":true,"people":[{"name":"Ana"},{"name":" "},{"name":"Ana"}],"googlePhotosOrigin":{"fromPartnerSharing":{}}}"#).unwrap();
        assert_eq!((s.taken, s.lat, s.lon), (Some(1_688_501_712), Some(42.36), Some(-71.06)));
        assert_eq!(s.description.as_deref(), Some("Grandma's 90th"));
        assert_eq!((s.favourite, s.archived, s.trashed, s.partner, s.people), (true, true, false, true, vec!["Ana".to_string()]));
        // before 1970, unknown, and a field of another shape
        assert_eq!(parse(br#"{"photoTakenTime":{"timestamp":"-86400"},"trashed":true,"geoData":7}"#).map(|s| (s.taken, s.trashed, s.lat)), Some((Some(-86_400), true, None)));
        assert_eq!(parse(br#"{"photoTakenTime":{"timestamp":"0"}}"#).unwrap().taken, None);
        assert_eq!(parse(b"not json"), None);
        let album = |j: &[u8]| matches!(read(j), Json::Album { title, .. } if title == "Trip");
        assert!(album(br#"{"title":"Trip","description":"","access":"protected","date":{"timestamp":"1"}}"#) && album(br#"{"albumData":{"title":"Trip"}}"#) && album(br#"{"title":"Trip"}"#));
        assert_eq!(read(br#"{"subscriptions":[]}"#), Json::Other);
    }

    #[test]
    fn the_zone_is_what_the_cameras_clock_was_off_by() {
        let d = |taken, offset_minutes| Details { taken, offset_minutes, ..Details::default() };
        assert_eq!(zone(1_000_000, &d(Some(1_000_000 - 4 * 3600), None)), Some(-240));
        assert_eq!(zone(1_000_000, &d(Some(1_000_001 + 5 * 3600 + 45 * 60), None)), Some(345));
        assert_eq!(zone(1_000_000, &d(Some(1_000_000), None)), Some(0));
        assert_eq!(zone(1_000_000, &d(Some(5), Some(60))), Some(60), "the file's own");
        // a date the person had corrected says nothing of a zone
        assert_eq!(zone(1_000_000, &d(Some(1_000_000 + 1234), None)), None);
        assert_eq!(zone(1_000_000, &d(Some(1_000_000 + 40 * 3600), None)), None);
        assert_eq!(zone(1_000_000, &d(None, None)), None);
        assert_eq!(zone(i64::MIN, &d(Some(i64::MAX), None)), None);
    }

    #[test]
    fn parts_say_which_is_missing() {
        let parts: Vec<Part> = ["takeout-20260102T030405Z-001.zip", "takeout-20260102T030405Z-004.zip", "takeout-20260102T030405Z-001 (1).zip", "Takeout-20260102T030405Z-3-002.tgz"].iter().map(|n| part(n).unwrap()).collect();
        assert_eq!(parts[0], parts[2], "a browser's second copy");
        assert!(parts.iter().all(|p| p.export == "20260102T030405Z"));
        assert_eq!(missing(&parts), ["Takeout-20260102T030405Z-3-001.tgz", "takeout-20260102T030405Z-002.zip", "takeout-20260102T030405Z-003.zip"]);
        for n in ["photos.zip", "takeout.zip", "takeout-001.zip", "takeout-20260102T030405Z.zip", "takeout-20260102T030405Z-001.jpg", "é.zip", "takeout-é-001.zip"] { assert_eq!(part(n), None, "{n}"); }
    }

    #[test]
    fn year_folders_are_known_in_every_language_they_may_be_in() {
        for n in ["Photos from 2019", "Fotos von 2019", "Foto_s van 2019", "2019 年の写真", "2019년 사진"] { assert!(year(n).is_some_and(|(p, y)| known_year(&p) && y == 2019), "{n}"); }
        assert_eq!(year("Trip 2019"), Some(("trip #".into(), 2019)));
        for n in ["Trip", "2019-07-04", "Room 12", "1 and 2019", "20190704", "0000"] { assert_eq!(year(n), None, "{n}"); }
        assert_eq!((special("Papierkorb"), special("Archive"), special("Locked Folder"), special("Trip")), (Some(Special::Trash), Some(Special::Archive), Some(Special::Locked), None));
    }
}
