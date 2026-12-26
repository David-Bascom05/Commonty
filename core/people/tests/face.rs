//! A name and picture shown to friends: what is kept of what a person chose,
//! what a friend's device refuses, and that the longest of both fit one item.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use commonty_people::face::*;
use commonty_people::item::{Item, Say, MOST_TEXT};
use proptest::prelude::*;

// 96 by 96
const PLAIN: &str = "/9j/4AAQSkZJRgABAQAAAAAAAAD/2wBDABQODxIPDRQSEBIXFRQYHjIhHhwcHj0sLiQySUBMS0dARkVQWnNiUFVtVkVGZIhlbXd7gYKBTmCNl4x9lnN+gXz/2wBDARUXFx4aHjshITt8U0ZTfHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHz/wAARCABgAGADASIAAhEBAxEB/8QAFwABAQEBAAAAAAAAAAAAAAAAAAIBBf/EABUQAQEAAAAAAAAAAAAAAAAAAAAR/8QAFgEBAQEAAAAAAAAAAAAAAAAAAAQG/8QAFREBAQAAAAAAAAAAAAAAAAAAABL/2gAMAwEAAhEDEQA/AOVSppUkNZSqVNKQUqlTSkFKpU0pBSqVNKQUqlTSkFMpU0quE1qpU0pBaqVNKQWqlTSkFqpU0pBaqVNKQWmlZSq4S02lZSkFNpWUpBTaVlKQU2lZSkFNpWUpBSaVgrhNTaVgQU2lYEFNpWBBTaVgQU2lYEFJpU0qqEtKpU0pBSqVNKQUqlTSkFKpU0pBSqVNKQUylTSq4TUqlTSkFKpU0pBSqVNKQUqlTSkFKpU0pBT/2Q==";
const PROGRESSIVE: &str = "/9j/4AAQSkZJRgABAQAAAAAAAAD/2wBDAAMCAgICAgMCAgIDAwMDBAYEBAQEBAgGBgUGCQgKCgkICQkKDA8MCgsOCwkJDRENDg8QEBEQCgwSExIQEw8QEBD/2wBDAQMDAwQDBAgEBAgQCwkLEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBD/wgARCABgAGADAREAAhEBAxEB/8QAFgABAQEAAAAAAAAAAAAAAAAAAAMH/8QAFwEBAQEBAAAAAAAAAAAAAAAAAAUGCP/aAAwDAQACEAMQAAABzfHdRAAAAACVOeAAAAAJU5wAAAAAjTngAAAACVOcAAAAAJVJwAAAAAjTngAAAACVOcAAAAAJU5wAAAAAlTngAAAACVOcAAAAAI05wAAAAA//xAAVEAEBAAAAAAAAAAAAAAAAAAAAEf/aAAgBAQABBQKqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqr/xAAVEQEBAAAAAAAAAAAAAAAAAAAAE//aAAgBAwEBPwGqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqr/xAAVEQEBAAAAAAAAAAAAAAAAAAAAE//aAAgBAgEBPwGSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSKKKKKKKKKKKKSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSST/xAAUEAEAAAAAAAAAAAAAAAAAAABw/9oACAEBAAY/AhD/xAAUEAEAAAAAAAAAAAAAAAAAAABw/9oACAEBAAE/IRAAAAAAAAAAAAAAAAAAAAAAAAD/2gAMAwEAAgADAAAAELbbbbbZJJJJJCSSSSSdtttttttttttiSSSSSZJJJJJLbbbbbSSSSSSQAAAAACSSSSSf/wD/AP8A/wD/xAAXEQEBAQEAAAAAAAAAAAAAAABxADBg/9oACAEDAQE/EO4AAAAAAAAAAAAAAAAAAAAUpSlKUpSlLUAD/8QAFxEBAQEBAAAAAAAAAAAAAAAAcQBAMP/aAAgBAgEBPxDp/wDmMYxjGMYxjpAA/wDzGMYxjGMYx6gAGMYxjGMYxjp//AAMYxjGMYxjHSAAAB//xAAXEAEBAQEAAAAAAAAAAAAAAAAAcRFg/9oACAEBAAE/EOsAAAAAAAAAAAAAAAAAApSlKUpSlKUwwwwwwwwwwwwpSlKUpSlKU//Z";
const WIDER: &str = "/9j/4AAQSkZJRgABAQAAAAAAAAD/2wBDAAMCAgICAgMCAgIDAwMDBAYEBAQEBAgGBgUGCQgKCgkICQkKDA8MCgsOCwkJDRENDg8QEBEQCgwSExIQEw8QEBD/2wBDAQMDAwQDBAgEBAgQCwkLEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBD/wAARCABgAGEDAREAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAj/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFgEBAQEAAAAAAAAAAAAAAAAAAAcJ/8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAAwDAQACEQMRAD8AnRDGqYAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAD//Z";

fn has(b64: &str, part: &[u8]) -> bool {
    STANDARD.decode(b64).unwrap().windows(part.len()).any(|w| w == part)
}

