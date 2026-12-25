//! A file signed with our own key, and what its signatures say afterwards
mod support;
use commonty_pdf::{Cancel, Document, Error, Limits};
use commonty_pdf_edit::{mark, may_delete, save, sign, signatures, Arrangement, Change, Mark, Refused, Shape, State};
use support::{objects, open, shown, stream, table};

const WHEN: u64 = 1_772_366_400;

fn signed(d: &Document, who: &str) -> Document {
    let new = sign(d, who, WHEN, &Cancel::new()).unwrap();
    assert!(new.data().starts_with(d.data()), "the original bytes are first, unchanged");
    open(new.data().to_vec())
}
fn states(d: &Document) -> Vec<State> {
    signatures(d, &Cancel::new()).unwrap().list.iter().map(|s| s.state).collect()
}
fn noted(d: &Document) -> Document {
    let m = Mark { color: [255, 230, 109], shape: Shape::Note([20.0, 20.0]), text: "Later".into() };
    mark(d, &[(0, Change::On(m))], &Cancel::new()).unwrap()
}
fn place(b: &[u8], what: &str) -> usize {
    b.windows(what.len()).rposition(|w| w == what.as_bytes()).unwrap()
}

#[test]
fn a_signed_file_says_who_and_that_nothing_changed() {
    for f in [table(&objects(4)), stream(&objects(4))] {
        let d = open(f);
        assert!(signatures(&d, &Cancel::new()).unwrap().list.is_empty());
        let new = signed(&d, " Zoë Łucja Vale ");
        let s = signatures(&new, &Cancel::new()).unwrap().list;
        assert_eq!((s.len(), s[0].name.as_str(), s[0].day.as_deref(), s[0].state), (1, "Zoë Łucja Vale", Some("2026-03-01"), State::Whole));
        assert_eq!(shown(&new), shown(&d));
        // the longest name there can be, in the longest letters
        assert_eq!(states(&signed(&d, &"\u{10348}".repeat(100))), [State::Whole]);
    }
}

#[test]
fn the_day_is_the_clocks() {
    let d = open(table(&objects(1)));
    for (secs, day) in [(0, "1970-01-01"), (951_782_400, "2000-02-29"), (951_868_800, "2000-03-01"), (4_107_542_399, "2100-02-28"), (4_107_542_400, "2100-03-01"), (1_798_761_599, "2026-12-31"), (u64::MAX, "9999-12-31")] {
        let new = sign(&d, "Tom", secs, &Cancel::new()).unwrap();
        assert_eq!(signatures(&new, &Cancel::new()).unwrap().list[0].day.as_deref(), Some(day));
    }
}

#[test]
fn what_is_added_later_is_told_apart_from_what_is_changed() {
    let one = signed(&open(table(&objects(3))), "Tom Vale");
    let later = noted(&one);
    assert_eq!(states(&later), [State::Added]);
    // another signs on top
    let two = signed(&later, "Anna Berg");
    assert_eq!(states(&two), [State::Added, State::Whole]);
    // pages turned are an update too; one taken out says before that it breaks them
    let mut a = Arrangement::of(3);
    a.rotate(0, 1);
    assert_eq!(states(&save(&two, &a, &Cancel::new()).unwrap()), [State::Added, State::Added]);
    assert_eq!(may_delete(&two, &Cancel::new()), Ok(true));
}

#[test]
fn a_change_anywhere_under_a_signature_is_seen() {
    let whole = signed(&open(table(&objects(3))), "Tom Vale").data().to_vec();
    let c = Cancel::new();
    let (from, to) = (place(&whole, "/Contents <") + 10, place(&whole, ">\nendobj").min(whole.len()));
    let mut read = 0;
    for at in (0..whole.len()).filter(|i| !(from..to).contains(i)).step_by(7).chain(from + 1..from + 1200) {
        let mut b = whole.clone();
        b[at] = if b[at] == b'1' { b'2' } else { b'1' };
        let Ok(d) = Document::open(b, Limits::default(), &c) else { continue };
        let Ok(s) = signatures(&d, &c).map(|s| s.list) else { continue };
        read += s.len();
        // the padding after the signature is nobody's, and is looked at last
        assert!(s.iter().all(|s| s.state != State::Whole || at > from), "{at}: {s:?}");
    }
    assert!(read > 500, "{read}");
}

