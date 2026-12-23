//! Monty's docs knowledge (docs/design/monty.md, Docs knowledge, workstream W4).
//!
//! - `page`, `chunk`, `bundle`: the build step. Help pages (Markdown marked `help: true`) become one signed
//!   bundle of heading-labelled chunks.
//! - `keyword`, `vector`, `index`: the on-device index, keywords and embeddings fused by rank.
//! - `passage`: what `docs.search` returns, and a passage's escaped form for a prompt.
//! - `eval`: the retrieval evaluation CI runs.
//!
//! No model and no network live here. The embedding model is a trait the runtime implements.

pub mod answer;
pub mod ask;
pub mod bundle;
pub mod chunk;
pub mod coverage;
pub mod eval;
pub mod help;
pub mod index;
pub mod keyword;
pub mod page;
pub mod passage;
pub mod vector;
pub mod w1;

pub use bundle::{Bundle, BundleError};
pub use index::{DocsIndex, DocsSettings};
pub use passage::{Citation, Passage, SearchResult};
pub use vector::{Embedder, HashEmbedder};
