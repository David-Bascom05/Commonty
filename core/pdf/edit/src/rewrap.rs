//! A paragraph's words changed: its lines are broken anew at the width they had. Which lines are one paragraph is
//! told by how they stand, as a PDF does not say. Every letter that stays is still written by the instruction that
//! wrote it, so it keeps its font and colour wherever it goes.
use crate::marks::Bounds;
use crate::retype::{band, both, boxed, coded, straight, Lettered, Letter, Lines, Plan, Put};
use crate::Refused;
use commonty_pdf::font::Font;
use commonty_pdf::{Name, Page};
use std::ops::Range;

// words of one paragraph
const MOST_WORDS: usize = 1500;

// how a paragraph stands: along and across the way it is written
struct Stand {
    left: f64,
    right: f64,
    leading: f64,
    // its lines but the last end at the same place
    even: bool,
}

fn start(r: &Lines, l: &Range<usize>) -> f64 {
    r.letters[l.clone()].iter().find(|l| !l.text.trim().is_empty()).map_or(0.0, |l| l.from)
}
fn end(r: &Lines, l: &Range<usize>) -> f64 {
    r.letters[l.clone()].iter().filter(|l| !l.text.trim().is_empty()).map(|l| l.to).fold(f64::MIN, f64::max)
}
fn size(r: &Lines, l: &Range<usize>) -> f64 {
    r.letters[l.clone()].iter().map(|l| l.size).fold(0.0, f64::max)
}

/// The lines, those of one paragraph together, in the order the page writes them
pub(crate) fn pieces(r: &Lines) -> Vec<Vec<Range<usize>>> {
    let mut out: Vec<Vec<Range<usize>>> = vec![];
    let mut i = 0;
    while i < r.lines.len() {
        // as many as stand under one another, as far apart, and from the second on begin at the same place
        let mut to = i + 1;
        let first = &r.lines[i];
        while let (Some(a), Some(b)) = (r.lines.get(to - 1), r.lines.get(to)) {
            let (la, lb, s) = (&r.letters[a.start], &r.letters[b.start], size(r, first));
            let gap = la.down - lb.down;
            let begin = start(r, b) - start(r, a);
            let fits = b.start == a.end && (la.way.0 - lb.way.0).abs() + (la.way.1 - lb.way.1).abs() < 1e-3
                && (size(r, b) - s).abs() < 0.05 * s
                && (0.8 * s..2.2 * s).contains(&gap)
                && (to == i + 1 || (gap - (r.letters[first.start].down - r.letters[r.lines[i + 1].start].down)).abs() < 0.1 * s)
                && if to == i + 1 { begin.abs() < 5.0 * s } else { begin.abs() < 0.15 * s };
            if !fits {
                break;
            }
            to += 1;
        }
        // a line that had room for the next one's first word is the end of a paragraph
        let right = r.lines[i..to].iter().map(|l| end(r, l)).fold(f64::MIN, f64::max);
        let left = start(r, &r.lines[(i + 1).min(to - 1)]);
        let full = r.lines[i..to].iter().filter(|l| end(r, l) > right - 0.12 * (right - left)).count();
        let mut part = vec![first.clone()];
        for l in &r.lines[i + 1..to] {
            let word = r.letters[l.clone()].iter().skip_while(|l| l.text.trim().is_empty()).take_while(|l| !l.text.trim().is_empty()).map(|l| l.to).last().unwrap_or(0.0) - start(r, l);
            let was = part.last().cloned().unwrap_or(0..0);
            if end(r, &was) + 0.2 * size(r, &was) + word < right - 0.01 * (right - start(r, l)) {
                break;
            }
            // short lines under one another, as of an address or a list: only words that go on make them one
            let long = r.letters[was].len();
            let small = r.letters[l.clone()].iter().flat_map(|l| l.text.chars()).find(|c| !c.is_whitespace()).is_some_and(char::is_lowercase);
            if !(small || long >= 40 || long >= 25 && full > 1) {
                break;
            }
            part.push(l.clone());
        }
        i += part.len();
        out.push(part);
    }
    out
}

// where the lines but the last end, if all end there, and how many they are
fn edge(r: &Lines, of: &[Range<usize>]) -> Option<(f64, usize)> {
    let right = of.iter().map(|l| end(r, l)).fold(f64::MIN, f64::max);
    let full = &of[..of.len() - 1];
    full.iter().all(|l| right - end(r, l) < 0.05 * size(r, l)).then_some((right, full.len()))
}

