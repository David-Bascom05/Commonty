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

// A JPEG kept in Lepton's form read by range (files-drive.md, What storage
// needs for it): decoded whole once, checked against its hash, and every
// range served from memory is the original's bytes
#[test]
fn a_lepton_jpeg_reads_by_range_as_its_original() {
    use commonty_photos_core::kept::Original;
    let kept = keep(BASELINE, &[&Lepton]);
    assert_eq!(head(&kept).unwrap().0, ID);
    let mut reads = 0;
    let mut read = |at: u64, n: u64| {
        reads += 1;
        kept.get(at as usize..(at + n) as usize).map(<[u8]>::to_vec).ok_or_else(|| "past the end".to_string())
    };
    let o = Original::open(&mut read, kept.len() as u64, &[&Lepton]).unwrap();
    assert_eq!(o.len(), BASELINE.len() as u64);
    let len = BASELINE.len() as u64;
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..500 {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        let start = s % (len + 10);
        let n = (s >> 32) % (len / 2 + 1);
        let end = (start + n).min(len) as usize;
        let want = BASELINE.get(start as usize..end).unwrap_or_default();
        assert_eq!(o.read(&mut read, start, n).unwrap(), want, "{start}+{n}");
    }
    assert_eq!(reads, 2, "the kept form is read once, then served from memory");
    // a damaged Lepton form never opens
    let mut bad = kept.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0x40;
    let mut read = |at: u64, n: u64| Ok(bad[at as usize..(at + n) as usize].to_vec());
    assert!(Original::open(&mut read, kept.len() as u64, &[&Lepton]).is_err());
}
