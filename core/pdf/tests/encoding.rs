use commonty_pdf::encoding::{base_named, decode, glyph_unicode, Base};

#[test]
fn the_three_base_encodings() {
    assert_eq!(decode(Base::WinAnsi, 0x80), Some('\u{20ac}'));
    assert_eq!(decode(Base::WinAnsi, 0xe9), Some('\u{e9}'));
    assert_eq!(decode(Base::WinAnsi, 0x81), None);
    assert_eq!(decode(Base::MacRoman, 0x8e), Some('\u{e9}'));
    assert_eq!(decode(Base::MacRoman, 0xd0), Some('\u{2013}'));
    assert_eq!(decode(Base::Standard, 0xae), Some('\u{fb01}'));
    assert_eq!(decode(Base::Standard, 0x27), Some('\u{2019}'));
    assert_eq!(decode(Base::WinAnsi, 0x27), Some('\''));
    assert_eq!(decode(Base::Standard, b'A'), Some('A'));
    assert_eq!(base_named("WinAnsiEncoding"), Some(Base::WinAnsi));
    assert_eq!(base_named("Nope"), None);
}

#[test]
fn every_win_ansi_and_mac_roman_code_is_a_character_but_the_few_holes() {
    let holes = (0u8..=255).filter(|c| *c >= 0x20 && *c != 0x7f && decode(Base::WinAnsi, *c).is_none()).collect::<Vec<_>>();
    assert_eq!(holes, [0x81, 0x8d, 0x8f, 0x90, 0x9d]);
    assert!((0x80u8..=0xff).all(|c| decode(Base::MacRoman, c).is_some()));
}

#[test]
fn glyph_names() {
    assert_eq!(glyph_unicode("A"), Some('A'));
    assert_eq!(glyph_unicode("eacute"), Some('\u{e9}'));
    assert_eq!(glyph_unicode("Aogonek"), Some('\u{104}'));
    assert_eq!(glyph_unicode("space"), Some(' '));
    assert_eq!(glyph_unicode("fi"), Some('\u{fb01}'));
    assert_eq!(glyph_unicode("uni20AC"), Some('\u{20ac}'));
    assert_eq!(glyph_unicode("u1F600"), Some('\u{1f600}'));
    assert_eq!(glyph_unicode("a.alt"), Some('a'));
    assert_eq!(glyph_unicode("nosuchglyph"), None);
    assert_eq!(glyph_unicode(""), None);
}
