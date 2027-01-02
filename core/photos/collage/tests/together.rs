//! One collage made by several: nothing anyone did is lost, and everyone
//! has the same one in the end.
use commonty_photos_collage::*;
use commonty_photos_core::recipe::Rect;
use std::collections::BTreeSet;

fn photos(n: u64) -> Vec<Fresh> {
    (0..n).map(|i| Fresh { photo: format!("{:012x}{:052x}", i + 1, 0), w: if i % 3 == 0 { 3000 } else { 4000 }, h: 3000, taken: 1_780_000_000 + i as i64 * 3600, favourite: false,
        faces: Vec::<Rect>::new(), seen: Seen { score: 1.0, color: "#336699".into(), focus: (0.5, 0.5) }, ..Fresh::default() }).collect()
}
const ALL: &dyn Fn(&str) -> bool = &|_| true;

/// A person: their book, and the collage their window has.
struct Hand { by: &'static str, book: Book, had: Option<Collage>, now: Collage }
impl Hand {
    fn new(by: &'static str, from: &Book) -> Hand { let c = from.collage(ALL).unwrap(); Hand { by, book: from.clone(), had: Some(c.clone()), now: c } }
    fn saves(&mut self, at: i64) { self.book.set(self.had.as_ref(), &self.now, self.by, at).unwrap(); self.looks(); }
    fn hears(&mut self, other: &Hand) { self.book.join(&other.book); }
    fn looks(&mut self) { let c = self.book.collage(ALL).unwrap(); self.had = Some(c.clone()); self.now = c; }
}
fn begun(all: &[Fresh]) -> (Book, String) {
    let c = Collage::new("Us", Size::px(1080.0, 1350.0), Some("birthday"), all, 1000).unwrap();
    let mut b = Book::default();
    assert!(b.set(None, &c, "ann", 1000).unwrap());
    let page = c.pages[0].id.clone();
    // what was written is what is read
    let mut got = b.collage(ALL).unwrap();
    (got.changed, got.other) = (c.changed, c.other.clone());
    assert_eq!(got, c);
    // and nothing changed is nothing written
    let c = b.collage(ALL).unwrap();
    assert!(!b.set(Some(&c), &c, "ann", 1001).unwrap());
    assert_eq!(Book::read(&b.bytes().unwrap(), 2000).unwrap(), b);
    (b, page)
}

#[test]
fn two_at_once_lose_nothing_and_the_later_of_the_same_is_shown() {
    let all = photos(12);
    let (b, page) = begun(&all[..8]);
    let (mut ann, mut ravi) = (Hand::new("ann", &b), Hand::new("ravi", &b));
    let out = ann.now.pages[0].tiles[1].id.clone();
    ann.now.change(&Change::Add { page: page.clone() }, &all[8..10], None, 1010).unwrap();
    ann.now.title = "First".into();
    ann.now.pages[0].pieces[0].at.x = 0.25;
    ravi.now.change(&Change::Add { page: page.clone() }, &all[10..], None, 1012).unwrap();
    ravi.now.change(&Change::Remove { page: page.clone(), tile: out.clone() }, &[], None, 1012).unwrap();
    ravi.now.title = "Second".into();
    ann.saves(1011);
    ravi.saves(1012);
    ann.hears(&ravi);
    ravi.hears(&ann);
    ann.looks();
    ravi.looks();
    assert_eq!(ann.now, ravi.now);
    let c = &ann.now;
    assert_eq!((c.title.as_str(), c.pages[0].pieces[0].at.x, c.pages[0].tiles.len()), ("Second", 0.25, 11));
    assert!(c.pages[0].tile(&out).is_none() && all[8..].iter().all(|p| c.photos().contains(p.photo.as_str())));
    assert_eq!(cells(&c.pages[0], c.size.aspect()).len(), 11, "each has its place");
}

#[test]
fn what_one_takes_away_stays_if_another_worked_on_it_unseen_and_goes_if_not() {
    let all = photos(6);
    let (b, page) = begun(&all);
    let (mut ann, mut ravi) = (Hand::new("ann", &b), Hand::new("ravi", &b));
    let (one, two) = (ann.now.pages[0].tiles[0].id.clone(), ann.now.pages[0].tiles[1].id.clone());
    // ravi worked on it first, by the clock too; ann had not seen it
    ravi.now.pages[0].tile_mut(&one).unwrap().view = Some(View { x: 0.5, y: 0.5, zoom: 2.0 });
    ravi.saves(1010);
    for t in [&one, &two] { ann.now.change(&Change::Remove { page: page.clone(), tile: t.clone() }, &[], None, 1020).unwrap(); }
    // (it came to her device meanwhile, not to her window)
    ann.hears(&ravi);
    ann.saves(1020);
    let kept = ann.now.pages[0].tile(&one).expect("ravi's work is there").clone();
    assert!(kept.view.unwrap().zoom == 2.0 && kept.photo == all[0].photo);
    assert!(ann.now.pages[0].tile(&two).is_none());
    // now she has seen it, and it goes
    ann.now.change(&Change::Remove { page: page.clone(), tile: one.clone() }, &[], None, 1030).unwrap();
    ann.saves(1030);
    ravi.hears(&ann);
    ravi.looks();
    assert!(ravi.now.pages[0].tile(&one).is_none());
    // put there again, it is new: nothing of the one before is on it
    ravi.now.change(&Change::Add { page }, &all[..1], None, 1040).unwrap();
    ravi.saves(1040);
    assert!(ravi.now.pages[0].tile(&one).unwrap().view.is_none());
}

#[test]
fn whoever_hears_whom_in_whatever_order_all_have_the_same_in_the_end() {
    for seed in 1..40u64 {
        let mut d = seed * 0x9E37_79B9;
        let mut dice = |n: usize| { d ^= d << 13; d ^= d >> 7; d ^= d << 17; (d >> 16) as usize % n };
        let all = photos(40);
        let (b, page) = begun(&all[..5]);
        let mut hands = [Hand::new("ann", &b), Hand::new("ravi", &b), Hand::new("li", &b)];
        let (mut next, mut out) = (5, BTreeSet::new());
        for step in 0..30 {
            let who = dice(3);
            // each has a clock of their own
            let at = 1100 + step + [0, -40, 25][who];
            let h = &mut hands[who];
            match dice(5) {
                0 | 1 if next < all.len() => { h.now.change(&Change::Add { page: page.clone() }, &all[next..next + 1], None, at).unwrap(); next += 1; }
                2 if h.now.pages[0].tiles.len() > 2 => { let t = h.now.pages[0].tiles[dice(h.now.pages[0].tiles.len())].clone(); out.insert(t.photo.clone()); h.now.change(&Change::Remove { page: page.clone(), tile: t.id }, &[], None, at).unwrap(); }
                3 => h.now.title = format!("{step}"),
                _ => h.now.change(&Change::Shuffle { page: page.clone() }, &[], None, at).unwrap(),
            }
            h.saves(at);
            let (a, b) = (dice(3), dice(3));
            if a != b { let other = Hand { by: "", book: hands[b].book.clone(), had: None, now: hands[b].now.clone() }; hands[a].hears(&other); if dice(2) == 0 { hands[a].looks(); } }
        }
        let books: Vec<Book> = hands.iter().map(|h| h.book.clone()).collect();
        let fold = |order: [usize; 4]| { let mut b = Book::default(); for i in order { b.join(&books[i]); } b };
        let (one, two) = (fold([0, 1, 2, 0]), fold([2, 1, 0, 2]));
        assert_eq!(one, two, "{seed}");
        let c = one.collage(ALL).unwrap();
        for p in all[..next].iter().filter(|p| !out.contains(&p.photo)) { assert!(c.photos().contains(p.photo.as_str()), "{seed}: a photo nobody took out is gone"); }
        assert_eq!(cells(&c.pages[0], c.size.aspect()).len(), c.pages[0].tiles.len());
    }
}

#[test]
fn what_somebody_writes_by_hand_breaks_nothing_and_shows_no_photo_that_is_not_there() {
    let all = photos(4);
    let (b, page) = begun(&all);
    let text = String::from_utf8(b.bytes().unwrap()).unwrap();
    // from next year: not the latest for a year
    let bad: Book = Book::read(text.replace("\"at\":1000", "\"at\":99999999").as_bytes(), 1000).unwrap();
    assert!(bad.collage(ALL).is_err());
    let mut mine = b.clone();
    mine.join(&bad);
    assert_eq!(mine, b);
    // parts that are none, a photo with nothing to it, names of any kind
    for (path, to) in [("pages/p1/tiles/x/view", "3"), ("pages/p1/gap", "\"wide\""), ("pages/p1/tiles", "{}"), ("pages", "7"), ("a/b", "1"), ("//", "1"), ("pages/p1", "{}"), ("size", "1")] {
        let other = Book::read(format!("{{\"parts\":{{\"{path}\":{{\"at\":1005,\"by\":\"x\",\"to\":{to}}}}}}}").as_bytes(), 1005).unwrap();
        let mut j = b.clone();
        j.join(&other);
        if let Ok(c) = j.collage(ALL) { c.check().unwrap(); }
    }
    // a photo with values that can't be: it alone is left out
    let tile = b.collage(ALL).unwrap().pages[0].tiles[1].id.clone();
    let mut j = b.clone();
    j.join(&Book::read(format!("{{\"parts\":{{\"pages/{page}/tiles/{tile}/score\":{{\"at\":1005,\"by\":\"x\",\"to\":-5}}}}}}").as_bytes(), 1005).unwrap());
    let c = j.collage(ALL).unwrap();
    assert!(c.pages[0].tiles.len() == 3 && c.pages[0].tile(&tile).is_none());
    // a photo that left the album is left out, and back when it is
    let gone = all[1].photo.clone();
    let c = b.collage(&|p| p != gone).unwrap();
    assert!(!c.photos().contains(gone.as_str()) && c.pages[0].tiles.len() == 3 && c.pages[0].id == page);
    // what somebody saves of it then takes that photo from nobody
    let mut h = b.clone();
    let mut to = c.clone();
    to.title = "Three".into();
    h.set(Some(&c), &to, "li", 1010).unwrap();
    assert!(h.collage(ALL).unwrap().photos().contains(gone.as_str()));
}
