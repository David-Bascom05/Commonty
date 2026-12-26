//! The line of a text a search is after
use crate::{CELLS, PART, ROW};

/// What a person typed: every word of it is to be there, in any order,
/// large or small letters alike
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    words: Vec<Vec<String>>,
}

impl Query {
    pub fn of(typed: &str) -> Query {
        let words = typed.split_whitespace().map(|w| {
            let w = w.to_lowercase();
            // a number as sheets hold it, without the commas between thousands
            let bare = w.replace(',', "");
            let is_number = bare != w && bare.starts_with(|c: char| c.is_ascii_digit()) && bare.parse::<f64>().is_ok();
            if is_number { vec![w, bare] } else { vec![w] }
        });
        Query { words: words.take(32).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Those of its words that `text`, in small letters, does not say
    pub fn without(&self, text: &str) -> Query {
        Query { words: self.words.iter().filter(|w| !w.iter().any(|w| text.contains(w))).cloned().collect() }
    }

    fn said(&self, line: &str) -> usize {
        self.words.iter().filter(|w| w.iter().any(|w| line.contains(w))).count()
    }

    /// Whether everything `other` finds, this finds too: it is `other` as it
    /// was a few letters earlier
    pub fn widens(&self, other: &Query) -> bool {
        self.words.iter().all(|w| w.len() == 1 && other.words.iter().any(|o| o.iter().all(|o| o.contains(&w[0]))))
    }
}

/// Where a search found its words
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// a piece of the line, around the first of the words
    pub line: String,
    /// its number in the text; of a page, a sheet or a document nothing says it
    pub number: u32,
    pub page: Option<u32>,
    pub sheet: Option<String>,
    pub row: Option<u32>,
}

/// characters of a line shown
const SHOWN: usize = 160;
const BEFORE: usize = 40;

/// The line with the most of `all`'s words, the first of those, when the text
/// says every word of `needed` (those the file's name does not say)
pub fn find(text: &str, needed: &Query, all: &Query) -> Option<Found> {
    let small = text.to_lowercase();
    // most files are done with here; a row's number is no word of the file, so
    // the lines have the last say
    if needed.said(&small) < needed.words.len() {
        return None;
    }
    let mut seen = vec![false; needed.words.len()];
    let (mut best, mut most) = (None, 0);
    let mut now = Found::default();
    for (n, line) in text.split('\n').enumerate() {
        if let Some(part) = line.strip_prefix(PART) {
            (now.page, now.sheet) = match part.strip_prefix('p') {
                Some(p) => (p.parse().ok(), None),
                None => (None, Some(part.get(1..).unwrap_or_default().to_string())),
            };
            continue;
        }
        let (row, words) = match line.strip_prefix(ROW).and_then(|l| l.split_once(CELLS)) {
            Some((row, cells)) => (row.parse().ok(), cells),
            None => (None, line),
        };
        let low = words.to_lowercase();
        let said = all.said(&low);
        if said == 0 {
            continue;
        }
        for (s, w) in seen.iter_mut().zip(&needed.words) {
            *s = *s || w.iter().any(|w| low.contains(w));
        }
        if said > most {
            most = said;
            best = Some((words, Found { row, number: n as u32 + 1, ..now.clone() }));
        }
        if most == all.words.len() {
            seen.fill(true);
            break;
        }
    }
    if !seen.iter().all(|s| *s) {
        return None;
    }
    let (words, at) = best?;
    Some(Found { line: around(words, all), ..at })
}

fn around(line: &str, all: &Query) -> String {
    let line: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = line.chars().collect();
    // letter by letter: a small letter may be longer than its large one
    let small: Vec<String> = chars.iter().map(|c| c.to_lowercase().collect()).collect();
    let starts = |at: usize, w: &str| {
        let mut rest = w;
        for s in &small[at..] {
            match rest.strip_prefix(s.as_str()) {
                Some("") => return true,
                Some(r) => rest = r,
                None => return s.starts_with(rest),
            }
        }
        rest.is_empty()
    };
    let first = (0..chars.len()).find(|at| all.words.iter().flatten().any(|w| starts(*at, w))).unwrap_or(0);
    let mut from = first.saturating_sub(BEFORE);
    if chars.len() <= SHOWN {
        from = 0;
    } else if from > 0 {
        // from the beginning of a word
        from = (from..first).find(|i| chars[*i] == ' ').map_or(from, |i| i + 1);
    }
    let to = (from + SHOWN).min(chars.len());
    format!("{}{}{}", if from > 0 { "…" } else { "" }, chars[from..to].iter().collect::<String>().trim_end(), if to < chars.len() { "…" } else { "" })
}
