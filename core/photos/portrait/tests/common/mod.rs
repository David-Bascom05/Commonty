//! The four models, fetched once into the build directory and held to their
//! hashes, or handed in by the Nix check, whose sandbox has no network
//! (COMMONTY_TEST_PORTRAIT_MODELS, a folder of them by their names).
use commonty_photos_portrait::models::ALL;
use std::io::Read;
use std::path::PathBuf;
use std::sync::OnceLock;

pub fn files() -> &'static Vec<Vec<u8>> {
    static F: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    F.get_or_init(|| ALL.iter().map(|f| {
        if let Ok(given) = std::env::var("COMMONTY_TEST_PORTRAIT_MODELS") { return std::fs::read(PathBuf::from(given).join(f.name)).unwrap(); }
        let path = option_env!("CARGO_TARGET_TMPDIR").map_or_else(std::env::temp_dir, PathBuf::from).join(f.name);
        if let Some(b) = std::fs::read(&path).ok().filter(|b| f.holds(b).is_ok()) { return b; }
        let mut b = Vec::new();
        ureq::get(f.url).call().expect("model download").into_body().into_reader().read_to_end(&mut b).unwrap();
        f.holds(&b).unwrap();
        let part = path.with_extension(format!("part-{}", std::process::id()));
        std::fs::write(&part, &b).unwrap();
        std::fs::rename(&part, &path).unwrap();
        b
    }).collect())
}
