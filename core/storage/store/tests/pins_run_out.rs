//! What a file being taken in pins against cleanup, on more than one device.
use commonty_storage::boxes::MemStore;
use commonty_storage::client::{take_reader, Client, TakeStep, PIN_FOR};
use std::path::Path;
use std::sync::Arc;

// two devices of one account over the same box
fn two(dir: &Path) -> (Client, Client) {
    let store = Arc::new(MemStore::new(1 << 30));
    let attach = |c: &mut Client| c.attach(100, "claimed", "home", "box", store.clone());
    let (mut a, key) = Client::init(&dir.join("a"), "a").unwrap();
    attach(&mut a);
    a.sync().unwrap();
    let mut b = Client::recover(&dir.join("b"), "b", &key).unwrap();
    attach(&mut b);
    for _ in 0..3 {
        b.sync().unwrap();
        a.sync().unwrap();
    }
    (a, b)
}

// Both sync while a file is being taken in, so both hear of what it pins, and
// each hands it to the other: a day on, no pin is left on either
#[test]
fn pins_of_a_file_taken_in_run_out_on_every_device() {
    let t = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(t.path());
    let mut data = vec![0u8; 12 << 20];
    blake3::Hasher::new().update(b"film").finalize_xof().fill(&mut data);
    let mut steps = 0;
    take_reader("film", &data[..], &mut |step: &mut TakeStep<'_>| {
        steps += 1;
        // after some of it is entered, before the end
        if steps == 5 {
            a.sync().unwrap();
            b.sync().unwrap();
            assert!(!b.cat.pins.is_empty(), "the other has not heard of the pins");
        }
        step(&mut a)
    })
    .unwrap();
    let ends = a.now() + PIN_FOR;
    // those that still hold stay
    for d in [&mut a, &mut b] {
        d.clock = Some(ends - 60);
        d.sync().unwrap();
    }
    assert!(!b.cat.pins.is_empty(), "a pin went before its time");
    for d in [&mut a, &mut b] {
        d.clock = Some(ends + 60);
    }
    for _ in 0..3 {
        a.sync().unwrap();
        b.sync().unwrap();
    }
    assert_eq!((a.cat.pins.len(), b.cat.pins.len()), (0, 0), "pins left");
    assert_eq!(b.get("film").unwrap(), data);
}
