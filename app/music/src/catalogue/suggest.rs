//! Suggestions while typing, from what is on this device alone: names of the
//! person's songs, albums, artists and playlists, what they searched and
//! played, and what the catalogues answered before. No I/O. A name matches
//! when every word typed begins one of its words, or nearly does.
use commonty_music_core::text::plain;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const MOST_WORDS: usize = 8;
const MOST_LETTERS: usize = 24;
/// Most of one kind among the suggestions, so an artist is not lost under their songs.
const MOST_OF_KIND: usize = 4;

/// A name to suggest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Name {
    /// song, album, artist, playlist, search or station
    pub kind: &'static str,
    /// the catalogue it is from; empty for the person's own
    pub source: String,
    pub id: String,
    pub text: String,
    pub by: String,
    /// its cover, as the window asks for one
    pub art: Option<String>,
    /// how near to the person it is: added to how well it matches
    pub weight: u32,
}

/// The names, and each different word in them once: a letter typed is held
/// against the words, not against every name.
pub(crate) struct Index { names: Vec<Indexed>, words: Vec<Vec<char>> }
/// A name, its plain form, its words (by their place in `Index::words`) and how many of them are its own, the rest of who made it.
struct Indexed { name: Name, text: String, words: Vec<u32>, own: usize }

fn words(s: &str) -> Vec<Vec<char>> { s.split(' ').filter(|w| !w.is_empty()).map(|w| w.chars().take(MOST_LETTERS).collect()).collect() }

/// How many letters may be wrong in a word this long.
fn slack(letters: usize) -> usize { match letters { 0..=3 => 0, 4..=6 => 1, _ => 2 } }

/// The fewest changes (a letter wrong, left out, added, or two swapped) that
/// make `typed` the beginning of `word`; none past `most`.
fn near(typed: &[char], word: &[char], most: usize) -> Option<usize> {
    if most == 0 || word.len() + most < typed.len() { return None; }
    let word = &word[..word.len().min(typed.len() + most)];
    let (mut before, mut last, mut row) = (Vec::new(), (0..=word.len()).collect::<Vec<usize>>(), Vec::new());
    for (i, a) in typed.iter().enumerate() {
        row.clear();
        row.push(i + 1);
        for (j, b) in word.iter().enumerate() {
            let mut d = (last[j] + usize::from(a != b)).min(last[j + 1] + 1).min(row[j] + 1);
            if i > 0 && j > 0 && *a == word[j - 1] && typed[i - 1] == *b { d = d.min(before[j - 1] + 1); }
            row.push(d);
        }
        if row.iter().min().is_some_and(|m| *m > most) { return None; }
        std::mem::swap(&mut before, &mut last);
        std::mem::swap(&mut last, &mut row);
    }
    last.iter().min().copied().filter(|d| *d <= most)
}

// how well one typed word matches one word: 0 when it does not
fn word_score(t: &[char], w: &[char]) -> u32 {
    if w == t { 100 } else if w.starts_with(t) { 80 } else { near(t, w, slack(t.len())).map_or(0, |d| 50 - 10 * d as u32) }
}
// how well a name matches: none unless every typed word has its place in it.
// `of(typed, n)` is how well the typed word matches the name's nth
fn score(typed: usize, whole: &str, text: &str, words: usize, own: usize, of: impl Fn(usize, usize) -> u32) -> Option<u32> {
    let mut sum = 0;
    for t in 0..typed {
        // a word of who made it counts a little less than one of the name
        let best = (0..words).map(|i| if i < own { of(t, i) } else { of(t, i).saturating_sub(10) }).max().filter(|s| *s > 0)?;
        sum += best;
    }
    Some(sum / typed as u32 + if text == whole { 40 } else if text.starts_with(whole) { 20 } else { 0 })
}

/// How well `words` match one name, for putting a catalogue's results in order.
pub(crate) fn fits(typed: &str, text: &str, by: &str) -> u32 {
    let (whole, text) = (plain(typed), plain(text));
    let mut w = words(&text);
    let own = w.len();
    w.extend(words(&plain(by)));
    let t = words(&whole);
    if t.is_empty() { return 0; }
    score(t.len(), &whole, &text, w.len(), own, |a, b| word_score(&t[a], &w[b])).unwrap_or(0)
}

impl Index {
    pub fn new(names: impl IntoIterator<Item = Name>) -> Index {
        let (mut places, mut all) = (HashMap::new(), Vec::new());
        let names = names.into_iter().map(|name| {
            let text = plain(&name.text);
            let mut w = words(&text);
            let own = w.len();
            w.extend(words(&plain(&name.by)));
            let words = w.into_iter().map(|w| *places.entry(w).or_insert_with_key(|w| { all.push(w.clone()); (all.len() - 1) as u32 })).collect();
            Indexed { name, text, words, own }
        }).filter(|n| !n.text.is_empty()).collect();
        Index { names, words: all }
    }

