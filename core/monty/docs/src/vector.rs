//! Embedding search. The embedding model is the catalogue's (ai.md `Embed { texts }`, run by the shared
//! runtime); this crate sees only the `Embedder` trait, so it has no model and no network of its own.

/// Turns texts into vectors. The real one asks the runtime's `Embed` job on a route monty.md allows; a
/// failure means "no vectors now", and search falls back to keywords alone.
pub trait Embedder {
    /// Names the model and its version: an index made by another embedder is not reused.
    fn id(&self) -> String;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;
}

/// A deterministic stand-in for tests and for the scripted backend: hashed words and word pairs, no model.
/// It is not a language model and is never shipped as the embedder.
pub struct HashEmbedder {
    pub dim: usize,
}

impl Default for HashEmbedder {
    fn default() -> Self {
        HashEmbedder { dim: 1024 }
    }
}

impl Embedder for HashEmbedder {
    fn id(&self) -> String {
        format!("hash-stand-in/{}", self.dim)
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts.iter().map(|t| self.one(t)).collect())
    }
}

impl HashEmbedder {
    fn one(&self, text: &str) -> Vec<f32> {
        let toks = crate::keyword::tokens(text);
        let mut v = vec![0f32; self.dim];
        let mut add = |s: &str, w: f32| {
            // FNV-1a: stable across runs and platforms, unlike the std hasher.
            let mut h: u64 = 0xcbf29ce484222325;
            for b in s.bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
            let slot = (h % self.dim as u64) as usize;
            v[slot] += if (h >> 40) & 1 == 0 { w } else { -w };
        };
        for t in &toks {
            add(t, 1.0);
        }
        for w in toks.windows(2) {
            add(&format!("{} {}", w[0], w[1]), 0.5);
        }
        normalise(&mut v);
        v
    }
}

pub fn normalise(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
}

/// Cosine of two unit vectors.
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Every vector, unit length, in chunk order.
#[derive(Debug, Clone, PartialEq)]
pub struct Vectors {
    pub dim: usize,
    pub data: Vec<f32>,
}

impl Vectors {
    pub fn from_rows(rows: Vec<Vec<f32>>) -> Result<Vectors, String> {
        let dim = rows.first().map_or(0, |r| r.len());
        let mut data = Vec::with_capacity(dim * rows.len());
        for mut r in rows {
            if r.len() != dim || r.iter().any(|x| !x.is_finite()) {
                return Err("the embedder returned vectors of different sizes or a non-number".into());
            }
            normalise(&mut r);
            data.extend(r);
        }
        Ok(Vectors { dim, data })
    }
    pub fn len(&self) -> usize {
        self.data.len().checked_div(self.dim).unwrap_or(0)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn row(&self, i: usize) -> &[f32] {
        &self.data[i * self.dim..(i + 1) * self.dim]
    }
    /// (index, cosine), best first, ties by index.
    pub fn nearest(&self, q: &[f32], limit: usize) -> Vec<(usize, f32)> {
        if q.len() != self.dim {
            return Vec::new();
        }
        let mut q = q.to_vec();
        normalise(&mut q);
        let mut v: Vec<(usize, f32)> = (0..self.len()).map(|i| (i, dot(self.row(i), &q))).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(limit);
        v
    }
}
