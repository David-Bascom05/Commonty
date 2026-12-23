use commonty_photos_codecs::lepton::{Lepton, ID};
use commonty_photos_core::kept::{head, keep, restore, Codec, STORED};

const BASELINE: &[u8] = include_bytes!("fixtures/baseline.jpg");
const PROGRESSIVE: &[u8] = include_bytes!("fixtures/progressive.jpg");

#[test]
fn a_baseline_jpeg_is_kept_smaller_and_rebuilt_byte_for_byte() {
    let kept = keep(BASELINE, &[&Lepton]);
    assert_eq!(head(&kept).unwrap(), (ID, BASELINE.len() as u64));
    assert!(kept.len() < BASELINE.len(), "{} >= {}", kept.len(), BASELINE.len());
    assert_eq!(restore(&kept, &[&Lepton]).unwrap(), BASELINE);
}

#[test]
fn jpegs_lepton_refuses_are_kept_as_they_came() {
    // progressive
    assert!(Lepton.shrink(PROGRESSIVE).is_none());
    let kept = keep(PROGRESSIVE, &[&Lepton]);
    assert_eq!(head(&kept).unwrap().0, STORED);
    assert_eq!(restore(&kept, &[&Lepton]).unwrap(), PROGRESSIVE);
    // cut short, and junk after the JPEG's start marker
    for bad in [&BASELINE[..BASELINE.len() / 2], &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3][..]] {
        let kept = keep(bad, &[&Lepton]);
        assert_eq!(restore(&kept, &[&Lepton]).unwrap(), bad);
    }
    // trailing bytes after the image's end are kept too, whichever form
    let mut tail = BASELINE.to_vec();
    tail.extend_from_slice(b"camera maker's trailer");
    let kept = keep(&tail, &[&Lepton]);
    assert_eq!(restore(&kept, &[&Lepton]).unwrap(), tail);
}

#[test]
fn a_damaged_lepton_form_is_an_error_never_a_near_copy() {
    let mut kept = keep(BASELINE, &[&Lepton]);
    let mid = kept.len() / 2;
    kept[mid] ^= 0x40;
    assert!(restore(&kept, &[&Lepton]).is_err());
}
