// A fleet in mid-update (2026-12-20, the 0.45 to 0.46 rollout): a new box
// whose peers are still on the old version reaches them only through the
// Cloudflare relay. However often its repair asks, the relay sees at most
// the box's budget (relay_budget.rs, BOX's rule), none at all while the
// relay answers 5xx, and a box the relay says is away is left alone without
// holding up the others; and a book handed by an old box (no rooms, no
// declines) still gives the new box its peers' own addresses, so it does
// not need the relay at all.
use commonty_storage::keys::KeySigner;
use commonty_storage_net::reach::Book;
use commonty_storage_net::relay_budget::{RelayBudget, BOX};
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::wire::Op;
use ed25519_dalek::SigningKey;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// the storage Worker's relay as an old peer leaves it: every frame counted,
// answered with `status`
fn relay(status: u16) -> (String, Arc<AtomicUsize>) {
    relay_for(move |_| status)
}

// the same, each frame's answer chosen by the path it was sent to (which
// names the box it is for)
fn relay_for(answer: impl Fn(&str) -> u16 + Send + Sync + 'static) -> (String, Arc<AtomicUsize>) {
    let answer = Arc::new(answer);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (count, answer) = (count.clone(), answer.clone());
            std::thread::spawn(move || {
                let mut s = s;
                let head = whole_request(&mut s);
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                count.fetch_add(1, Ordering::SeqCst);
                let status = answer(&path);
                let body = b"not a box's answer";
                let _ = write!(s, "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = s.write_all(body);
            });
        }
    });
    (url, seen)
}

// a request read to its end, however many parts it comes in, and its head:
// answered and closed with some of it unread, the sender may lose the answer
fn whole_request(s: &mut std::net::TcpStream) -> String {
    let (mut got, mut buf) = (Vec::new(), vec![0u8; 1 << 16]);
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        got.extend_from_slice(&buf[..n]);
        let head = got.windows(4).position(|w| w == b"\r\n\r\n").map(|at| String::from_utf8_lossy(&got[..at + 4]).to_string());
        let whole = head.as_ref().is_some_and(|h| {
            let len = h.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok());
            got.len() >= h.len() + len.unwrap_or(0)
        });
        if n == 0 || whole {
            return head.unwrap_or_default();
        }
    }
}

fn store(url: &str, to: [u8; 32], budget: &Arc<RelayBudget>) -> RemoteStore {
    let me: Arc<dyn KeySigner> = Arc::new(SigningKey::from_bytes(&[1; 32]));
    RemoteStore::new(to, me, vec![Route::Relay(url.to_string())]).with_budget(budget.clone())
}

#[test]
fn a_new_box_among_old_ones_keeps_the_cloudflare_relay_within_its_budget() {
    // the relay failing: one frame, then it is left alone
    let budget = Arc::new(RelayBudget::new(BOX));
    let (url, seen) = relay(503);
    let s = store(&url, [2; 32], &budget);
    for _ in 0..1000 {
        assert!(s.call(Op::Free, "", 0, 0, vec![]).is_err());
    }
    assert_eq!(seen.load(Ordering::SeqCst), 1, "a failing relay asked again");
    // the relay answering, but nothing a box signed (an old peer): at most
    // the minute's budget, however hard repair tries
    let budget = Arc::new(RelayBudget::new(BOX));
    let (url, seen) = relay(200);
    let s = store(&url, [2; 32], &budget);
    for _ in 0..1000 {
        assert!(s.call(Op::Get, "o/00/pieces/x", 0, 0, vec![]).is_err());
    }
    // the thousand tries may straddle one turn of the minute, never two
    let n = seen.load(Ordering::SeqCst);
    assert!(n <= BOX.minute as usize * 2, "{n} frames through the relay");
    let (sent, refused) = budget.counts();
    assert_eq!((sent, sent + refused), (n as u64, 1000), "every try is a frame counted or a refusal here");
    // one box away (the relay answers 502 for it): that box is left alone,
    // and frames for the others still go
    let budget = Arc::new(RelayBudget::new(BOX));
    let away_box = hex::encode([2u8; 32]);
    let (url, seen) = relay_for(move |path| if path.ends_with(&away_box) { 502 } else { 200 });
    let gone = store(&url, [2; 32], &budget);
    for _ in 0..100 {
        assert!(gone.call(Op::Free, "", 0, 0, vec![]).is_err());
    }
    assert_eq!(seen.load(Ordering::SeqCst), 1, "an away box asked again");
    let there = store(&url, [4; 32], &budget);
    for _ in 0..5 {
        let _ = there.call(Op::Free, "", 0, 0, vec![]);
    }
    assert_eq!(seen.load(Ordering::SeqCst), 6, "one away box held up the relay for the others");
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
