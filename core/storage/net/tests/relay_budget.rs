// A fleet in mid-update (2026-12-20, the 0.45 to 0.46 rollout): a new box
// whose peers are still on the old version reaches them only through the
// Cloudflare relay. However often its repair asks, the relay sees at most
// the box's hourly budget, and none at all while the relay answers 5xx; and
// a book handed by an old box (no rooms, no declines) still gives the new
// box its peers' own addresses, so it does not need the relay at all.
use commonty_storage::keys::KeySigner;
use commonty_storage_net::reach::Book;
use commonty_storage_net::remote::{RemoteStore, Route, RELAY};
use commonty_storage_net::wire::Op;
use ed25519_dalek::SigningKey;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// the storage Worker's relay as an old peer leaves it: every frame counted,
// answered with `status`
fn relay(status: u16) -> (String, Arc<AtomicUsize>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let count = count.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = vec![0u8; 1 << 16];
                let _ = s.read(&mut buf);
                count.fetch_add(1, Ordering::SeqCst);
                let body = b"not a box's answer";
                let _ = write!(s, "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = s.write_all(body);
            });
        }
    });
    (url, seen)
}

fn store(url: &str) -> RemoteStore {
    let me: Arc<dyn KeySigner> = Arc::new(SigningKey::from_bytes(&[1; 32]));
    RemoteStore::new([2; 32], me, vec![Route::Relay(url.to_string())])
}

#[test]
fn a_new_box_among_old_ones_keeps_the_cloudflare_relay_within_its_budget() {
    RELAY.set_per_hour(50);
    // the relay failing: one frame, then it is left alone
    RELAY.reset();
    let (url, seen) = relay(503);
    let s = store(&url);
    for _ in 0..1000 {
        assert!(s.call(Op::Free, "", 0, 0, vec![]).is_err());
    }
    assert_eq!(seen.load(Ordering::SeqCst), 1, "a failing relay asked again");
    // the relay answering, but nothing a box signed (an old peer): at most
    // the hour's budget, however hard repair tries
    RELAY.reset();
    let (url, seen) = relay(200);
    let s = store(&url);
    for _ in 0..1000 {
        assert!(s.call(Op::Get, "o/00/pieces/x", 0, 0, vec![]).is_err());
    }
    assert!(seen.load(Ordering::SeqCst) <= 50, "{} frames through the relay", seen.load(Ordering::SeqCst));
    let (sent, refused) = RELAY.used();
    assert!(sent <= 50 && refused >= 900, "{sent} sent, {refused} refused");
}

// what an old box hands out as its book: records with addresses and a
// relay, and none of the parts this version added
#[test]
fn an_old_boxs_book_still_gives_its_peers_addresses() {
    use commonty_storage_net::arbiter::addrs_message;
    use ed25519_dalek::Signer;
    let k = SigningKey::from_bytes(&[3; 32]);
    let key = k.verifying_key().to_bytes();
    let t = commonty_storage_net::wire::now();
    let addrs = vec!["http://192.168.1.21:7480".to_string(), "udp://192.168.1.21:7481".to_string()];
    let old = serde_json::json!({
        "records": [{ "key": hex::encode(key), "addrs": addrs, "addrs_at": t,
                      "addrs_sig": hex::encode(Signer::sign(&k, addrs_message(&key, t, &addrs).as_bytes()).to_bytes()) }],
        "homes": [],
        "named": [],
    });
    let book = Book::from_json(&old, &[0; 32], t);
    assert_eq!(book.records[&key].addrs, addrs);
    assert!(book.records[&key].room.is_none() && book.declines.is_empty());
    // and what this version hands out an old box reads as before: the same
    // keys it knew, beside the new ones
    let v = book.to_json();
    assert_eq!(v["records"][0]["addrs"], serde_json::json!(addrs));
}