fn stand(r: &Lines, all: &[Vec<Range<usize>>], of: &[Range<usize>]) -> Stand {
    let right = of.iter().map(|l| end(r, l)).fold(f64::MIN, f64::max);
    // of two lines one alone says nothing: others of the page do, that end where it does
    let even = edge(r, of).is_some_and(|(e, n)| n > 1 || all.iter().filter_map(|o| edge(r, o)).any(|(o, n)| n > 1 && (o - e).abs() < 0.05 * size(r, &of[0])));
    Stand {
        left: start(r, of.get(1).unwrap_or(&of[0])),
        right,
        leading: (r.letters[of[0].start].down - r.letters[of[of.len() - 1].start].down) / (of.len() - 1).max(1) as f64,
        even,
    }
}

/// What the lines say as one: a space where one ends, but after a hyphen
pub(crate) fn said(r: &Lines, of: &[Range<usize>]) -> String {
    words(r, of).iter().enumerate().map(|(i, w)| format!("{}{}", if w.apart && i > 0 { " " } else { "" }, w.text)).collect()
}

// what no line breaks within: a word, or a part of one up to its hyphen
struct Word {
    text: String,
    // whether a space is before it
    apart: bool,
    // its letters, and which line they were on
    letters: Vec<usize>,
    line: usize,
}

// where a word may be broken: after a hyphen between two letters
fn hyphen(before: Option<char>, c: char, after: Option<char>) -> bool {
    c == '-' && before.is_some_and(char::is_alphanumeric) && after.is_none_or(char::is_alphanumeric)
}

fn words(r: &Lines, of: &[Range<usize>]) -> Vec<Word> {
    let mut out: Vec<Word> = vec![];
    for (line, l) in of.iter().enumerate() {
        let mut open = false;
        // a line's start is a word's, but where the one before ended with a hyphen
        let mut apart = !out.last().is_some_and(|w| { let mut c = w.text.chars().rev(); c.next() == Some('-') && c.next().is_some_and(char::is_alphanumeric) });
        for i in l.clone() {
            let t = &r.letters[i].text;
            if t.trim().is_empty() {
                (open, apart) = (false, true);
                continue;
            }
            if !open {
                out.push(Word { text: String::new(), apart, letters: vec![], line });
                (open, apart) = (true, false);
            }
            let Some(w) = out.last_mut() else { continue };
            let before = w.text.chars().last();
            w.text.push_str(t);
            w.letters.push(i);
            let after = r.letters[..l.end].get(i + 1).and_then(|l| l.text.chars().next());
            open = !(t == "-" && hyphen(before, '-', after));
        }
    }
    out
}

// new text the same way: each part, and whether a space is before it
fn split(new: &str) -> Vec<(String, bool)> {
    let mut out = vec![];
    for w in new.split_whitespace() {
        let c: Vec<char> = w.chars().collect();
        let (mut part, mut apart) = (String::new(), true);
        for i in 0..c.len() {
            part.push(c[i]);
            if i + 1 < c.len() && hyphen(i.checked_sub(1).map(|i| c[i]), c[i], c.get(i + 1).copied()) {
                out.push((std::mem::take(&mut part), apart));
                apart = false;
            }
        }
        out.push((part, apart));
    }
    out
}

// which old word each new one is, the most of them in order
fn kept(old: &[Word], new: &[(String, bool)]) -> Vec<Option<usize>> {
    let same = |a: usize, b: usize| old[a].text == new[b].0;
    let mut p = 0;
    while p < old.len().min(new.len()) && same(p, p) {
        p += 1;
    }
    let mut q = 0;
    while q < old.len().min(new.len()) - p && same(old.len() - 1 - q, new.len() - 1 - q) {
        q += 1;
    }
    let (n, m) = (old.len() - p - q, new.len() - p - q);
    // the longest run of the same in what is between
    let mut long = vec![vec![0u16; m + 1]; n + 1];
    for a in (0..n).rev() {
        for b in (0..m).rev() {
            long[a][b] = if same(p + a, p + b) { long[a + 1][b + 1] + 1 } else { long[a + 1][b].max(long[a][b + 1]) };
        }
    }
    let mut out: Vec<Option<usize>> = (0..p).map(Some).collect();
    let mut a = 0;
    for b in 0..m {
        while a < n && !same(p + a, p + b) && long[a + 1][b] >= long[a][b + 1] {
            a += 1;
        }
        let is = a < n && same(p + a, p + b);
        out.push(is.then_some(p + a));
        a += usize::from(is);
    }
    out.extend((0..q).map(|i| Some(old.len() - q + i)));
    out
}

