//! What a search of the films and shows finds
use crate::library::{Kind, Library, Title};
use std::collections::BTreeSet;

/// The most one search answers
pub const MOST: usize = 50;

// letters with marks, typed without them ("Amelie" finds "Amélie")
const PLAIN: [(&str, &str); 18] = [
    ("a", "àáâãäåāăą"), ("ae", "æ"), ("c", "çćč"), ("d", "ďđð"), ("e", "èéêëēėęě"), ("g", "ğ"), ("i", "ìíîïīįı"), ("l", "łľ"), ("n", "ñńň"),
    ("o", "òóôõöøōő"), ("oe", "œ"), ("r", "ř"), ("s", "śšşș"), ("ss", "ß"), ("t", "ťţț"), ("u", "ùúûüūůűų"), ("y", "ýÿ"), ("z", "źżž"),
];

// lower case words without marks, one space between them; an apostrophe is nothing
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' | '\'' | '\u{2019}' => {}
            c if c.is_alphanumeric() => match PLAIN.iter().find(|(_, marked)| marked.contains(c)) {
                Some((plain, _)) => out.push_str(plain),
                None => out.push(c),
            },
            _ => if !out.is_empty() && !out.ends_with(' ') { out.push(' ') },
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// A title found, and the episode where it was found by one's name
#[derive(Debug, PartialEq, Eq)]
pub struct Hit<'a> {
    pub title: &'a Title,
    pub video: Option<&'a str>,
}

/// The films and shows every word of `query` is in: in a name of theirs or its
/// year, else a show in one episode's name. `names`: a title as it is shown,
/// with its year; `episode`: an episode's name. Those whose name begins with
/// what was typed first, then those a word of which does
pub fn find<'a>(lib: &'a Library, query: &str, names: impl Fn(&Title) -> (String, Option<u32>), episode: impl Fn(&str) -> String) -> Vec<Hit<'a>> {
    let query = fold(query);
    let words: BTreeSet<&str> = query.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() { return vec![]; }
    let has = |text: &str| words.iter().all(|w| text.contains(w));
    let mut out: Vec<(u8, String, Hit)> = Vec::new();
    for t in lib.titles() {
        let (name, year) = names(t);
        let name = fold(&name);
        let all = format!("{name} {} {}", fold(&t.name), year.map_or(String::new(), |y| y.to_string()));
        if has(&all) {
            let rank = if name.starts_with(&query) { 0 } else { u8::from(!format!(" {name}").contains(&format!(" {query}"))) + 1 };
            out.push((rank, name, Hit { title: t, video: None }));
        } else if t.kind == Kind::Show {
            if let Some(v) = lib.episodes(&t.id).into_iter().find(|v| has(&fold(&episode(&v.id)))) {
                out.push((3, name, Hit { title: t, video: Some(&v.id) }));
            }
        }
    }
    out.sort_by(|a, b| (a.0, &a.1, &a.2.title.id).cmp(&(b.0, &b.1, &b.2.title.id)));
    out.into_iter().take(MOST).map(|h| h.2).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn put<T: serde::de::DeserializeOwned>(v: Value) -> T { serde_json::from_value(v).unwrap() }

    #[test]
    fn films_shows_and_episodes_are_found_as_they_are_typed() {
        let mut lib = Library::default();
        let kind = |k: Kind| serde_json::to_value(k).unwrap();
        for (id, k, name, year, trashed) in [("a", Kind::Film, "Le Fabuleux Destin d'Amélie", Some(2001), None), ("b", Kind::Film, "The Blue Harbour", Some(2020), None),
            ("c", Kind::Film, "Harbour Lights", Some(2019), None), ("d", Kind::Show, "Night Watch", None, None), ("e", Kind::Film, "Harbour Gone", None, Some(9)), ("f", Kind::Film, "千と千尋の神隠し", None, None)] {
            lib.titles.insert(id.into(), put(json!({ "id": id, "kind": kind(k), "name": name, "year": year, "added": 1, "trashed": trashed })));
        }
        for (id, n, name) in [("v1", 1, "Night.Watch.S01E01.The.Pier.mkv"), ("v2", 2, "Night.Watch.S01E02.Harbour.Fog.mkv")] {
            lib.videos.insert(id.into(), put(json!({ "id": id, "content": id, "name": name, "size": 5, "container": "mkv", "parsed": serde_json::to_value(crate::name::parse(name)).unwrap(),
                "title": "d", "season": 1, "episode": n, "added": 1 })));
        }
        let found = |q: &str| find(&lib, q, |t| (if t.id == "a" { "Amélie".into() } else { t.name.clone() }, t.year), |v| lib.videos[v].parsed.episode_title.clone())
            .into_iter().map(|h| (h.title.id.clone(), h.video.map(str::to_string))).collect::<Vec<_>>();
        let film = |id: &str| (id.to_string(), None);
        // begun with it, then a word of it, then an episode; none that is in Trash
        assert_eq!(found("harbour"), [film("c"), film("b"), ("d".into(), Some("v2".into()))]);
        assert_eq!(found("AMELIE"), [film("a")]);
        assert_eq!(found("destin damélie"), [film("a")], "also by the name it came in with");
        assert_eq!(found("harbour 2020"), [film("b")]);
        assert_eq!(found("night"), [film("d")], "a show once, whatever its episodes are called");
        assert_eq!(found("千尋"), [film("f")]);
        assert_eq!((found("  ' "), found("harbour nobody")), (vec![], vec![]));
    }
}
