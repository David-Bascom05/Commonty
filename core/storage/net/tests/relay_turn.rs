//! A rebuild's frame may wait minutes for its turn at the relay. It is signed
//! at its turn: a box refuses a request signed two minutes ago, and a rebuild
//! whose record was refused left a piece no record names
use commonty_storage::boxes::PieceStore;
use commonty_storage_net::relay_budget::{working, Caps, RelayBudget, Urgency, Work};
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::wire::{now, skip, Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::channel;
use std::sync::Arc;

#[test]
fn a_frame_that_waited_for_its_turn_is_signed_at_its_turn() {
    let (heard, frames) = channel();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let mut len = 0;
            let mut line = String::new();
            while r.read_line(&mut line).unwrap() > 0 && !line.trim().is_empty() {
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut frame = vec![0; len];
            r.read_exact(&mut frame).unwrap();
            let signed = Request::open(&frame).unwrap().0.time;
            heard.send(now() - signed).unwrap();
            (&s).write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap();
        }
    });
    skip(0); // from here on this process's clock goes ahead in place of waiting
    let signer = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
    let store = RemoteStore::new([0xaa; 32], signer, vec![Route::Relay(url)])
        .with_budget(Arc::new(RelayBudget::new(Caps { minute: 1, day: 100 })))
        .urgency(Urgency::Urgent);
    let start = now();
    for _ in 0..4 {
        let _ = working(Work::Rebuild(start + 3600), || store.free());
    }
    assert!(now() - start >= 120, "nothing waited");
    let old: Vec<u64> = frames.try_iter().collect();
    assert_eq!(old.len(), 4);
    assert!(old.iter().all(|s| *s <= 5), "signed so many seconds before they were sent: {old:?}");
}