// a run of letters of a new word: some that were there, or some that are new
enum Run {
    Old(Vec<usize>),
    New { by: usize, before: usize, font: Option<Name>, words: Vec<(Vec<u8>, f64)> },
}

struct Set {
    runs: Vec<(Run, f64)>,
    // how wide it is, and how far its pen goes, which is what a letter after it stands by
    ink: f64,
    goes: f64,
    apart: bool,
    // the old word it is, if it is one
    was: Option<usize>,
    // the operation and the place among the letters that a space before it goes by
    by: usize,
    before: usize,
}

type Other<'a> = &'a dyn Fn(&Font) -> (&'static str, Name, Lettered);

struct Setter<'a> {
    r: &'a Lines,
    other: Other<'a>,
}

impl Setter<'_> {
    fn pen(&self, i: usize) -> f64 {
        let l = &self.r.letters[i];
        l.show.map_or(l.to, |s| l.from + l.goes * self.r.shows[s].unit)
    }

    // letters that were there, as far from one another as they were
    fn old(&self, letters: &[usize]) -> (f64, f64) {
        let (Some(a), Some(b)) = (letters.first(), letters.last()) else { return (0.0, 0.0) };
        let from = self.r.letters[*a].from;
        (self.r.letters[*b].to - from, self.pen(*b) - from)
    }

    fn typed(&self, by: usize, before: usize, text: &str, to: &mut Plan) -> Result<(Run, f64), char> {
        let s = &self.r.shows[by];
        let (words, font) = match coded(s, &s.font.1, text) {
            Ok(w) => (w, None),
            Err(_) => {
                let (base, key, letters) = (self.other)(&s.font.1.font);
                (coded(s, &letters, text)?, Some(to.fonts.entry(base).or_insert(key).clone()))
            }
        };
        let wide = words.iter().map(|w| w.1).sum::<f64>() * s.unit;
        Ok((Run::New { by, before, font, words }, wide))
    }

    // `text` where `old` was, if anything: its letters at either end that are the same stay
    fn word(&self, text: &str, apart: bool, old: Option<&Word>, by: usize, before: usize, to: &mut Plan) -> Result<Set, Refused> {
        let none = vec![];
        let had = old.map_or(&none, |w| &w.letters);
        let at = |i: usize| self.r.letters[had[i]].text.as_str();
        let (mut p, mut from) = (0, 0);
        while p < had.len() && text[from..].starts_with(at(p)) {
            from += at(p).len();
            p += 1;
        }
        let (mut q, mut till) = (had.len(), text.len());
        while q > p && text[from..till].ends_with(at(q - 1)) {
            till -= at(q - 1).len();
            q -= 1;
        }
        let show = |i: usize| self.r.letters[had[i]].show;
        let style = |i: usize| (i < had.len()).then(|| show(i)).flatten().unwrap_or(by);
        let mut runs = vec![];
        if from < till {
            let (by, before) = (style(if p > 0 && p == q { p - 1 } else { p }), if p > 0 { had[p - 1] + 1 } else { had.first().copied().unwrap_or(before) });
            let own = coded(&self.r.shows[by], &self.r.shows[by].font.1, &text[from..till]).is_ok();
            if own {
                runs.push(Run::Old(had[..p].to_vec()));
                runs.push(self.typed(by, before, &text[from..till], to).map_err(Refused::Letter)?.0);
                runs.push(Run::Old(had[q..].to_vec()));
            } else {
                // the whole word in the other font, not a letter in the middle of one
                runs.push(self.typed(style(0), had.first().copied().unwrap_or(before), text, to).map_err(Refused::Letter)?.0);
            }
        } else {
            runs.extend([Run::Old(had[..p].to_vec()), Run::Old(had[q..].to_vec())]);
        }
        let (mut x, mut ink) = (0.0, 0.0);
        let mut placed = vec![];
        for run in runs {
            let (wide, goes) = match &run {
                Run::Old(l) => self.old(l),
                Run::New { by, words, .. } => { let w = words.iter().map(|w| w.1).sum::<f64>() * self.r.shows[*by].unit; (w, w) }
            };
            if matches!(&run, Run::Old(l) if l.is_empty()) {
                continue;
            }
            placed.push((run, x));
            ink = x + wide;
            x += goes;
        }
        let (by, before) = match placed.first() {
            Some((Run::Old(l), _)) => (self.r.letters[l[0]].show.unwrap_or(by), l[0]),
            Some((Run::New { by, before, .. }, _)) => (*by, *before),
            None => (by, before),
        };
        Ok(Set { runs: placed, ink, goes: x, apart, was: None, by, before })
    }
}

