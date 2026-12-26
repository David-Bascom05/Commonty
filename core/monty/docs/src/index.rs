//! The on-device index: keyword (BM25) and embedding search over the bundle's chunks, fused by rank.
//! Built at first run and rebuilt only when the bundle (or the embedder) changes. Nothing here syncs or
//! sends anything; the caller seals the bytes at rest the way the catalogue is sealed.

use crate::bundle::Bundle;
use crate::help::place_of;
use crate::keyword::Keyword;
use crate::passage::{Passage, SearchResult};
use crate::vector::{Embedder, Vectors};
use serde::{Deserialize, Serialize};

/// Every number is a fleet setting (monty.md, Rules it keeps); these are the defaults the settings start from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocsSettings {
    /// Longest chunk, in bytes, used when the bundle is made.
    pub chunk_bytes: usize,
    /// Passages `docs.search` returns at most.
    pub passages: usize,
    /// Candidates taken from each of the two searches before they are fused.
    pub candidates: usize,
    /// A keyword hit counts only if it holds at least this share of the question's words.
    pub min_coverage: f32,
    /// An embedding hit counts only if its cosine is at least this.
    pub min_cosine: f32,
    /// Rank fusion's constant.
    pub rrf_k: f32,
    /// All returned passages together, in bytes: what may go into a prompt.
    pub budget_bytes: usize,
}

impl Default for DocsSettings {
    fn default() -> Self {
        DocsSettings {
            chunk_bytes: 1200,
            passages: 5,
            candidates: 20,
            min_coverage: 0.6,
            min_cosine: 0.35,
            rrf_k: 60.0,
            budget_bytes: 6000,
        }
    }
}

pub struct DocsIndex {
    bundle: Bundle,
    keyword: Keyword,
    /// `None` while no embedder could be reached: search then uses keywords alone.
    vectors: Option<Vectors>,
    embedder_id: String,
    settings: DocsSettings,
}

#[derive(Serialize, Deserialize)]
struct Header {
    bundle_hash: String,
    embedder: String,
    dim: usize,
    count: usize,
}

fn searchable(c: &crate::chunk::Chunk) -> String {
    format!("{}\n{}", c.heading_path.join(" "), c.text)
}

impl DocsIndex {
    /// Build from the bundle. If the embedder fails the index still works, on keywords alone.
    pub fn build(bundle: Bundle, embedder: &dyn Embedder, settings: DocsSettings) -> DocsIndex {
        let texts: Vec<String> = bundle.chunks.iter().map(searchable).collect();
        let vectors = embedder.embed(&texts).ok().and_then(|r| Vectors::from_rows(r).ok()).filter(|v| v.len() == texts.len());
        DocsIndex { keyword: Keyword::new(&texts), vectors, embedder_id: embedder.id(), bundle, settings }
    }

    /// Reuse the saved vectors when they were made for this very bundle and embedder; else build again.
    /// The second value is true when it had to build.
    pub fn load_or_build(bundle: Bundle, embedder: &dyn Embedder, settings: DocsSettings, saved: Option<&[u8]>) -> (DocsIndex, bool) {
        if let Some(v) = saved.and_then(|b| read_vectors(b, &bundle.hash, &embedder.id(), bundle.chunks.len())) {
            let texts: Vec<String> = bundle.chunks.iter().map(searchable).collect();
            let idx = DocsIndex { keyword: Keyword::new(&texts), vectors: Some(v), embedder_id: embedder.id(), bundle, settings };
            return (idx, false);
        }
        (DocsIndex::build(bundle, embedder, settings), true)
    }

    /// The vectors, for saving. Empty when there are none (the keyword part is cheap to rebuild).
    pub fn to_bytes(&self) -> Vec<u8> {
        let Some(v) = &self.vectors else { return Vec::new() };
        let h = Header { bundle_hash: self.bundle.hash.clone(), embedder: self.embedder_id.clone(), dim: v.dim, count: v.len() };
        let mut out = serde_json::to_vec(&h).expect("header serialises");
        out.push(b'\n');
        for x in &v.data {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out
    }

    pub fn bundle(&self) -> &Bundle {
        &self.bundle
    }

    pub fn has_vectors(&self) -> bool {
        self.vectors.is_some()
    }

    /// `docs.search`: the passages that answer `query`, best first, each labelled for citation; none if the
    /// docs do not cover it. `embedder` embeds the question; if it fails, keywords alone answer.
    pub fn search(&self, query: &str, embedder: &dyn Embedder) -> SearchResult {
        let s = &self.settings;
        let query = query.trim();
        if query.is_empty() || self.bundle.chunks.is_empty() {
            return SearchResult { passages: Vec::new() };
        }
        // Rank lists of (chunk index), each already filtered by its own confidence floor.
        let kw: Vec<usize> = self
            .keyword
            .search(query, s.candidates)
            .into_iter()
            .filter(|h| h.coverage >= s.min_coverage)
            .map(|h| h.index)
            .collect();
        let vec: Vec<usize> = match (&self.vectors, embedder.id() == self.embedder_id) {
            (Some(v), true) => embedder
                .embed(&[query.to_string()])
                .ok()
                .and_then(|mut q| q.pop())
                .map(|q| v.nearest(&q, s.candidates).into_iter().filter(|(_, c)| *c >= s.min_cosine).map(|(i, _)| i).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut fused: Vec<(usize, f32)> = Vec::new();
        for list in [&kw, &vec] {
            for (rank, &i) in list.iter().enumerate() {
                let w = 1.0 / (s.rrf_k + rank as f32 + 1.0);
                match fused.iter_mut().find(|(j, _)| *j == i) {
                    Some(e) => e.1 += w,
                    None => fused.push((i, w)),
                }
            }
        }
        fused.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut passages = Vec::new();
        let mut used = 0usize;
        for (i, score) in fused.into_iter().take(s.passages) {
            let c = &self.bundle.chunks[i];
            if used + c.text.len() > s.budget_bytes && !passages.is_empty() {
                break;
            }
            used += c.text.len();
            passages.push(Passage {
                chunk_id: c.id.clone(),
                page: c.page.clone(),
                page_title: self.bundle.page(&c.page).map(|p| p.title.clone()).unwrap_or_default(),
                place: place_of(&self.bundle, &c.page),
                heading_path: c.heading_path.clone(),
                version: self.bundle.version.clone(),
                text: c.text.clone(),
                routine: self.bundle.page(&c.page).and_then(|p| p.routine.clone()),
                score,
            });
        }
        SearchResult { passages }
    }
}

fn read_vectors(bytes: &[u8], bundle_hash: &str, embedder: &str, chunks: usize) -> Option<Vectors> {
    let nl = bytes.iter().position(|b| *b == b'\n')?;
    let h: Header = serde_json::from_slice(&bytes[..nl]).ok()?;
    if h.bundle_hash != bundle_hash || h.embedder != embedder || h.count != chunks || h.dim == 0 {
        return None;
    }
    let body = &bytes[nl + 1..];
    if body.len() != h.dim.checked_mul(h.count)?.checked_mul(4)? {
        return None;
    }
    let data: Vec<f32> = body.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
    if data.iter().any(|x| !x.is_finite()) {
        return None;
    }
    Some(Vectors { dim: h.dim, data })
}
