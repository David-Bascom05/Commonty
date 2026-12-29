//! A file split so that no part is larger than asked
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{album, parted, save, Arrangement, Part, Photo, Placed};
use support::{objects, open, table};

// a picture that is about this large as a file, as noise does not pack
fn noise(bytes: usize) -> Photo {
    let mut seed = bytes as u32;
    let wide = (bytes / 100) as u32;
    let dots: Vec<u8> = (0..wide * 100).map(|_| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 24) as u8 }).collect();
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode(&dots, wide, 100, image::ExtendedColorType::L8).unwrap();
    Photo::read(&out, &Cancel::new()).unwrap()
}
fn part(d: &Document, p: &Part) -> usize {
    let n = d.pages(&Cancel::new()).unwrap().len();
    let to = Arrangement::placed(n, (p.from..p.to).map(|page| Placed { page, quarters: 0 }).collect()).unwrap();
    save(d, &to, &Cancel::new()).unwrap().data().len()
}

#[test]
fn each_part_has_as_many_pages_as_fit_and_all_pages_are_in_one() {
    let sizes = [30, 30, 30, 90, 10, 10, 10, 10, 10, 10, 10, 200, 50, 40].map(|k| noise(k * 1000));
    let d = open(album(&sizes, &Cancel::new()).unwrap().data().to_vec());
    for most in [35_000, 100_000, 130_000, 260_000] {
        let all = parted(&d, most, 99, &Cancel::new()).unwrap();
        assert_eq!((all[0].from, all.last().unwrap().to), (0, sizes.len()));
        assert!(all.windows(2).all(|w| w[0].to == w[1].from));
        for p in &all {
            assert_eq!(p.bytes, part(&d, p), "as large as it is saved");
            assert!(p.bytes <= most || p.to - p.from == 1, "{most}: {p:?}");
            if p.bytes <= most && p.to < sizes.len() {
                assert!(part(&d, &Part { to: p.to + 1, ..*p }) > most, "{most}: one page more fits {p:?}");
            }
        }
    }
    assert_eq!(parted(&d, 100_000, 3, &Cancel::new()).unwrap().len(), 3, "not looked for further");
}

#[test]
fn a_file_that_is_small_enough_is_one_part() {
    let d = open(table(&objects(5)));
    let bytes = d.data().len();
    assert_eq!(parted(&d, bytes, 99, &Cancel::new()).unwrap(), [Part { from: 0, to: 5, bytes }]);
    // and where nothing fits, each page is one
    assert_eq!(parted(&d, 1, 99, &Cancel::new()).unwrap().iter().map(|p| (p.from, p.to)).collect::<Vec<_>>(), [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)]);
}
