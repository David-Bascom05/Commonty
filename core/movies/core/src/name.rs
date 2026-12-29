//! What a file's name says it is (movies.md, Names), as the old system's
//! `shelf.js` read it: "Charade (1963).mkv",
//! "Bonanza.S01E04.The.Paiute.War.1080p.mkv", "Show 1x04", and the folders
//! it came in ("Show/Season 2/…").
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parsed {
    pub title: String,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub episode_title: String,
}

impl Parsed {
    pub fn is_episode(&self) -> bool { self.season.is_some() || self.episode.is_some() }
}

struct Res { ext: Regex, ep: Regex, year: Regex, junk: Regex, season_dir: Regex, inner_dir: Regex, season_tail: Regex }

fn res() -> &'static Res {
    static R: OnceLock<Res> = OnceLock::new();
    R.get_or_init(|| {
        const TAGS: &str = "2160p|1080p|720p|480p|blu-?ray|web-?dl|webrip|hdtv|dvdrip|x26[45]|hevc|h\\.?26[45]";
        Res {
            ext: Regex::new(r"(?i)\.[a-z0-9]{2,4}$").expect("ext"),
            ep: Regex::new(r"[Ss](\d{1,2})[ ._-]*[Ee](\d{1,3})|\b(\d{1,2})x(\d{2,3})\b").expect("ep"),
            // the year with the separator before it; what follows it must
            // be another separator or the end
            year: Regex::new(r"[(\[ ._-]((?:19|20)\d{2})(?:[)\] ._-]|$)").expect("year"),
            // a tag ends at a separator too: "_720p_" (\b sees "_" as a letter)
            junk: Regex::new(&format!(r"(?i)[ ._-]({TAGS})(?:[ ._\-)\]]|$)")).expect("junk"),
            season_dir: Regex::new(r"(?i)^(?:season|series|s)[ ._-]*(\d{1,2})$").expect("season"),
            // a folder inside a show's own: "Season 1 1080p", "Disc 2", "Specials"
            inner_dir: Regex::new(r"(?i)^(?:(?:season|series|s|disc|disk|dvd|cd)[ ._-]*\d{1,2}\b.*|specials|extras)$").expect("inner"),
            // what a show's folder says after its name: "Bonanza S01 1080p", "Bonanza - Season 2"
            season_tail: Regex::new(r"(?i)[ ._(\[-]+(?:season|series|s)[ ._-]*\d{1,2}\b.*$").expect("tail"),
        }
    })
}

fn clean(s: &str) -> String {
    let spaced: String = s.chars().map(|c| if c == '.' || c == '_' { ' ' } else { c }).collect();
    let mut out = String::new();
    for w in spaced.split(' ').filter(|w| !w.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.push_str(w);
    }
    out.trim_end_matches([' ', '(', '[', '-']).trim_start_matches([' ', ')', ']', '-']).trim().to_string()
}

/// A file's name, without its folders.
pub fn parse(name: &str) -> Parsed {
    let r = res();
    let base = r.ext.replace(name, "").into_owned();
    let ep = r.ep.captures(&base);
    let year = r.year.captures(&base);
    let junk = r.junk.find(&base);
    let cuts: Vec<usize> = [year.as_ref().and_then(|c| c.get(0)).map(|m| m.start()), ep.as_ref().and_then(|c| c.get(0)).map(|m| m.start()), junk.map(|m| m.start())]
        .into_iter().flatten().filter(|&i| i > 0).collect();
    let head = cuts.iter().min().map_or(base.as_str(), |&i| &base[..i]);
    let mut title = clean(head);
    if title.is_empty() { title = base.clone(); }
    let num = |c: &regex::Captures, a: usize, b: usize| c.get(a).or_else(|| c.get(b)).and_then(|m| m.as_str().parse::<u32>().ok());
    let mut episode_title = String::new();
    if let Some(c) = &ep {
        let whole = c.get(0).expect("match");
        let rest = &base[whole.end()..];
        let stop = r.junk.find(rest).map_or(rest.len(), |m| m.start());
        episode_title = clean(&rest[..stop]);
    }
    Parsed {
        title,
        year: year.and_then(|c| c.get(1)).and_then(|m| m.as_str().parse().ok()),
        season: ep.as_ref().and_then(|c| num(c, 1, 3)),
        episode: ep.as_ref().and_then(|c| num(c, 2, 4)),
        episode_title,
    }
}

