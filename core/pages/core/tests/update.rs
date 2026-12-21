use commonty_pages_core::access::{Kind, Level};
use commonty_pages_core::layout::*;
use commonty_pages_core::update::*;
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;

struct Rec {
    levels: BTreeMap<DeviceKey, (Level, Kind)>,
    revoked: BTreeMap<DeviceKey, u64>,
}
impl Record for Rec {
    fn level_at(&self, d: &DeviceKey, _at: u64) -> Option<(Level, Kind)> {
        self.levels.get(d).copied()
    }
    fn revoked_at(&self, d: &DeviceKey) -> Option<u64> {
        self.revoked.get(d).copied()
    }
}

const DOC: DocId = [7; 16];

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

fn rec(entries: &[(u8, Level, Kind)]) -> Rec {
    Rec {
        levels: entries.iter().map(|(n, l, k)| (key(*n).verifying_key().to_bytes(), (*l, *k))).collect(),
        revoked: BTreeMap::new(),
    }
}

fn own(n: u8) -> Vec<u64> {
    vec![peer_id(&key(n).verifying_key().to_bytes(), &DOC)]
}

#[test]
fn an_editors_update_is_taken() {
    let r = rec(&[(1, Level::Edit, Kind::Person)]);
    let s = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(1));
    assert_eq!(check(&s, &DOC, b"ops", &Read { peers: &own(1), creates_pages: true }, &r), Ok(()));
}

// T4: comment access writes comments and never the page
#[test]
fn comment_access_writes_comments_and_never_the_page() {
    let r = rec(&[(2, Level::Comment, Kind::Person)]);
    let page = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(2));
    assert_eq!(check(&page, &DOC, b"ops", &Read { peers: &own(2), creates_pages: false }, &r), Err(Refusal::BelowLevel));
    let c = seal(DOC, DocKind::Comments, 1, 10, b"thread", &key(2));
    assert_eq!(check(&c, &DOC, b"thread", &Read { peers: &own(2), creates_pages: false }, &r), Ok(()));
    // and a commenter's ticket covers comment objects only
    let k = [3u8; 32];
    let d = key(2).verifying_key().to_bytes();
    assert!(comment_ticket_covers(&comment_name(&k, &DOC, &d, 1)));
    assert!(!comment_ticket_covers(&update_name(&k, &DOC, &d, 1)));
    assert!(!comment_ticket_covers(&snapshot_name(&k, &DOC, &[0; 32])));
}

// T5: an update carrying another device's peer ID is refused whole
#[test]
fn an_update_forging_another_devices_edits_is_refused() {
    let r = rec(&[(1, Level::Edit, Kind::Person), (2, Level::Edit, Kind::Person)]);
    let s = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(2));
    let mut peers = own(2);
    peers.extend(own(1));
    assert_eq!(check(&s, &DOC, b"ops", &Read { peers: &peers, creates_pages: false }, &r), Err(Refusal::ForeignPeer));
}

#[test]
fn peer_ids_differ_by_device_and_document_and_fit_53_bits() {
    let a = key(1).verifying_key().to_bytes();
    let b = key(2).verifying_key().to_bytes();
    assert_ne!(peer_id(&a, &DOC), peer_id(&b, &DOC));
    assert_ne!(peer_id(&a, &DOC), peer_id(&a, &[8; 16]));
    assert!(peer_id(&a, &DOC) < 1 << 53);
}

// T6 (the part before the engine): oversized, swapped or altered bodies and
// bad signatures never reach the engine
#[test]
fn altered_oversized_or_misaddressed_updates_never_reach_the_engine() {
    let r = rec(&[(1, Level::Edit, Kind::Person)]);
    let read = Read { peers: &own(1), creates_pages: false };
    let s = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(1));
    assert_eq!(check(&s, &DOC, b"opz", &read, &r), Err(Refusal::BodyMismatch));
    assert_eq!(check(&s, &[9; 16], b"ops", &read, &r), Err(Refusal::WrongDoc));
    let mut bad = s.clone();
    bad.header.seq = 2;
    assert_eq!(check(&bad, &DOC, b"ops", &read, &r), Err(Refusal::BadSignature));
    let big = vec![0u8; MAX_UPDATE + 1];
    let s = seal(DOC, DocKind::Page, 1, 10, &big, &key(1));
    assert_eq!(check(&s, &DOC, &big, &read, &r), Err(Refusal::TooLarge));
}

// T19: a guest's new page is refused even with edit access
#[test]
fn a_guests_new_page_is_refused() {
    let r = rec(&[(3, Level::Edit, Kind::Guest)]);
    let s = seal(DOC, DocKind::Sidebar, 1, 10, b"ops", &key(3));
    assert_eq!(check(&s, &DOC, b"ops", &Read { peers: &own(3), creates_pages: true }, &r), Err(Refusal::GuestCreates));
    assert_eq!(check(&s, &DOC, b"ops", &Read { peers: &own(3), creates_pages: false }, &r), Ok(()));
}

// T20: a revoked device's updates from the revoke on are refused
#[test]
fn a_revoked_devices_later_updates_are_refused() {
    let mut r = rec(&[(4, Level::Edit, Kind::Person)]);
    r.revoked.insert(key(4).verifying_key().to_bytes(), 20);
    let read = Read { peers: &own(4), creates_pages: false };
    let before = seal(DOC, DocKind::Page, 1, 19, b"a", &key(4));
    let after = seal(DOC, DocKind::Page, 2, 20, b"b", &key(4));
    assert_eq!(check(&before, &DOC, b"a", &read, &r), Ok(()));
    assert_eq!(check(&after, &DOC, b"b", &read, &r), Err(Refusal::AfterRevoke));
    let stranger = seal(DOC, DocKind::Page, 1, 19, b"a", &key(5));
    assert_eq!(check(&stranger, &DOC, b"a", &Read { peers: &own(5), creates_pages: false }, &r), Err(Refusal::NotListed));
}

// T1 (names): a box sees neither the document nor the device in a name
#[test]
fn names_say_nothing_of_the_document_or_device() {
    let k = [3u8; 32];
    let d = key(1).verifying_key().to_bytes();
    let n = update_name(&k, &DOC, &d, 5);
    assert!(!n.contains(&hexs(&DOC)) && !n.contains(&hexs(&d)));
    assert_ne!(n, update_name(&[4; 32], &DOC, &d, 5));
    assert!(n.starts_with(&doc_prefix(&k, &DOC)));
}

fn hexs(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn a_device_flushes_after_two_quiet_seconds_or_ten_busy_ones() {
    let mut f = Flusher::default();
    assert!(!f.due(0));
    f.edited(1000);
    assert!(!f.due(2999));
    assert!(f.due(3000));
    let mut f = Flusher::default();
    for t in (0..=10_000).step_by(500) {
        f.edited(t);
        if t < 10_000 {
            assert!(!f.due(t), "{t}");
        }
    }
    assert!(f.due(10_000));
    f.flushed();
    assert!(!f.must_now());
    assert!(f.session_over(10_000 + SESSION_IDLE_MS));
}

#[test]
fn covered_updates_stay_thirty_days_after_a_snapshot() {
    assert!(!should_compact(200, COMPACT_BYTES));
    assert!(should_compact(201, 0));
    assert!(!may_delete_covered(1000, 1000 + KEEP_COVERED_MS - 1));
    assert!(may_delete_covered(1000, 1000 + KEEP_COVERED_MS));
}