/// What a paragraph of more than one line becomes when it says `new`
pub(crate) fn plan(page: &Page, r: &Lines, all: &[Vec<Range<usize>>], of: &[Range<usize>], new: &str, to: &mut Plan, other: Other) -> Result<(), Refused> {
    let old = words(r, of);
    let text = split(new);
    if old.len().max(text.len()) > MOST_WORDS {
        return Err(Refused::TooMuch);
    }
    let st = stand(r, all, of);
    let set = Setter { r, other };
    let is = kept(&old, &text);
    // the new words, each with the old one it is or stands in the place of
    let mut sets: Vec<Set> = vec![];
    let any = old.iter().flat_map(|w| &w.letters).find_map(|i| r.letters[*i].show).ok_or(Refused::OtherFile)?;
    let (mut i, mut a) = (0, 0);
    while i < text.len() {
        if let Some(w) = is[i] {
            let by = r.letters[old[w].letters[0]].show.unwrap_or(any);
            sets.push(Set { was: Some(w), ..set.word(&text[i].0, text[i].1, Some(&old[w]), by, old[w].letters[0], to)? });
            (i, a) = (i + 1, w + 1);
            continue;
        }
        let run = is[i..].iter().take_while(|w| w.is_none()).count();
        let until = is[i..].iter().flatten().next().copied().unwrap_or(old.len());
        // as many words as before, each is taken for the one that was there; else they look like the first of those,
        // or, where none was, like the word before
        for k in 0..run {
            let there = if until - a == run { Some(&old[a + k]) } else { None };
            let near = if until > a { &old[a] } else if a > 0 { &old[a - 1] } else { &old[0] };
            let edge = if until > a || a == 0 { near.letters.first() } else { near.letters.last() };
            let by = edge.and_then(|e| r.letters[*e].show).unwrap_or(any);
            let before = if until > a || a == 0 { near.letters[0] } else { near.letters[near.letters.len() - 1] + 1 };
            sets.push(set.word(&text[i + k].0, text[i + k].1, there, by, before, to)?);
        }
        (i, a) = (i + run, until);
    }

    // the line of the last word before the first change: what follows may fit there now. The lines before stay
    let same = sets.iter().enumerate().take_while(|(i, s)| s.was == Some(*i) && (*i == 0 || s.apart == old[*i].apart)).count();
    if same == old.len() && same == sets.len() {
        return Ok(());
    }
    let first = if same > 0 { old[same - 1].line } else { 0 };
    let begins = |line: usize| old.iter().position(|w| w.line == line).unwrap_or(old.len());
    // from where on nothing is other than it was: a line that begins there with a word that began one goes on as it did
    let rest = (0..sets.len()).rev().take_while(|i| sets[*i].was.is_some_and(|w| w + sets.len() == old.len() + *i)).last().unwrap_or(sets.len());

    let downs: Vec<f64> = of.iter().map(|l| r.letters[l.start].down).collect();
    let down = |line: usize| downs.get(line).copied().unwrap_or_else(|| downs[downs.len() - 1] - (line + 1 - downs.len()) as f64 * st.leading);
    let unit = |by: usize| r.shows[by].unit;
    // how wide the space before a word is by its font
    let space = |s: &Set| {
        let show = &r.shows[s.by];
        match show.font.1.codes.get(" ") {
            Some((b, w)) => (show.goes(*w, b[..] == [32]) * unit(s.by), Some(b.clone())),
            None => (278.0 * unit(s.by), None),
        }
    };
    let gone = |to: &mut Plan, i: usize| { to.gone.insert(i); to.touched.extend(r.letters[i].show); };
    let was = of.iter().flat_map(|l| r.letters[l.clone()].iter()).map(|l| boxed(l, l.from, l.to)).reduce(both).ok_or(Refused::OtherFile)?;
    // aslant, each letter's place for itself: a box around all is half the page
    let level = straight(r.letters[of[0].start].way);
    let mut places = if level { vec![was] } else { of.iter().flat_map(|l| r.letters[l.clone()].iter()).map(|l| boxed(l, l.from, l.to)).collect() };

    // all from the first changed line on goes, and what stays of it is set again
    let at = begins(first);
    let clear = of[first].start;
    let end_of = of[of.len() - 1].end;
    let mut stays = std::collections::HashSet::new();
    let (mut i, mut line) = (at, first);
    let mut lowest = 0;
    while i < sets.len() {
        // the lines after, as they were
        if let Some(w) = sets[i].was.filter(|w| i >= rest && line > first && *w == begins(old[*w].line)) {
            for (k, l) in of.iter().enumerate().skip(old[w].line) {
                let new = line + k - old[w].line;
                for j in l.clone() {
                    stays.insert(j);
                    if new != k {
                        to.moved.insert(j, (0.0, down(new) - downs[k]));
                        to.touched.extend(r.letters[j].show);
                    }
                    places.push(boxed(&Letter { down: r.letters[j].down + down(new) - downs[k], ..r.letters[j].clone() }, r.letters[j].from, r.letters[j].to));
                }
                lowest = new;
            }
            break;
        }
        // as many words as there is room for
        let from = if line == 0 { start(r, &of[0]) } else { st.left };
        let (mut x, mut n, mut gaps, mut spare) = (from, 0, vec![], 0.0);
        while let Some(s) = sets.get(i + n) {
            let gap = if n == 0 { 0.0 } else {
                // two that stood beside one another stand as far apart as they did
                match (sets[i + n - 1].was, s.was) {
                    (Some(a), Some(b)) if (!st.even || !s.apart) && a + 1 == b && old[a].line == old[b].line => r.letters[old[b].letters[0]].from - set.pen(old[a].letters[old[a].letters.len() - 1]),
                    _ => if s.apart { space(s).0 } else { 0.0 },
                }
            };
            // words set to one width may stand a little closer
            let room = if st.even { 0.2 * (gaps.iter().sum::<f64>() + gap) } else { 0.0 };
            if n > 0 && x + gap + s.ink - room > st.right + 0.02 * r.letters[clear].size {
                break;
            }
            gaps.push(gap);
            spare = st.right - (x + gap + s.ink);
            x += gap + s.goes;
            n += 1;
        }
        // one word that is wider than the paragraph
        if n == 1 && spare < -0.02 * r.letters[clear].size {
            return Err(Refused::NoRoom);
        }
        let last = i + n == sets.len();
        let wide = sets[i..i + n].iter().skip(1).filter(|s| s.apart).count();
        // the last line is only as wide as it is, but never beyond the others
        let more = if st.even && wide > 0 && (!last || spare < 0.0) { spare / wide as f64 } else { 0.0 };
        let mut x = from;
        for (k, s) in sets[i..i + n].iter().enumerate() {
            let spaced = k > 0 && s.apart;
            if spaced {
                // a space of its own, that other programs read one there too
                if let (_, Some(bytes)) = space(s) {
                    to.put.entry(s.by).or_default().push(Put { before: s.before, at: x, down: down(line), words: vec![(bytes, space(s).0 / unit(s.by))], font: None });
                    to.touched.insert(s.by);
                }
            }
            x += gaps[k] + if spaced { more } else { 0.0 };
            for (run, dx) in &s.runs {
                match run {
                    Run::Old(l) => {
                        let shift = x + dx - r.letters[l[0]].from;
                        for j in l {
                            let was = &r.letters[*j];
                            let drop = down(line) - downs[of.iter().position(|o| o.contains(j)).unwrap_or(0)];
                            stays.insert(*j);
                            to.moved.insert(*j, (shift, drop));
                            to.touched.extend(was.show);
                            places.push(boxed(&Letter { down: was.down + drop, ..was.clone() }, was.from + shift, was.to + shift));
                        }
                    }
                    Run::New { by, before, font, words } => {
                        let wide = words.iter().map(|w| w.1).sum::<f64>() * unit(*by);
                        let like = Letter { down: down(line), ..r.letters[clear].clone() };
                        places.extend(band(&like, x + dx, x + dx + wide, 0.0));
                        to.touched.insert(*by);
                        to.put.entry(*by).or_default().push(Put { before: *before, at: x + dx, down: down(line), words: words.clone(), font: font.clone() });
                    }
                }
            }
            x += s.goes;
        }
        lowest = line;
        i += n;
        line += 1;
    }
    for j in clear..end_of {
        if !stays.contains(&j) {
            gone(to, j);
        }
    }

    let now = places.iter().copied().reduce(both).ok_or(Refused::OtherFile)?;
    let [l, b, rr, t] = page.crop_box;
    let off = |x: &Bounds| (l - x[0]).max(b - x[1]).max(x[2] - rr).max(x[3] - t);
    if off(&now) > off(&was).max(0.0) + 1.0 {
        return Err(Refused::NoRoom);
    }
    // what is below has to be free
    if lowest >= of.len() {
        let mut like = r.letters[clear].clone();
        for line in of.len()..=lowest {
            like.down = down(line);
            // its middle: what hangs down from the line above is not in the way
            to.free.extend(band(&like, st.left, st.right, 0.2));
        }
    }
    to.places.extend(if level { vec![now] } else { places });
    Ok(())
}
