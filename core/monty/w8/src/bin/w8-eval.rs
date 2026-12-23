//! Writes W8's registry fixture and cases into `tests/monty` (W3's layout).
use std::{env, fs, path::Path};

fn main() {
    let root = env::args().nth(1).unwrap_or_else(|| "tests/monty".into());
    let (fixture, cases) = commonty_monty_w8::evalset::generate();
    let root = Path::new(&root);
    fs::create_dir_all(root.join("fixtures")).unwrap();
    fs::create_dir_all(root.join("eval")).unwrap();
    fs::write(
        root.join("fixtures")
            .join(format!("{}.json", commonty_monty_w8::evalset::FIXTURE)),
        fixture,
    )
    .unwrap();
    fs::write(root.join("eval").join("w8.jsonl"), cases).unwrap();
}
