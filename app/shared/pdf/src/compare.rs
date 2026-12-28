//! Two PDFs held against each other. The words are matched over the whole of both files, so that a paragraph put in
//! does not make every page after it differ. Then two pages that are the same one are compared as pictures, but for
//! the words that changed or stand elsewhere. Nothing is written and nothing is kept.
use crate::{Failure, Viewer};
use commonty_pdf::Cancel;
use commonty_pdf_edit::{words as of_page, Bounds, Refused};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ops::Range;

/// The most words read of one file, and changes told
const WORDS: usize = 400_000;
const CHANGES: usize = 5_000;
/// Where no word stands once on both sides, stretches of this many pairs are gone through one by one; larger ones by
/// their differences, up to so many, and past that they are told as one change
const PAIRS: usize = 4_000_000;
const STEPS: usize = 1_500;
/// The letters told of one side of a change
const TOLD: usize = 400;

struct Word {
    page: usize,
    text: String,
    bounds: Bounds,
    // how good a change begins here: 3 a page, 2 a line, 1 a sentence
    begins: u8,
}

fn read(v: &Viewer, pages: Range<usize>, cancel: &Cancel) -> Result<Vec<Word>, Failure> {
    let mut out = vec![];
    for n in pages {
        let page = v.pages.get(n).ok_or(Refused::OtherFile)?;
        let text = v.doc.page_text(page, cancel).map_err(|e| Failure::from(Refused::Pdf(e)))?;
        let (mut run, mut ended) = (None, false);
        for w in of_page(&text, page) {
            let text = plain(&w.text);
            if text.is_empty() {
                continue;
            }
            let begins = if run.is_none() { 3 } else if run != Some(w.run) { 2 } else { u8::from(ended) };
            (run, ended) = (Some(w.run), text.ends_with(['.', '!', '?', ':']));
            out.push(Word { page: n, text, bounds: w.bounds, begins });
        }
        if out.len() > WORDS {
            return Err(Failure::Fixed("This PDF has too many words to be compared."));
        }
    }
    Ok(out)
}

// as it reads: joined letters taken apart, and no marks for where a word may break
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            '\u{ad}' | '\u{200b}' => {}
            c => out.push(c),
        }
    }
    out
}

fn numbered(a: &[Word], b: &[Word]) -> (Vec<u32>, Vec<u32>) {
    let mut names: HashMap<&str, u32> = HashMap::new();
    let (mut x, mut y) = (vec![0; a.len()], vec![0; b.len()]);
    for (words, to) in [(a, &mut x), (b, &mut y)] {
        for (w, n) in words.iter().zip(to.iter_mut()) {
            let next = names.len() as u32;
            *n = *names.entry(&w.text).or_insert(next);
        }
    }
    (x, y)
}

/// The words that are the same in both, in order: pairs of places
fn same(a: &[u32], b: &[u32], cancel: &Cancel) -> Result<Vec<(usize, usize)>, Failure> {
    let mut out = vec![];
    let mut todo = vec![(0..a.len(), 0..b.len())];
    while let Some((mut x, mut y)) = todo.pop() {
        if cancel.stopped() {
            return Err(Failure::Stopped);
        }
        while !x.is_empty() && !y.is_empty() && a[x.start] == b[y.start] {
            out.push((x.start, y.start));
            (x.start, y.start) = (x.start + 1, y.start + 1);
        }
        while !x.is_empty() && !y.is_empty() && a[x.end - 1] == b[y.end - 1] {
            (x.end, y.end) = (x.end - 1, y.end - 1);
            out.push((x.end, y.end));
        }
        if x.is_empty() || y.is_empty() {
            continue;
        }
        let sure = once(a, b, &x, &y);
        if !sure.is_empty() {
            let (mut i, mut j) = (x.start, y.start);
            for (p, q) in sure {
                todo.push((i..p, j..q));
                out.push((p, q));
                (i, j) = (p + 1, q + 1);
            }
            todo.push((i..x.end, j..y.end));
        } else if x.len().saturating_mul(y.len()) <= PAIRS {
            longest(a, b, x, y, &mut out);
        } else {
            nearest(a, b, x, y, &mut out);
        }
    }
    out.sort_unstable();
    Ok(out)
}

