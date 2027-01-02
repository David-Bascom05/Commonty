use commonty_pdf::fonts;
use sha2::{Digest, Sha256};

fn hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

// The files are the ones in core/pdf/fonts/SHA256SUMS (the cut ones): a changed byte is a different font
#[test]
fn the_fonts_are_the_ones_pinned() {
    let pinned = [
        ("Tinos-Regular", fonts::TINOS_REGULAR, "51e4328a2fedf8d89aab3e020f0c82050dd688f5a2e9d21b06bb3bfc70e1d0c8"),
        ("Tinos-Bold", fonts::TINOS_BOLD, "cdb22420db3ccce53253c911668e0c7d08f75bf0eaeb97487c4c0a415f9aa950"),
        ("Tinos-Italic", fonts::TINOS_ITALIC, "cbb77daccd19c4488dd1ce9fc40e34cc1ea9c84d92059f20a0f48869d057f302"),
        ("Tinos-BoldItalic", fonts::TINOS_BOLD_ITALIC, "6c766a281d78ea77675ac384a4d5f1e9e4594f03dd5c19faead4985171084ebb"),
    ];
    for (name, bytes, sum) in pinned {
        assert_eq!(hex(bytes), sum, "{name}");
        assert!(std::fs::read_to_string("fonts/SHA256SUMS").unwrap().contains(sum), "{name} is in SHA256SUMS");
    }
}

// What the standard encodings need is there: every letter of WinAnsi's printable range, the Latin-1 and
// Latin Extended-A letters, the punctuation, and the two ligatures, in all four
#[test]
fn the_cut_fonts_hold_what_the_standard_encodings_need() {
    let want: Vec<char> = (0x20u32..=0x7e).chain(0xa0..=0xff).chain(0x100..=0x17f)
        .chain([0x192, 0x2013, 0x2014, 0x2018, 0x2019, 0x201a, 0x201c, 0x201d, 0x201e, 0x2020, 0x2021, 0x2022, 0x2026, 0x2030, 0x2039, 0x203a, 0x20ac, 0x2122, 0xfb01, 0xfb02])
        .filter_map(char::from_u32).collect();
    for (name, bytes) in [("Regular", fonts::TINOS_REGULAR), ("Bold", fonts::TINOS_BOLD), ("Italic", fonts::TINOS_ITALIC), ("BoldItalic", fonts::TINOS_BOLD_ITALIC)] {
        let face = ttf_parser::Face::parse(bytes, 0).unwrap_or_else(|e| panic!("{name}: {e}"));
        let missing: Vec<char> = want.iter().copied().filter(|c| face.glyph_index(*c).is_none() && *c != '\u{ad}').collect();
        assert!(missing.is_empty(), "{name} lacks {missing:?}");
        // the letters have outlines and widths
        let a = face.glyph_index('a').unwrap();
        assert!(face.glyph_hor_advance(a).is_some_and(|w| w > 0));
        assert!(face.outline_glyph(a, &mut Sink).is_some());
    }
}

struct Sink;
impl ttf_parser::OutlineBuilder for Sink {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}

#[test]
fn times_is_by_bold_and_italic() {
    assert_eq!(fonts::times(false, false).len(), fonts::TINOS_REGULAR.len());
    assert_eq!(fonts::times(true, true).len(), fonts::TINOS_BOLD_ITALIC.len());
    assert_ne!(fonts::times(true, false), fonts::times(false, true));
}