#[test]
fn a_signature_that_leaves_something_out_is_broken() {
    let whole = signed(&open(table(&objects(3))), "Tom Vale").data().to_vec();
    let at = place(&whole, "/ByteRange [") + 12;
    let end = at + whole[at..].iter().position(|b| *b == b']').unwrap();
    let real: Vec<usize> = std::str::from_utf8(&whole[at..end]).unwrap().split_whitespace().map(|n| n.parse().unwrap()).collect();
    let [_, a, b, c] = real[..] else { panic!() };
    for r in [[1, a - 1, b, c], [0, a - 40, b, c], [0, a, b + 40, c - 40], [0, a, b, c + 1], [0, a, b, 0], [0, b, a, c], [0, a, usize::MAX, 9]] {
        let new = format!("{:<1$}", format!("{} {} {} {}", r[0], r[1], r[2], r[3]), end - at);
        let mut f = whole.clone();
        f.splice(at..end, new.bytes());
        let s = Document::open(f, Limits::default(), &Cancel::new()).map(|d| states(&d));
        assert!(!matches!(s.as_deref(), Ok([State::Whole | State::Added])), "{r:?}");
    }
    // the file longer than what is signed
    let mut f = whole.clone();
    f.extend_from_slice(b"1 0 obj\n(x)\nendobj\n");
    assert_ne!(Document::open(f, Limits::default(), &Cancel::new()).map(|d| states(&d)), Ok(vec![State::Whole]));
}

#[test]
fn a_signature_of_any_bytes_is_read_without_harm() {
    let whole = signed(&open(table(&objects(1))), "Tom Vale").data().to_vec();
    let from = place(&whole, "/Contents <") + 11;
    let (mut seed, c) = (11u64, Cancel::new());
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for _ in 0..4000 {
        let mut b = whole.clone();
        for _ in 0..=next(4) {
            let at = from + next(900);
            b[at] = b"0123456789ABCDEF"[next(16)];
        }
        let d = Document::open(b.clone(), Limits::default(), &c).unwrap();
        let s = signatures(&d, &c).unwrap().list;
        assert!(s.len() == 1 && s[0].name.chars().count() <= 100);
        assert!(b == whole || s[0].state != State::Added);
    }
}

#[test]
fn what_cannot_be_signed_is_refused() {
    let d = open(table(&objects(1)));
    let no = |who: &str| sign(&d, who, WHEN, &Cancel::new()).err();
    for who in ["", "  ", "a\nb", "\u{202e}", &"x".repeat(101)] {
        assert_eq!(no(who), Some(Refused::TooMuch));
    }
    // stopped, and nothing was made
    let c = Cancel::new();
    c.stop();
    assert_eq!(sign(&d, "Tom", WHEN, &c).err(), Some(Refused::Pdf(Error::Cancelled)));
}

#[test]
fn every_signature_has_a_key_of_its_own() {
    let d = open(table(&objects(1)));
    // the certificate's key: the point after its curve's name
    let key = |d: &Document| {
        let b = d.data();
        let hex = "2A8648CE3D030107034200";
        let at = place(b, hex) + hex.len();
        b[at..at + 130].to_vec()
    };
    let (one, two) = (signed(&d, "Tom Vale"), signed(&d, "Tom Vale"));
    assert!(key(&one).starts_with(b"04") && key(&one) != key(&two));
}

#[test]
fn the_last_twenty_are_read_and_that_there_are_more_is_said() {
    let mut d = signed(&open(table(&objects(1))), "First");
    for i in 0..19 {
        d = signed(&d, &format!("Signer {i}"));
    }
    let s = signatures(&d, &Cancel::new()).unwrap();
    assert_eq!((s.list.len(), s.more, s.list[0].name.as_str()), (20, false, "First"));
    let s = signatures(&signed(&d, "Last"), &Cancel::new()).unwrap();
    assert_eq!((s.list.len(), s.more, s.list[0].name.as_str(), s.list[19].name.as_str()), (20, true, "Signer 0", "Last"));
    assert_eq!(s.list[19].state, State::Whole);
}
