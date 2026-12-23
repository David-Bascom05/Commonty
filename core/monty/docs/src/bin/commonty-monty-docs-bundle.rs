//! The build step: `commonty-monty-docs-bundle <docs folder> <app version> <out file> [chunk bytes]`.
//! Reads every Markdown page marked `help: true` and writes the bundle the app ships.

use commonty_monty_docs::{Bundle, DocsSettings};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!("usage: {} <docs folder> <app version> <out file> [chunk bytes]", a[0]);
        std::process::exit(2);
    }
    let chunk = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(DocsSettings::default().chunk_bytes);
    match Bundle::build(Path::new(&a[1]), &a[2], chunk) {
        Ok(b) => {
            if let Err(e) = std::fs::write(&a[3], b.to_bytes()) {
                eprintln!("{}: {e}", a[3]);
                std::process::exit(1);
            }
            println!("{} pages, {} chunks, hash {}", b.pages.len(), b.chunks.len(), b.hash);
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
