//! The docs bundle: made at build time from the help pages, shipped inside the signed app, read at run time.
//! One JSON file; its `hash` covers everything else, so a bundle that was edited after it was made is refused.

use crate::chunk::{chunk_page, Chunk};
use crate::page::{parse_page, Page};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageInfo {
    pub id: String,
    pub title: String,
    pub section: String,
    pub description: String,
    pub routine: Option<String>,
    pub covers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    pub format: u32,
    /// The app version the docs were made for; every passage is labelled with it.
    pub version: String,
    pub pages: Vec<PageInfo>,
    pub chunks: Vec<Chunk>,
    /// Hex SHA-256 over `format`, `version`, pages and chunks (see `content_hash`).
    pub hash: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BundleError {
    Io(String),
    DuplicatePage(String),
    ReservedPage(String),
    Format(String),
    Hash,
}

impl std::fmt::Display for BundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BundleError::Io(e) => write!(f, "docs bundle: {e}"),
            BundleError::DuplicatePage(id) => write!(f, "docs bundle: two help pages are called {id}"),
            BundleError::ReservedPage(id) => write!(f, "docs bundle: a help page cannot be called {id}, the Help place is"),
            BundleError::Format(e) => write!(f, "docs bundle: {e}"),
            BundleError::Hash => write!(f, "docs bundle: its hash does not match its content"),
        }
    }
}
impl std::error::Error for BundleError {}

impl Bundle {
    /// Make the bundle from pages already read. Order is by page id, so the same input gives the same bytes.
    pub fn from_pages(version: &str, mut pages: Vec<Page>, max_chunk_bytes: usize) -> Result<Bundle, BundleError> {
        pages.sort_by(|a, b| a.id.cmp(&b.id));
        if let Some(p) = pages.iter().find(|p| p.id == "docs" || p.id.starts_with("docs/")) {
            return Err(BundleError::ReservedPage(p.id.clone()));
        }
        for w in pages.windows(2) {
            if w[0].id == w[1].id {
                return Err(BundleError::DuplicatePage(w[0].id.clone()));
            }
        }
        let infos = pages
            .iter()
            .map(|p| PageInfo {
                id: p.id.clone(),
                title: p.title.clone(),
                section: p.section.clone(),
                description: p.description.clone(),
                routine: p.routine.clone(),
                covers: p.covers.clone(),
            })
            .collect();
        let chunks = pages.iter().flat_map(|p| chunk_page(p, max_chunk_bytes)).collect();
        let mut b = Bundle { format: FORMAT, version: version.to_string(), pages: infos, chunks, hash: String::new() };
        b.hash = b.content_hash();
        Ok(b)
    }

    /// Read every `*.md` under `root` (not hidden folders), keep the pages marked as help.
    pub fn build(root: &Path, version: &str, max_chunk_bytes: usize) -> Result<Bundle, BundleError> {
        let mut files = Vec::new();
        walk(root, &mut files).map_err(|e| BundleError::Io(e.to_string()))?;
        files.sort();
        let mut pages = Vec::new();
        for f in files {
            let text = std::fs::read_to_string(&f).map_err(|e| BundleError::Io(format!("{}: {e}", f.display())))?;
            let path = f.strip_prefix(root).unwrap_or(&f).with_extension("");
            let mut names: Vec<_> = path.iter().filter_map(|n| n.to_str()).collect();
            // a guide page is called by its path, as on the website: a folder's index by the folder
            let in_guide = names.first() == Some(&"guide") && names.len() > 1;
            if in_guide {
                names.remove(0);
                if names.len() > 1 && names.last() == Some(&"index") {
                    names.pop();
                }
            } else {
                names.drain(..names.len().saturating_sub(1));
            }
            match parse_page(&names.join("/"), &text, in_guide) {
                Ok(Some(p)) => pages.push(p),
                Ok(None) => {}
                Err(e) => return Err(BundleError::Format(format!("{}: {e}", f.display()))),
            }
        }
        Bundle::from_pages(version, pages, max_chunk_bytes)
    }

    fn content_hash(&self) -> String {
        let mut h = Sha256::new();
        // Length-prefixed fields, so no two different bundles hash the same input.
        let mut put = |s: &str| {
            h.update((s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        put(&self.format.to_string());
        put(&self.version);
        for p in &self.pages {
            put(&p.id);
            put(&p.title);
            put(&p.section);
            put(&p.description);
            put(p.routine.as_deref().unwrap_or(""));
            put(&p.covers.join(","));
        }
        put("--chunks--");
        for c in &self.chunks {
            put(&c.id);
            put(&c.page);
            put(&c.heading_path.join("\u{1f}"));
            put(&c.anchor);
            put(&c.text);
        }
        hex::encode(h.finalize())
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a bundle is always serialisable")
    }

    /// Refuses an unknown format, a bad hash, and a chunk that names a page the bundle does not list.
    pub fn from_bytes(bytes: &[u8]) -> Result<Bundle, BundleError> {
        let b: Bundle = serde_json::from_slice(bytes).map_err(|e| BundleError::Format(e.to_string()))?;
        if b.format != FORMAT {
            return Err(BundleError::Format(format!("format {} is not {FORMAT}", b.format)));
        }
        if b.hash != b.content_hash() {
            return Err(BundleError::Hash);
        }
        if b.chunks.iter().any(|c| !b.pages.iter().any(|p| p.id == c.page)) {
            return Err(BundleError::Format("a chunk names a page that is not in the bundle".into()));
        }
        Ok(b)
    }

    pub fn page(&self, id: &str) -> Option<&PageInfo> {
        self.pages.iter().find(|p| p.id == id)
    }
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = e.path();
        let ty = e.file_type()?;
        if ty.is_dir() {
            walk(&path, out)?;
        } else if ty.is_file() && path.extension().is_some_and(|x| x == "md") {
            out.push(path);
        }
    }
    Ok(())
}
