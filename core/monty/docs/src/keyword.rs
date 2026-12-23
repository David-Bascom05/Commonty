//! Keyword search: BM25 over chunk text, with the page title and headings counted too.

use std::collections::HashMap;

const STOP: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for", "from", "how", "i", "if", "in", "is", "it",
    "me", "my", "of", "on", "or", "that", "the", "to", "what", "when", "where", "which", "who", "why", "with", "you", "your",
];

/// Lower-case words of letters and digits, stop words dropped, a plural `s` folded away.
pub fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        if w.is_empty() {
            continue;
        }
        let w = w.to_lowercase();
        if STOP.contains(&w.as_str()) {
            continue;
        }
        out.push(fold(&w));
    }
    out
}

fn fold(w: &str) -> String {
    if w.len() > 3 && w.ends_with("ies") {
        format!("{}y", &w[..w.len() - 3])
    } else if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub index: usize,
    pub score: f32,
    /// The share of the question's distinct words found in this chunk, 0 to 1.
    pub coverage: f32,
}

pub struct Keyword {
    postings: HashMap<String, Vec<(u32, u32)>>,
    lens: Vec<u32>,
    avg: f32,
}

impl Keyword {
    /// `docs[i]` is the searchable text of chunk `i`.
    pub fn new(docs: &[String]) -> Keyword {
        let mut postings: HashMap<String, Vec<(u32, u32)>> = HashMap::new();
        let mut lens = Vec::with_capacity(docs.len());
        for (i, d) in docs.iter().enumerate() {
            let toks = tokens(d);
            lens.push(toks.len() as u32);
            let mut tf: HashMap<&str, u32> = HashMap::new();
            for t in &toks {
                *tf.entry(t).or_default() += 1;
            }
            for (t, n) in tf {
                postings.entry(t.to_string()).or_default().push((i as u32, n));
            }
        }
        let avg = if lens.is_empty() { 1.0 } else { lens.iter().sum::<u32>() as f32 / lens.len() as f32 };
        Keyword { postings, lens, avg: avg.max(1.0) }
    }

    /// Best first, ties by index so the order is the same every run.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let n = self.lens.len() as f32;
        let mut scores: HashMap<u32, (f32, u32)> = HashMap::new();
        let mut seen = Vec::new();
        for t in tokens(query) {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t.clone());
            let Some(list) = self.postings.get(&t) else { continue };
            let df = list.len() as f32;
            let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
            for &(i, tf) in list {
                let tf = tf as f32;
                let len = self.lens[i as usize] as f32;
                let s = idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * len / self.avg));
                let e = scores.entry(i).or_default();
                e.0 += s;
                e.1 += 1;
            }
        }
        // Terms the corpus has never seen still count against coverage: asking about something the docs
        // do not mention must not look well covered because one common word matched.
        let total = seen.len().max(1) as f32;
        let mut v: Vec<Hit> = scores
            .into_iter()
            .map(|(i, (score, m))| Hit { index: i as usize, score, coverage: m as f32 / total })
            .collect();
        v.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.index.cmp(&b.index)));
        v.truncate(limit);
        v
    }
}
