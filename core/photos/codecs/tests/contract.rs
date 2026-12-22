//! What the codecs promise the store: Lepton is codec 1 for JPEG, its form
//! rebuilds the original byte for byte, and anything it cannot take or read
//! is a refusal or an error, never a panic or a near copy.
use commonty_photos_codecs::lepton::{Lepton, ID};
use commonty_photos_core::kept::{self, Codec, Kind};

const BASELINE: &[u8] = include_bytes!("fixtures/baseline.jpg");

#[test]
fn lepton_is_codec_one_for_jpegs_only() {
    // the id is written into every kept file: it never changes
    assert_eq!((ID, Lepton.id(), Lepton.kind()), (1, 1, Kind::Jpeg));
    assert_eq!(kept::sniff(BASELINE), Kind::Jpeg);
    // a PNG is never given to it
    let png = [&b"\x89PNG\r\n\x1a\n"[..], &[0; 200]].concat();
    assert_eq!(kept::head(&kept::keep(&png, &[&Lepton])).unwrap().0, kept::STORED);
}

#[test]
fn its_shrunk_form_restores_the_exact_jpeg() {
    let small = Lepton.shrink(BASELINE).expect("a baseline JPEG is taken");
    assert!(small.len() < BASELINE.len());
    assert_eq!(Lepton.restore(&small).unwrap(), BASELINE);
}

#[test]
fn what_is_not_a_jpeg_is_declined_without_a_panic() {
    for bad in [&b""[..], b"not a jpeg", &[0xff, 0xd8, 0xff], &BASELINE[..64]] {
        assert!(Lepton.shrink(bad).is_none());
    }
}

#[test]
fn junk_given_to_restore_is_an_error_without_a_panic() {
    for bad in [&b""[..], b"junk junk junk", &[0u8; 512], BASELINE] {
        assert!(Lepton.restore(bad).is_err());
    }
    let mut small = Lepton.shrink(BASELINE).unwrap();
    small.truncate(small.len() / 2);
    assert!(Lepton.restore(&small).is_err());
}
