//! Pages turned, taken out and put in another order, saved and read again
mod support;
use commonty_pdf::{Cancel, Document, RevisionKind};
use commonty_pdf_edit::{save, Arrangement, Refused};
use support::{objects, open, shown, stream, table};

fn both(n: usize) -> [Vec<u8>; 2] {
    [table(&objects(n)), stream(&objects(n))]
}

fn saved(d: &Document, a: &Arrangement) -> Document {
    let new = save(d, a, &Cancel::new()).unwrap();
    if a.pages().len() == shown(d).len() {
        assert!(new.data().starts_with(d.data()), "the original bytes are first, unchanged");
    } else {
        assert_eq!(new.revisions().len(), 1, "written anew, with nothing before it");
    }
    // what the caller keeps is bytes: they are opened anew here
    open(new.data().to_vec())
}

fn page(n: usize, turn: i32) -> (String, i32) {
    (format!("Page {n}"), turn)
}

#[test]
fn a_page_turned() {
    for f in both(5) {
        let d = open(f);
        let mut a = Arrangement::of(5);
        assert!(a.rotate(0, 1) && a.rotate(3, -2) && a.rotate(1, 4));
        // the fourth is turned by its node already
        assert_eq!(shown(&saved(&d, &a)), [page(1, 90), page(2, 0), page(3, 0), page(4, 270), page(5, 90)]);
    }
}

#[test]
fn a_page_taken_out() {
    for f in both(5) {
        let d = open(f);
        let mut a = Arrangement::of(5);
        assert!(a.delete(1));
        assert_eq!(shown(&saved(&d, &a)), [page(1, 0), page(3, 0), page(4, 90), page(5, 90)]);
    }
}

#[test]
fn pages_in_another_order_keep_what_their_node_gave_them() {
    for f in both(7) {
        let d = open(f);
        let mut a = Arrangement::of(7);
        assert!(a.reorder(6, 0) && a.reorder(1, 4));
        let new = saved(&d, &a);
        assert_eq!(shown(&new), [page(7, 0), page(2, 0), page(3, 0), page(4, 90), page(1, 0), page(5, 90), page(6, 90)]);
        let wide: Vec<f64> = new.pages(&Cancel::new()).unwrap().iter().map(|p| p.media_box[2]).collect();
        assert_eq!(wide, [302.0, 300.0, 300.0, 301.0, 300.0, 301.0, 301.0]);
    }
}

#[test]
fn the_update_is_in_the_files_own_kind_and_keeps_its_name() {
    for (f, kind) in both(4).into_iter().zip([RevisionKind::Table, RevisionKind::Stream]) {
        let d = open(f);
        let mut a = Arrangement::of(4);
        a.reorder(0, 1);
        let moved = saved(&d, &a);
        a.delete(0);
        let without = saved(&d, &a);
        for (new, kinds) in [(moved, vec![kind, kind]), (without, vec![kind])] {
            assert_eq!(new.revisions().iter().map(|r| r.kind).collect::<Vec<_>>(), kinds);
            assert_eq!(new.title().as_deref(), Some("Pages (ours)"));
            let id = |d: &Document| d.dict_get(d.trailer(), "ID").unwrap().as_array().unwrap().to_vec();
            assert_eq!(id(&new)[0], id(&d)[0]);
            assert_ne!(id(&new)[1], id(&d)[1]);
        }
    }
}

#[test]
fn the_last_page_stays_and_places_that_are_not_there_change_nothing() {
    let mut a = Arrangement::of(1);
    assert!(!a.delete(0) && !a.delete(1) && !a.rotate(1, 1) && !a.reorder(0, 1) && !a.reorder(1, 0));
    assert_eq!(a, Arrangement::of(1));
}

#[test]
fn nothing_to_save_and_changes_for_another_file_are_refused() {
    let d = open(table(&objects(3)));
    let c = Cancel::new();
    assert_eq!(save(&d, &Arrangement::of(3), &c).err(), Some(Refused::Unchanged));
    assert_eq!(save(&d, &Arrangement::of(4), &c).err(), Some(Refused::OtherFile));
    let mut a = Arrangement::of(3);
    a.delete(0);
    c.stop();
    assert_eq!(save(&d, &a, &c).err(), Some(Refused::Pdf(commonty_pdf::Error::Cancelled)));
}

// a small generator of its own: the same run every time
struct Dice(u64);
impl Dice {
    fn up_to(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
fn any_changes_saved_one_on_another_read_back() {
    let mut dice = Dice(0x5eed);
    for round in 0..40 {
        let n = 2 + dice.up_to(9);
        let first = both(n)[round % 2].clone();
        let mut d = open(first);
        for _ in 0..3 {
            let mut want = shown(&d);
            let mut a = Arrangement::of(want.len());
            for _ in 0..4 {
                let (at, to, turn) = (dice.up_to(want.len()), dice.up_to(want.len()), dice.up_to(4) as i32);
                match dice.up_to(3) {
                    0 => {
                        assert!(a.rotate(at, turn));
                        want[at].1 = (want[at].1 + 90 * turn) % 360;
                    }
                    1 if want.len() > 1 => {
                        assert!(a.delete(at));
                        want.remove(at);
                    }
                    _ => {
                        assert!(a.reorder(at, to));
                        let p = want.remove(at);
                        want.insert(to, p);
                    }
                }
            }
            if a == Arrangement::of(shown(&d).len()) {
                continue;
            }
            d = saved(&d, &a);
            assert_eq!(shown(&d), want);
        }
    }
}
