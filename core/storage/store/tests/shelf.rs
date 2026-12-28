// A TV's shelf (docs/design/tv.md, Threats): what a box can do to it
use commonty_storage::shelf::{ShelfKey, LIST, MOST};

fn key() -> ShelfKey {
    ShelfKey::from_bytes([7; 32])
}

#[test]
fn an_item_and_the_list_come_back_and_say_nothing_to_a_box() {
    let k = key();
    let i = k.item(b"Zabriskie Point").unwrap();
    assert_eq!(k.open_item(&i.name, &i.bytes).unwrap(), b"Zabriskie Point");
    let l = k.seal_list(3, b"Zabriskie Point").unwrap();
    assert_eq!(k.open_list(&l, 0).unwrap(), (3, b"Zabriskie Point".to_vec()));
    for b in [&i.bytes, &l] {
        assert!(!b.windows(6).any(|w| w == b"Zabris"));
    }
    // the same thing has the same name here, and another on another TV's shelf
    assert_eq!(k.item(b"Zabriskie Point").unwrap().name, i.name);
    assert_ne!(ShelfKey::from_bytes([8; 32]).name(b"Zabriskie Point"), i.name);
    // two titles of nearly the same length are the same size to a box
    assert_eq!(k.item(&[1; 1000]).unwrap().bytes.len(), k.item(&[1; 1001]).unwrap().bytes.len());
}

#[test]
fn nothing_stands_in_anothers_place() {
    let k = key();
    let (a, b) = (k.item(b"a").unwrap(), k.item(b"b").unwrap());
    assert!(k.open_item(&a.name, &b.bytes).is_err(), "another item");
    assert!(k.open_item(LIST, &a.bytes).is_err());
    let list = k.seal_list(1, b"a").unwrap();
    assert!(k.open_item(LIST, &list).is_err(), "the list as an item");
    assert!(k.open_list(&a.bytes, 0).is_err(), "an item as the list");
    assert!(ShelfKey::from_bytes([8; 32]).open_item(&a.name, &a.bytes).is_err(), "another TV's");
    let note = k.seal_note(b"a").unwrap();
    assert_eq!(k.open_note(&note).unwrap(), b"a");
    assert!(k.open_list(&note, 0).is_err() && k.open_note(&list).is_err() && k.open_note(&a.bytes).is_err(), "a note is only a note");
    assert!(ShelfKey::from_bytes([8; 32]).open_note(&note).is_err(), "another TV's note");
    for at in 0..a.bytes.len() {
        let mut bent = a.bytes.clone();
        bent[at] ^= 1;
        assert!(k.open_item(&a.name, &bent).is_err(), "byte {at}");
    }
    for cut in 0..a.bytes.len() {
        assert!(k.open_item(&a.name, &a.bytes[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn an_older_list_is_refused() {
    let k = key();
    let (old, new) = (k.seal_list(4, b"with it").unwrap(), k.seal_list(5, b"without it").unwrap());
    let (seen, _) = k.open_list(&new, 0).unwrap();
    assert!(k.open_list(&old, seen).is_err());
    assert!(k.open_list(&new, seen).is_ok(), "the same one again");
}

#[test]
fn what_is_too_large_is_neither_written_nor_read() {
    let k = key();
    assert!(k.item(&vec![0; MOST]).is_err());
    assert!(k.open_list(&vec![0; MOST + 1], 0).is_err());
}
