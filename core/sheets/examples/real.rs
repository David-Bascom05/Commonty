//! Workbooks of any kind, one after another: each is opened, a cell of every
//! sheet is changed, and it is saved, which reads it back and compares.
//!   cargo run --release -p commonty-sheets --example real -- <folder to write to> <files…>
use commonty_sheets::{Book, Order};

fn main() {
    let mut args = std::env::args().skip(1);
    let to = std::path::PathBuf::from(args.next().unwrap_or_default());
    for f in args {
        let Ok(bytes) = std::fs::read(&f) else { continue };
        let (t, long) = (std::time::Instant::now(), bytes.len());
        let name = std::path::Path::new(&f).file_name().unwrap_or_default().to_owned();
        let said = match Book::open(bytes) {
            Err(e) => format!("not opened: {e}"),
            Ok(mut b) => {
                let opened = t.elapsed();
                let (mut changed, mut stale, mut fixed) = (0, 0, 0);
                for s in 0..64 {
                    for (r, c, v) in [(0, 0, "4711"), (3, 1, "words & <more>"), (40, 9, "12/24/2026"), (41, 9, "=SUM(A1:B9)+1"), (42, 9, "=IFS(A1=4711,\"yes\",TRUE,\"no\")")] {
                        match b.set(s, &[(r, c, v.into())], Order::Mdy, 46_382.5) {
                            Ok(c) => { changed += 1; stale = c.stale }
                            Err(_) => fixed += 1,
                        }
                    }
                }
                let set = t.elapsed();
                match b.save() {
                    Ok(new) => { let _ = std::fs::write(to.join(&name), new); format!("saved, {changed} changed, {fixed} not, {stale} stale; {opened:?}, {:?}, {:?}", set - opened, t.elapsed() - set) }
                    Err(e) => format!("NOT SAVED: {e}"),
                }
            }
        };
        println!("{}: {long} bytes, {said}", name.to_string_lossy());
    }
}