/// A season folder's number ("Season 2", "S02", "Series 3").
pub fn season_folder(name: &str) -> Option<u32> {
    res().season_dir.captures(name.trim()).and_then(|c| c[1].parse().ok())
}

/// The show the folders name, nearest last: the first that is no season's or
/// disc's. None where that one only holds films and shows ("Downloads", "TV").
pub(crate) fn show_folder(folders: &[&str]) -> Option<Parsed> {
    const HOLDERS: [&str; 14] = ["downloads", "download", "desktop", "documents", "videos", "video", "movies", "films", "media", "tv", "tv shows", "tv series", "shows", "series"];
    let dir = folders.iter().rev().map(|d| d.trim()).find(|d| !d.is_empty() && !res().inner_dir.is_match(d))?;
    if HOLDERS.contains(&dir.to_lowercase().as_str()) { return None; }
    let mut show = parse(&res().season_tail.replace(dir, ""));
    show.year = parse(dir).year;
    (!show.title.is_empty()).then_some(show)
}

// the season and episode are the first thing the name says: "S01E01 Pilot.mkv"
fn names_no_show(name: &str) -> bool { is_mark(&res().ext.replace(name, "")) }

/// A title that is an episode's mark and no show's name ("S01E01 Pilot"), as an
/// episode was given that came in when its folder was not asked for the show.
pub fn is_mark(title: &str) -> bool { res().ep.find(title).is_some_and(|m| clean(&title[..m.start()]).is_empty()) }

/// A file with the folders it came in, nearest last ("Shows/Bonanza/Season 1"):
/// a season folder gives the season, and its parent (or the file's own
/// folder, for an episode) the show when the name has none.
pub fn parse_in(folders: &[&str], name: &str) -> Parsed {
    let mut p = parse(name);
    let season = folders.iter().rev().find(|d| !d.is_empty()).and_then(|d| season_folder(d));
    if p.season.is_none() && season.is_some() {
        p.season = season;
        // an episode number alone: "04 - The Paiute War.mkv", "E04.mkv"
        if p.episode.is_none() {
            p.episode = lead_number(name);
            if p.episode.is_some() {
                p.episode_title = clean(r_strip_number(&res().ext.replace(name, "")));
            }
        }
    }
    if p.is_episode() {
        if let Some(s) = show_folder(folders) {
            // the folder names the show; the file's own words before the
            // mark are often a shortened or dotted copy of it, or none
            if season.is_some() || names_no_show(name) || same(&p.title, &s.title) {
                p.title = s.title;
                if p.year.is_none() { p.year = s.year; }
            }
        }
        p.season.get_or_insert(1);
    }
    p
}

fn lead_number(name: &str) -> Option<u32> {
    let t = name.trim_start_matches(['E', 'e']);
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 3 { return None; }
    digits.parse().ok()
}

fn r_strip_number(base: &str) -> &str {
    base.trim_start_matches(['E', 'e']).trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches([' ', '-', '.', '_'])
}

/// Two titles the same but for case, punctuation and spacing.
pub fn same(a: &str, b: &str) -> bool { key(a) == key(b) }

/// A title folded for matching: lower case letters and digits, one space
/// between words, "the" and "a" at the start dropped.
pub fn key(t: &str) -> String {
    let words: Vec<String> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let skip = usize::from(words.len() > 1 && matches!(words[0].as_str(), "the" | "a" | "an"));
    words[skip..].join(" ")
}