#[test]
fn a_picture_keeps_nothing_but_the_picture() {
    assert!(has(PLAIN, b"JFIF"));
    for p in [PLAIN, PROGRESSIVE] {
        // where it was taken, as a camera notes it
        let mut noted = STANDARD.decode(p).unwrap();
        noted.splice(2..2, [&[0xff, 0xe1, 0, 14][..], b"Exif\0\0GPS 1\0", &[0xff, 0xfe, 0, 7], b"taken"].concat());
        // and something after its end
        noted.extend_from_slice(b"and more");
        let kept = picture(&[STANDARD.encode(noted)]).unwrap();
        for beside in [&b"Exif"[..], b"GPS", b"taken", b"JFIF", b"more"] {
            assert!(!has(&kept, beside));
        }
        // what is kept is taken as it is by a friend
        let f = Face { name: "Ann".into(), picture: kept };
        assert_eq!(parse(&text(&f).unwrap()), Some(f));
        assert_eq!(parse(&text(&Face { picture: p.into(), ..Default::default() }).unwrap()), None, "with something beside it");
    }
}

#[test]
fn the_first_that_fits_is_kept_and_nothing_that_is_no_small_jpeg() {
    let small = picture(&[PLAIN.into()]).unwrap();
    // the same with a long table again and again: too long
    let mut long = STANDARD.decode(&small).unwrap();
    long.splice(2..2, [[0xffu8, 0xdb, 1, 0].to_vec(), vec![0; 254]].concat().repeat(12));
    assert_eq!(picture(&[STANDARD.encode(&long), "no base64".into(), PLAIN.into()]), Ok(small.clone()));
    let mut large = STANDARD.decode(&small).unwrap();
    let frame = large.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    large[frame + 5..frame + 9].copy_from_slice(&[0xff; 4]);
    let cut = STANDARD.encode(&STANDARD.decode(&small).unwrap()[..200]);
    for no in [WIDER, &STANDARD.encode(large), &STANDARD.encode(long), &cut, "", "iVBORw0KGgo=", "PHN2Zz4="] {
        assert!(picture(&[no.into()]).is_err(), "{no}");
        assert!(no.is_empty() || parse(&text(&Face { picture: no.into(), ..Default::default() }).unwrap()).is_none());
    }
}

#[test]
fn a_name_is_one_line_with_nothing_hidden_in_it() {
    assert_eq!(name("  Ann \n\t Lee\u{202e}\u{200b} ").unwrap(), "Ann Lee");
    assert_eq!(name("\u{200b} \u{3164}").unwrap(), "");
    assert_eq!(name("Zo\u{eb} \u{5c0f}\u{6797}").unwrap(), "Zo\u{eb} \u{5c0f}\u{6797}");
    assert!(name(&"a".repeat(MOST_NAME)).is_ok() && name(&"a".repeat(MOST_NAME + 1)).is_err());
    for odd in ["Ann\u{202e}", "Ann\nLee", " Ann", &"a".repeat(MOST_NAME + 1)] {
        assert_eq!(parse(&serde_json::to_vec(&Face { name: odd.into(), picture: String::new() }).unwrap()), None, "{odd:?}");
    }
    assert_eq!(parse(b"{\"name\":\"Ann\",\"site\":\"x\"}"), None);
    // both taken away is something to say too
    assert_eq!(parse(&text(&Face::default()).unwrap()), Some(Face::default()));
}

#[test]
fn the_longest_name_and_picture_fit_one_item() {
    for c in ["\"", "\\", "\u{1f600}"] {
        let f = Face { name: c.repeat(MOST_NAME), picture: STANDARD.encode([0xff; MOST_PICTURE]) };
        let t = text(&f).unwrap();
        assert!(t.len() <= MOST_TEXT, "{} with {c:?}", t.len());
        let item = Item { from: [1; 32], to: [2; 32], id: [5; 16], at: 9, say: Say::Face(*blake3::hash(&t).as_bytes()) };
        let mail = crypto_box::SecretKey::from_bytes([7; 32]).public_key();
        assert!(item.seal_with(&t, mail.as_bytes(), &[3; 32], &|_| [0; 64]).is_ok());
        assert!(item.seal(mail.as_bytes(), &[3; 32], &|_| [0; 64]).is_err(), "without what it names");
    }
}

proptest! {
    #[test]
    fn a_strangers_bytes_never_break_it(mut p in proptest::collection::vec(any::<u8>(), 0..400), at in 0usize..600, b in any::<u8>()) {
        let _ = parse(&p);
        let _ = picture(&[STANDARD.encode(&p)]);
        p.splice(..0, [0xff, 0xd8]);
        let _ = picture(&[STANDARD.encode(&p)]);
        let mut real = STANDARD.decode(PLAIN).unwrap();
        let n = real.len();
        real[at % n] = b;
        if let Ok(kept) = picture(&[STANDARD.encode(real)]) {
            prop_assert_eq!(picture(std::slice::from_ref(&kept)), Ok(kept.clone()));
        }
    }
}
