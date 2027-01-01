//! Small films made with ffmpeg, each with a place in it, and what a link
//! gives of each (`<name>.cut`): the browser test of the links page
//! (tests/links/page.mjs) plays those, so they are held here to be what the
//! code makes. After a change on purpose, `CUT_FILMS=write` writes them anew.
use commonty_photos_core::film;
use std::path::Path;

#[test]
fn what_the_links_page_is_tested_with_is_what_a_link_gives() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/films");
    for name in ["plain.mp4", "turned.mov", "pieces.mp4", "hevc.mov", "vp9.mp4", "vp9.webm"] {
        let film = std::fs::read(dir.join(name)).unwrap();
        let has = |b: &[u8]| ["+46.5", "Alpnach"].iter().any(|w| b.windows(w.len()).any(|x| x == w.as_bytes()));
        assert!(has(&film), "{name} says a place to begin with");
        let cut = film::cut(film.len() as u64, &|a, b| Ok(film[a as usize..b as usize].to_vec())).unwrap();
        let mut out = film.clone();
        cut.apply(0, &mut out);
        assert!(out.len() == film.len() && !has(&out), "{name}");
        let kept = dir.join(format!("{name}.cut"));
        if std::env::var("CUT_FILMS").is_ok_and(|v| v == "write") {
            std::fs::write(&kept, &out).unwrap();
        }
        assert!(std::fs::read(&kept).unwrap() == out, "{name}.cut is what an earlier film.rs made");
    }
}