// words that stand once in each stretch, the longest row of them that goes forward in both
fn once(a: &[u32], b: &[u32], x: &Range<usize>, y: &Range<usize>) -> Vec<(usize, usize)> {
    let mut seen: HashMap<u32, (u32, usize, u32, usize)> = HashMap::new();
    for i in x.clone() {
        let e = seen.entry(a[i]).or_default();
        (e.0, e.1) = (e.0 + 1, i);
    }
    for j in y.clone() {
        if let Some(e) = seen.get_mut(&b[j]) {
            (e.2, e.3) = (e.2 + 1, j);
        }
    }
    let mut all: Vec<(usize, usize)> = seen.into_values().filter(|e| e.0 == 1 && e.2 == 1).map(|e| (e.1, e.3)).collect();
    all.sort_unstable();
    // the end of the best row of each length, and what stands before each
    let mut ends: Vec<usize> = vec![];
    let mut before: Vec<Option<usize>> = vec![None; all.len()];
    for k in 0..all.len() {
        let at = ends.partition_point(|&e| all[e].1 < all[k].1);
        before[k] = at.checked_sub(1).map(|p| ends[p]);
        if at == ends.len() { ends.push(k) } else { ends[at] = k }
    }
    let mut row = vec![];
    let mut at = ends.last().copied();
    while let Some(k) = at {
        row.push(all[k]);
        at = before[k];
    }
    row.reverse();
    row
}