    /// The best `most` names for what is typed, the best first.
    pub fn find(&self, typed: &str, most: usize) -> Vec<&Name> {
        let whole = plain(typed);
        let mut t = words(&whole);
        t.truncate(MOST_WORDS);
        if t.is_empty() { return Vec::new(); }
        let scores: Vec<Vec<u32>> = t.iter().map(|t| self.words.iter().map(|w| word_score(t, w)).collect()).collect();
        let mut hits: Vec<(u32, &Name, &str)> = self.names.iter().filter_map(|n| {
            Some((score(t.len(), &whole, &n.text, n.words.len(), n.own, |a, b| scores[a][n.words[b] as usize])? + n.name.weight, &n.name, n.text.as_str()))
        }).collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.len().cmp(&b.2.len())).then_with(|| a.2.cmp(b.2)));
        let (mut seen, mut of) = (HashSet::new(), HashMap::new());
        hits.into_iter().filter(|(_, n, text)| {
            // one line for one name: a song in two playlists' worth of copies, or searched and owned
            if !seen.insert((n.kind, *text, plain(&n.by))) { return false; }
            let k = of.entry(n.kind).or_insert(0usize);
            *k += 1;
            *k <= MOST_OF_KIND
        }).take(most).map(|(_, n, _)| n).collect()
    }
}

pub(crate) fn name_json(n: &Name) -> Value { json!({ "kind": n.kind, "source": n.source, "id": n.id, "title": n.text, "by": n.by, "art": n.art }) }

#[cfg(test)]
mod tests {
    use super::*;

    fn name(kind: &'static str, text: &str, by: &str, weight: u32) -> Name {
        Name { kind, source: String::new(), id: text.into(), text: text.into(), by: by.into(), art: None, weight }
    }
    fn index() -> Index {
        Index::new([
            name("artist", "Ludwig van Beethoven", "", 13), name("song", "Moonlight Sonata", "Ludwig van Beethoven", 10),
            name("song", "Night Ferry", "The Low Tide Choir", 10), name("album", "Small Hours", "Theo Brandt Trio", 10),
            name("artist", "Björk", "", 13), name("song", "Beat It Down", "Anna", 10), name("playlist", "Sunday morning", "", 30), name("song", "夜の歌", "", 10),
        ])
    }
    fn top(i: &Index, typed: &str) -> String { i.find(typed, 8).first().map(|n| n.text.clone()).unwrap_or_default() }

    #[test]
    fn the_first_letters_a_wrong_letter_and_an_accent_find_the_name() {
        let i = index();
        for (typed, is) in [
            ("bee", "Ludwig van Beethoven"), ("beethoven", "Ludwig van Beethoven"), ("bethoven", "Ludwig van Beethoven"), ("beehtoven", "Ludwig van Beethoven"),
            ("betho", "Ludwig van Beethoven"), ("moonlite", "Moonlight Sonata"), ("ferry nig", "Night Ferry"), ("low tide ferry", "Night Ferry"),
            ("bjork", "Björk"), ("sun", "Sunday morning"), ("theo", "Small Hours"), ("夜", "夜の歌"),
        ] { assert_eq!(top(&i, typed), is, "{typed}"); }
        for typed in ["", "  ", "!?", "xqz", "bxt", "night zebra"] { assert!(i.find(typed, 8).is_empty(), "{typed}"); }
        // what matches exactly comes before what nearly does
        assert_eq!(top(&i, "beat"), "Beat It Down");
    }

    #[test]
    fn one_name_is_suggested_once_and_no_kind_crowds_out_the_others() {
        let mut names: Vec<Name> = (0..20).map(|n| name("song", &format!("Symphony {n}"), "Anna", 30)).collect();
        names.extend([name("song", "Symphony 1", "Anna", 5), name("artist", "Symphony Hall", "", 0)]);
        let i = Index::new(names);
        let got = i.find("symph", 8);
        assert_eq!(got.iter().filter(|n| n.kind == "song").count(), 4);
        assert!(got.iter().any(|n| n.kind == "artist"));
        let one = i.find("symphony 1", 8);
        assert_eq!(one.iter().filter(|n| n.text == "Symphony 1").count(), 1);
    }

    #[test]
    fn a_long_paste_is_cut_and_answered() {
        let i = index();
        assert!(i.find(&"beethoven ".repeat(10_000), 8).len() <= 8);
        assert!(i.find(&"b".repeat(100_000), 8).is_empty());
    }

    // 50,000 songs and a wrong letter. The bound is loose for a slow test machine; the number itself is in the design doc
    #[test]
    fn a_large_library_is_searched_between_two_letters() {
        let i = Index::new((0..50_000).map(|n| name("song", &format!("Harbour Lights number {n}"), &format!("The Low Tide Choir {}", n % 900), 10)));
        let t = std::time::Instant::now();
        assert!(!i.find("harbuor light", 8).is_empty());
        let took = t.elapsed();
        eprintln!("50,000 names in {took:?}");
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    }
}
