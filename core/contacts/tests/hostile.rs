//! Files made to break the reader (docs/design/contacts.md, Threats)
use commonty_contacts::*;
use std::time::{Duration, Instant};

// a small generator of our own, the same on every run
struct Seed(u64);

impl Seed {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn within_bounds(r: &Read) {
    assert!(r.people.len() <= MOST_PEOPLE && r.left_out.len() <= 1_000);
    for p in &r.people {
        assert!(p.ways.len() <= MOST_WAYS && p.groups.len() <= MOST_GROUPS && p.more.len() <= MOST_MORE && p.picture.len() <= MOST_PICTURE);
        for s in [&p.name, &p.given, &p.family, &p.org, &p.role, &p.note, &p.uid].into_iter().chain(p.ways.iter().map(|w| &w.value)).chain(&p.groups) {
            assert!(s.len() <= MOST_VALUE && !s.chars().any(|c| c.is_control() && c != '\n'), "{s:?}");
        }
        assert!(!p.name.contains('\n'));
    }
}

#[test]
fn pieces_of_cards_in_any_order_never_break_it_and_go_out_as_they_came_in() {
    const PIECES: &[&[u8]] = &[
        b"BEGIN:VCARD", b"END:VCARD", b"\r\n", b"\n", b"\r", b" ", b"\t", b"FN", b"N", b"ADR", b"TEL", b"EMAIL", b"PHOTO", b"BDAY", b"NOTE", b"UID", b"AGENT:", b"item1.", b"way0.", b"X-ABLabel",
        b"CATEGORIES", b";TYPE=HOME", b";ENCODING=b", b";ENCODING=QUOTED-PRINTABLE", b";CHARSET=x", b"=C3=", b"=", b":", b";", b",", b"\\", b"\\n", b"\"", b"abc", b"/9j/", b"--0230", b"19900309", b"\xff", b"\xc3", b"\0", "é日".as_bytes(), b"tel:", b"data:;base64,",
    ];
    let mut seed = Seed(0x5eed);
    for _ in 0..20_000 {
        let mut file: Vec<u8> = b"BEGIN:VCARD\nFN:A\n".to_vec();
        for _ in 0..seed.below(40) {
            file.extend_from_slice(PIECES[seed.below(PIECES.len())]);
        }
        file.extend_from_slice(b"\nEND:VCARD\n");
        let r = read(&file);
        within_bounds(&r);
        // once in, a second time out and in changes nothing
        let twice = read(write(&r.people).as_bytes());
        assert_eq!(twice.people, r.people, "{:?}\n{}", String::from_utf8_lossy(&file), write(&r.people));
        assert_eq!(twice.left_out, []);
    }
}

#[test]
fn a_file_made_large_in_one_place_takes_no_longer_than_it_is() {
    let big = |what: &str, n: usize| what.repeat(n);
    for (name, body) in [
        ("groups on one line", format!("CATEGORIES:{}", (0..300_000).map(|i| format!("g{i},")).collect::<String>())),
        ("labels", (0..100_000).map(|i| format!("i{i}.TEL:{i}\ni{i}.X-ABLabel:x\n")).collect()),
        ("notes", big("NOTE:words\n", 200_000)),
        ("folded", format!("NOTE:{}", big("a\n ", 500_000))),
        ("soft breaks", format!("NOTE;ENCODING=QUOTED-PRINTABLE:{}", big("=\n", 500_000))),
        ("params", format!("TEL{}:1", big(";TYPE=x", 300_000))),
        ("cards inside", big("AGENT:\nBEGIN:VCARD\n", 100_000)),
        ("begun", big("BEGIN:VCARD\n", 300_000)),
        ("escapes", format!("NOTE:{}", big("\\;", 1_000_000))),
    ] {
        let file = format!("BEGIN:VCARD\nFN:Ann\n{body}\nEND:VCARD\n");
        let from = Instant::now();
        within_bounds(&read(file.as_bytes()));
        assert!(from.elapsed() < Duration::from_secs(20), "{name}: {:?}", from.elapsed());
    }
}

#[test]
fn a_card_inside_a_card_is_nobodys_and_one_without_an_end_hides_none() {
    let names = |file: &str| read(file.as_bytes()).people.into_iter().map(|p| (p.name, p.ways.len())).collect::<Vec<_>>();
    assert_eq!(names("BEGIN:VCARD\nFN:Ann\nAGENT:\nBEGIN:VCARD\nFN:Helper\nTEL:9\nEND:VCARD\nTEL:1\nEND:VCARD\n"), [("Ann".into(), 1)]);
    assert_eq!(names("BEGIN:VCARD\nFN:Ann\nAGENT:\nBEGIN:VCARD\nFN:Helper\nEND:VCARD\nBEGIN:VCARD\nFN:Bob\nEND:VCARD\n"), [("Bob".into(), 0)]);
    assert_eq!(names("BEGIN:VCARD\nFN:Ann\nBEGIN:VCARD\nFN:Bob\nEND:VCARD\n"), [("Bob".into(), 0)]);
}

#[test]
fn a_kept_line_begins_no_card_and_a_name_no_line() {
    let ann = Person { name: "Ann\r\nEND:VCARD".into(), more: "END:VCARD\nBEGIN:VCARD\nFN:Eve\nno line\nNICKNAME:Annie".into(), ..Person::default() };
    let file = write(&[ann]);
    assert_eq!((file.matches("\r\nEND:VCARD").count(), file.matches("BEGIN:VCARD").count(), file.contains("Eve"), file.contains("\r\nNICKNAME:Annie\r\n")), (1, 1, false, true), "{file}");
}

#[test]
fn a_picture_that_is_only_pointed_to_stays_a_line() {
    let r = read(b"BEGIN:VCARD\nFN:Ann\nPHOTO;VALUE=uri:https://tracker.example/a.jpg\nEND:VCARD\n");
    assert_eq!((r.people[0].picture.len(), r.people[0].more.as_str()), (0, "PHOTO;VALUE=uri:https://tracker.example/a.jpg"));
}
