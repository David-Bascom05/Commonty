use commonty_pdf::{Cancel, Document, Error, Limits, ObjId, Span};

#[test]
fn the_types_the_editor_builds_on_are_public() {
    let id = ObjId::new(4, 0);
    assert_eq!((id.num, id.gen), (4, 0));
    let s = Span::new(2, 5);
    assert_eq!(s.of(b"abcdefg"), Some(&b"cde"[..]));
    assert_eq!(Span::new(2, 99).of(b"abc"), None);
    assert!(Limits::default().file_bytes >= 1 << 20);
}

#[test]
fn a_stopped_open_is_cancelled_and_not_a_crash() {
    let c = Cancel::new();
    c.stop();
    assert_eq!(Document::open(b"%PDF-1.4\n".to_vec(), Limits::default(), &c).err(), Some(Error::Cancelled));
}