// the longest row of words both have, found by a table
fn longest(a: &[u32], b: &[u32], x: Range<usize>, y: Range<usize>, out: &mut Vec<(usize, usize)>) {
    let wide = y.len() + 1;
    let mut t = vec![0u32; (x.len() + 1) * wide];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            t[i * wide + j] = if a[x.start + i] == b[y.start + j] { t[(i + 1) * wide + j + 1] + 1 } else { t[(i + 1) * wide + j].max(t[i * wide + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if a[x.start + i] == b[y.start + j] {
            out.push((x.start + i, y.start + j));
            (i, j) = (i + 1, j + 1);
        } else if t[(i + 1) * wide + j] >= t[i * wide + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
}

// the way from one to the other with the fewest words put in and taken out (Myers), if it takes no more than `STEPS`
fn nearest(a: &[u32], b: &[u32], x: Range<usize>, y: Range<usize>, out: &mut Vec<(usize, usize)>) {
    let (n, m) = (x.len() as i64, y.len() as i64);
    // how far along `a` each diagonal got, after each step: diagonal k is at k + d
    let mut ways: Vec<Vec<i64>> = vec![];
    let from = |v: &[i64], d: i64, k: i64| -> (i64, i64) {
        let at = |k: i64| v[(k + d - 1) as usize];
        if k == -d || (k != d && at(k - 1) < at(k + 1)) { (at(k + 1), k + 1) } else { (at(k - 1) + 1, k - 1) }
    };
    for d in 0..=STEPS as i64 {
        let mut now = vec![-1; 2 * d as usize + 1];
        for k in (-d..=d).step_by(2) {
            let mut i = if d == 0 { 0 } else { from(&ways[d as usize - 1], d, k).0 };
            while i < n && i - k < m && i - k >= 0 && a[x.start + i as usize] == b[y.start + (i - k) as usize] {
                i += 1;
            }
            // off the edge: no way on from here
            now[(k + d) as usize] = if i > n || i - k > m { i64::MIN / 2 } else { i };
            if i == n && i - k == m {
                ways.push(now);
                let (mut i, mut k) = (i, k);
                for d in (0..=d).rev() {
                    let (start, next) = if d == 0 { (0, k) } else { from(&ways[d as usize - 1], d, k) };
                    out.extend((start..i).map(|i| (x.start + i as usize, y.start + (i - k) as usize)));
                    // the step before: a word of `a` taken out when it came from the diagonal below
                    i = if next < k { start - 1 } else { start };
                    k = next;
                }
                return;
            }
        }
        ways.push(now);
    }
}

// the stretches between the words that are the same. One such word alone between two changes is no rest for the eye:
// they are told as one
fn changes(pairs: &[(usize, usize)], a: usize, b: usize) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out: Vec<(Range<usize>, Range<usize>)> = vec![];
    let (mut i, mut j) = (0, 0);
    for &(p, q) in pairs.iter().chain([&(a, b)]) {
        if p > i || q > j {
            match out.last_mut() {
                Some(l) if i - l.0.end == 1 && (l.0.len() + l.1.len() > 1) && (p - i + q - j > 1) => (l.0.end, l.1.end) = (p, q),
                _ => out.push((i..p, j..q)),
            }
        }
        (i, j) = (p + 1, q + 1);
    }
    out
}

// words that were only put in, or only taken out, can often be told at more than one place: "[a b] a" is "a [b a]".
// They are told where a page, a line or a sentence begins
fn settled(all: &mut [(Range<usize>, Range<usize>)], a: &[Word], b: &[Word]) {
    for n in 0..all.len() {
        let floor = n.checked_sub(1).map_or((0, 0), |p| (all[p].0.end, all[p].1.end));
        let roof = all.get(n + 1).map_or((a.len(), b.len()), |p| (p.0.start, p.1.start));
        let (p, q) = all[n].clone();
        let (w, r, low, high) = match (p.is_empty(), q.is_empty()) {
            (true, false) => (b, q.clone(), floor.1, roof.1),
            (false, true) => (a, p.clone(), floor.0, roof.0),
            _ => continue,
        };
        let mut best = (w[r.start].begins, 0i64);
        let (mut s, mut e) = (r.start, r.end);
        while s > low && w[s - 1].text == w[e - 1].text {
            (s, e) = (s - 1, e - 1);
            if w[s].begins > best.0 {
                best = (w[s].begins, s as i64 - r.start as i64);
            }
        }
        let (mut s, mut e) = (r.start, r.end);
        while e < high && w[s].text == w[e].text {
            (s, e) = (s + 1, e + 1);
            if w[s].begins > best.0 {
                best = (w[s].begins, s as i64 - r.start as i64);
            }
        }
        let by = |r: Range<usize>| (r.start as i64 + best.1) as usize..(r.end as i64 + best.1) as usize;
        all[n] = (by(p), by(q));
    }
}

fn by_page(w: &[Word], r: Range<usize>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    for i in r {
        match out.last_mut() {
            Some(l) if w[l.start].page == w[i].page => l.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

// one side of a change: its page, its words, and a box for each line of them. Without words: where they would stand
fn side(w: &[Word], r: Option<Range<usize>>, at: usize) -> Value {
    let Some(r) = r else {
        let before = at.checked_sub(1).and_then(|i| w.get(i)).or(w.first());
        return json!({ "page": before.map_or(0, |b| b.page), "down": before.map_or(0.0, |b| b.bounds[1]), "boxes": [], "text": "" });
    };
    let mut boxes: Vec<Bounds> = vec![];
    let mut text = String::new();
    let mut letters = 0;
    for x in &w[r.clone()] {
        let b = x.bounds;
        match boxes.last_mut() {
            Some(l) if (l[1] - b[1]).abs() < 2.0 && (l[3] - b[3]).abs() < 2.0 && b[0] >= l[0] && b[0] - l[2] < 2.0 * (b[3] - b[1]) => *l = [l[0], l[1].min(b[1]), l[2].max(b[2]), l[3].max(b[3])],
            _ => boxes.push(b),
        }
        if letters < TOLD {
            text += if text.is_empty() { "" } else { " " };
            text.extend(x.text.chars().take(TOLD));
            letters += x.text.chars().count() + 1;
        } else if !text.ends_with('…') {
            text.push('…');
        }
    }
    json!({ "page": w[r.start].page, "down": boxes[0][1], "boxes": boxes, "text": text })
}

// which page of `b` each page of `a` is: the one most of its words went to, or for one without words, the one after its neighbour's
fn paired(a: &Viewer, wa: &[Word], b: &Viewer, wb: &[Word], pairs: &[(usize, usize)]) -> Vec<Option<usize>> {
    let mut votes: Vec<HashMap<usize, usize>> = vec![HashMap::new(); a.pages.len()];
    for &(i, j) in pairs {
        *votes[wa[i].page].entry(wb[j].page).or_default() += 1;
    }
    let mut out: Vec<Option<usize>> = vec![None; a.pages.len()];
    let mut taken = vec![false; b.pages.len()];
    // the surest first
    let mut all: Vec<(usize, usize, usize)> = votes.iter().enumerate().flat_map(|(n, v)| v.iter().map(move |(q, many)| (*many, n, *q))).collect();
    all.sort_by_key(|(many, n, q)| (std::cmp::Reverse(*many), *n, *q));
    for (_, n, q) in all {
        if out[n].is_none() && !taken[q] {
            (out[n], taken[q]) = (Some(q), true);
        }
    }
    let mut bare = vec![true; b.pages.len()];
    wb.iter().for_each(|w| bare[w.page] = false);
    let mut next = 0;
    let has: Vec<bool> = (0..a.pages.len()).map(|n| wa.binary_search_by(|w| w.page.cmp(&n)).is_ok()).collect();
    for n in 0..out.len() {
        if out[n].is_none() && !has[n] && next < taken.len() && !taken[next] && bare[next] {
            out[n] = Some(next);
            taken[next] = true;
        }
        next = out[n].map_or(next, |q| q + 1);
    }
    out
}

/// What the words of `was` and `now` say differently, in order, and which of their pages are the same one:
/// `{ changes: [{ was, now }], more, pages: [[was, now]], alone: { was: [page], now: [page] } }`, the last those without words
/// that only one of them has
pub(crate) fn words(was: &Viewer, now: &Viewer, cancel: &Cancel) -> Result<Value, Failure> {
    let work = std::panic::AssertUnwindSafe(|| {
        let (a, b) = (read(was, 0..was.pages.len(), cancel)?, read(now, 0..now.pages.len(), cancel)?);
        let (x, y) = numbered(&a, &b);
        let pairs = same(&x, &y, cancel)?;
        let mut told = vec![];
        let mut more = false;
        let mut all = changes(&pairs, a.len(), b.len());
        settled(&mut all, &a, &b);
        // the same words, as they stand between the changes now
        let (mut pairs, mut at) = (vec![], (0, 0));
        for (p, q) in all.iter().chain([&(a.len()..a.len(), b.len()..b.len())]) {
            pairs.extend((at.0..p.start).zip(at.1..q.start));
            at = (p.end, q.end);
        }
        for (p, q) in all {
            let (ps, qs) = (by_page(&a, p.clone()), by_page(&b, q.clone()));
            for i in 0..ps.len().max(qs.len()) {
                if told.len() >= CHANGES {
                    more = true;
                    break;
                }
                told.push(json!({ "was": side(&a, ps.get(i).cloned(), p.end), "now": side(&b, qs.get(i).cloned(), q.end) }));
            }
        }
        let same_page = paired(was, &a, now, &b, &pairs);
        let alone = |v: &Viewer, w: &[Word], has: &dyn Fn(usize) -> bool| -> Vec<usize> { (0..v.pages.len()).filter(|n| !has(*n) && w.binary_search_by(|x| x.page.cmp(n)).is_err()).collect() };
        Ok(json!({
            "changes": told, "more": more,
            "pages": same_page.iter().enumerate().filter_map(|(n, q)| q.map(|q| [n, q])).collect::<Vec<_>>(),
            "alone": { "was": alone(was, &a, &|n| same_page[n].is_some()), "now": alone(now, &b, &|n| same_page.contains(&Some(n))) },
        }))
    });
    std::panic::catch_unwind(work).map_err(|_| Failure::Crashed)?
}

const CELL: usize = 8;
const BOXES: usize = 40;

/// Where page `n` of `was` and page `m` of `now` look different, but for words that changed or moved
pub(crate) fn looks(was: &Viewer, n: usize, now: &Viewer, m: usize, cancel: &Cancel) -> Result<Vec<Bounds>, Failure> {
    let work = std::panic::AssertUnwindSafe(|| {
        let (p, q) = (was.pages.get(n).ok_or(Refused::OtherFile)?, now.pages.get(m).ok_or(Refused::OtherFile)?);
        let ((w, h), (w2, h2)) = (p.size(), q.size());
        if (w - w2).abs() > 1.0 || (h - h2).abs() > 1.0 {
            return Ok(vec![[0.0, 0.0, w2, h2]]);
        }
        let (a, b) = (read(was, n..n + 1, cancel)?, read(now, m..m + 1, cancel)?);
        let (x, y) = numbered(&a, &b);
        let (mut stay, mut stays) = (vec![false; a.len()], vec![false; b.len()]);
        for (i, j) in same(&x, &y, cancel)? {
            if a[i].bounds.iter().zip(&b[j].bounds).all(|(s, t)| (s - t).abs() < 0.75) {
                (stay[i], stays[j]) = (true, true);
            }
        }
        // a dot for each point, and no more of them than two pages of A3 have
        let scale = (1.0f64).min((2_000_000.0 / (w * h).max(1.0)).sqrt());
        let draw = |v: &Viewer, page| v.doc.render_page(page, scale, cancel).map_err(|e| Failure::from(Refused::Pdf(e)));
        let (one, two) = (draw(was, p)?, draw(now, q)?);
        let (wide, high) = (one.width.min(two.width), one.height.min(two.height));
        let mut hide = vec![false; wide * high];
        for (words, stay) in [(&a, &stay), (&b, &stays)] {
            for w in words.iter().zip(stay).filter(|(_, s)| !**s).map(|(w, _)| w.bounds) {
                let pad = 2.0 + 0.15 * (w[3] - w[1]).min(w[2] - w[0]);
                let dot = |v: f64, most: usize| (v * scale).clamp(0.0, most as f64) as usize;
                for y in dot(w[1] - pad, high)..dot(w[3] + pad, high) {
                    hide[y * wide + dot(w[0] - pad, wide)..y * wide + dot(w[2] + pad, wide)].fill(true);
                }
            }
        }
        // a dot is another where none around it on the other page is like it: a line half a dot aside is no change
        let dots = |data: &[u8], width: usize| -> Vec<[u8; 3]> {
            (0..wide * high).map(|i| { let at = (i / wide * width + i % wide) * 4; [data[at], data[at + 1], data[at + 2]] }).collect()
        };
        let (one, two) = (dots(&one.data, one.width), dots(&two.data, two.width));
        let differs = |a: &[[u8; 3]], b: &[[u8; 3]], x: usize, y: usize| {
            let me = a[y * wide + x];
            let like = |o: [u8; 3]| me.iter().zip(o).all(|(s, t)| s.abs_diff(t) <= 40);
            !like(b[y * wide + x]) && (y.saturating_sub(1)..(y + 2).min(high)).all(|v| (x.saturating_sub(1)..(x + 2).min(wide)).all(|u| !like(b[v * wide + u])))
        };
        let (across, down) = (wide.div_ceil(CELL), high.div_ceil(CELL));
        let mut cells = vec![0u32; across * down];
        for y in 0..high {
            if cancel.stopped() {
                return Err(Failure::Stopped);
            }
            for x in 0..wide {
                if one[y * wide + x] != two[y * wide + x] && !hide[y * wide + x] && (differs(&one, &two, x, y) || differs(&two, &one, x, y)) {
                    cells[y / CELL * across + x / CELL] += 1;
                }
            }
        }
        let size = |v: usize| (v * CELL) as f64 / scale;
        let mut boxes: Vec<Bounds> = patches(&cells, across, down).into_iter().map(|[l, t, r, b]| [size(l), size(t), size(r).min(w2), size(b).min(h2)]).collect();
        if boxes.len() > BOXES {
            boxes = vec![[0.0, 0.0, w2, h2]];
        }
        Ok(boxes)
    });
    std::panic::catch_unwind(work).map_err(|_| Failure::Crashed)?
}

// the cells that differ, those up to two apart together, as boxes; a few dots alone are nothing
fn patches(cells: &[u32], across: usize, down: usize) -> Vec<[usize; 4]> {
    let mut seen = vec![false; cells.len()];
    let mut out = vec![];
    for start in 0..cells.len() {
        if cells[start] == 0 || seen[start] {
            continue;
        }
        seen[start] = true;
        let (mut todo, mut dots, mut b) = (vec![start], 0, [across, down, 0, 0]);
        while let Some(i) = todo.pop() {
            let (x, y) = (i % across, i / across);
            dots += cells[i];
            b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            for v in y.saturating_sub(2)..(y + 3).min(down) {
                for u in x.saturating_sub(2)..(x + 3).min(across) {
                    let k = v * across + u;
                    if cells[k] > 0 && !seen[k] {
                        seen[k] = true;
                        todo.push(k);
                    }
                }
            }
        }
        if dots >= 6 {
            out.push(b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_of_going_through_a_stretch_find_as_much() {
        let mut n = 7u32;
        let mut any = |most: u32| { n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345); (n >> 16) % most };
        for _ in 0..400 {
            let (a, b): (Vec<u32>, Vec<u32>) = ((0..any(30)).map(|_| any(4)).collect(), (0..any(30)).map(|_| any(4)).collect());
            let (mut p, mut q) = (vec![], vec![]);
            longest(&a, &b, 0..a.len(), 0..b.len(), &mut p);
            nearest(&a, &b, 0..a.len(), 0..b.len(), &mut q);
            q.sort_unstable();
            assert_eq!(p.len(), q.len(), "{a:?} {b:?}");
            assert!(q.iter().all(|&(i, j)| a[i] == b[j]) && q.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
        }
    }

    fn told(a: &str, b: &str) -> Vec<(String, String)> {
        let of = |s: &str| s.split_whitespace().map(|t| Word { page: 0, text: plain(t), bounds: [0.0; 4], begins: 0 }).collect::<Vec<_>>();
        let (a, b) = (of(a), of(b));
        let (x, y) = numbered(&a, &b);
        let pairs = same(&x, &y, &Cancel::new()).unwrap();
        assert!(pairs.iter().all(|&(i, j)| x[i] == y[j]) && pairs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
        let say = |w: &[Word]| w.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        let mut all = changes(&pairs, a.len(), b.len());
        settled(&mut all, &a, &b);
        all.into_iter().map(|(p, q)| (say(&a[p]), say(&b[q]))).collect()
    }

    #[test]
    fn what_was_changed_put_in_and_taken_out_is_found() {
        let is = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(told("the rent is 850 euros", "the rent is 900 euros"), [is("850", "900")]);
        assert_eq!(told("a b c", "a b c"), []);
        assert_eq!(told("", "new words"), [is("", "new words")]);
        assert_eq!(told("a b c d", "a d"), [is("b c", "")]);
        assert_eq!(told("the ﬁrst day", "the first day"), []);
        assert_eq!(told("a a a b a a", "a a b a a a"), [is("a", ""), is("", "a")]);
        // one word alone between two changes is part of them, two are not
        assert_eq!(told("x one two and three four y", "x five six and seven eight y"), [is("one two and three four", "five six and seven eight")]);
    }

    #[test]
    fn a_long_text_in_which_much_comes_again_is_told_soon_and_right() {
        let long: Vec<String> = (0..60_000).map(|n| if n % 3 == 0 { "the".into() } else { format!("w{}", n % 997) }).collect();
        let mut other = long.clone();
        other[30_000] = "changed".into();
        other.splice(10_000..10_000, ["put", "in", "here"].map(String::from));
        let began = std::time::Instant::now();
        let got = told(&long.join(" "), &other.join(" "));
        assert_eq!(got.len(), 2, "{} changes", got.len());
        assert_eq!(got, [("".into(), "put in here".into()), (long[30_000].clone(), "changed".into())]);
        assert!(began.elapsed().as_secs() < 20);
    }
}
