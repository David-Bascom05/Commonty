//! A test tool: draws pages of a PDF to PNG files and says how long each took.
//! `cargo run --release -p commonty-pdf --example render -- file.pdf outdir [first_pages]`
use commonty_pdf::{Cancel, Document, Limits};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (file, out) = (&a[1], &a[2]);
    let most: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(10);
    let stem = std::path::Path::new(file).file_stem().unwrap().to_string_lossy().to_string();
    std::fs::create_dir_all(out).unwrap();
    let bytes = std::fs::read(file).unwrap();
    let t = Instant::now();
    let doc = match Document::open(bytes, Limits::default(), &Cancel::new()) {
        Ok(d) => d,
        Err(e) => { println!("{stem}\t-\topen\t{e}"); return; }
    };
    let pages = match doc.pages(&Cancel::new()) { Ok(p) => p, Err(e) => { println!("{stem}\t-\tpages\t{e}"); return; } };
    println!("{stem}\t-\topened\t{} pages\t{:.0} ms", pages.len(), t.elapsed().as_secs_f64() * 1000.0);
    for (i, p) in pages.iter().enumerate().take(most) {
        let t = Instant::now();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| doc.render_page(p, 1.0, &Cancel::new())));
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        match r {
            Ok(Ok(b)) => { std::fs::write(format!("{out}/{stem}-{:03}.png", i + 1), b.to_png().unwrap()).unwrap(); println!("{stem}\t{}\tok\t{ms:.0} ms", i + 1); }
            Ok(Err(e)) => println!("{stem}\t{}\terr\t{e}", i + 1),
            Err(_) => println!("{stem}\t{}\tpanic", i + 1),
        }
    }
}
