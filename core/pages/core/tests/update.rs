use commonty_pages_core::access::{Kind, Level};
use commonty_pages_core::layout::*;
use commonty_pages_core::update::*;
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use std::collections::BTreeMap;

struct Rec {
    // each device's level from a position on
    levels: BTreeMap<DeviceKey, Vec<(u64, Level, Kind)>>,
    revoked: BTreeMap<DeviceKey, u64>,
    now: u64,
}
impl Record for Rec {
    fn level_at(&self, d: &DeviceKey, at: u64) -> Option<(Level, Kind)> {
        self.levels.get(d)?.iter().rev().find(|(from, _, _)| *from <= at).map(|(_, l, k)| (*l, *k))
    }
    fn revoked_at(&self, d: &DeviceKey) -> Option<u64> {
        self.revoked.get(d).copied()
    }
    fn now_at(&self) -> u64 {
        self.now
    }
}

const DOC: DocId = [7; 16];

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn dk(n: u8) -> DeviceKey {
    key(n).verifying_key().to_bytes()
}

fn rec(entries: &[(u8, Level, Kind)]) -> Rec {
    Rec { levels: entries.iter().map(|(n, l, k)| (dk(*n), vec![(0, *l, *k)])).collect(), revoked: BTreeMap::new(), now: 100 }
}

fn own(n: u8) -> Vec<u64> {
    vec![peer_id(&dk(n), &DOC)]
}

fn chk(s: &Signed, kind: DocKind, body: &[u8], peers: &[u64], creates: bool, r: &Rec) -> Result<(), Refusal> {
    check(s, &DOC, kind, body, &Read { peers, creates_pages: creates }, r, &Ledger::default())
}

#[test]
fn an_editors_update_is_taken() {
    let r = rec(&[(1, Level::Edit, Kind::Person)]);
    let s = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(1));
    assert_eq!(chk(&s, DocKind::Page, b"ops", &own(1), true, &r), Ok(()));
}

// T4: comment access writes comments and never the page
#[test]
fn comment_access_writes_comments_and_never_the_page() {
    let r = rec(&[(2, Level::Comment, Kind::Person)]);
    let page = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(2));
    assert_eq!(chk(&page, DocKind::Page, b"ops", &own(2), false, &r), Err(Refusal::BelowLevel));
    let c = seal(DOC, DocKind::Comments, 1, 10, b"thread", &key(2));
    assert_eq!(chk(&c, DocKind::Comments, b"thread", &own(2), false, &r), Ok(()));
    // and a commenter's ticket covers comment objects only
    let k = [3u8; 32];
    assert!(comment_ticket_covers(&comment_name(&k, &DOC, &dk(2), 1)));
    assert!(!comment_ticket_covers(&update_name(&k, &DOC, &dk(2), 1)));
    assert!(!comment_ticket_covers(&snapshot_name(&k, &DOC, &[0; 32])));
}

// T4: a commenter cannot label a page update as a comment: the receiver's
// own record of the document decides what it needs
#[test]
fn the_documents_real_kind_decides_not_the_header() {
    let r = rec(&[(2, Level::Comment, Kind::Person)]);
    let lie = seal(DOC, DocKind::Comments, 1, 10, b"ops", &key(2));
    assert_eq!(chk(&lie, DocKind::Page, b"ops", &own(2), false, &r), Err(Refusal::WrongKind));
    let r = rec(&[(1, Level::Edit, Kind::Person)]);
    let other = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(1));
    assert_eq!(chk(&other, DocKind::Sidebar, b"ops", &own(1), false, &r), Err(Refusal::WrongKind));
}

// T5: an update carrying another device's peer ID is refused whole
#[test]
fn an_update_forging_another_devices_edits_is_refused() {
    let r = rec(&[(1, Level::Edit, Kind::Person), (2, Level::Edit, Kind::Person)]);
    let s = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(2));
    let mut peers = own(2);
    peers.extend(own(1));
    assert_eq!(chk(&s, DocKind::Page, b"ops", &peers, false, &r), Err(Refusal::ForeignPeer));
}

#[test]
fn peer_ids_differ_by_device_and_document_and_fit_53_bits() {
    assert_ne!(peer_id(&dk(1), &DOC), peer_id(&dk(2), &DOC));
    assert_ne!(peer_id(&dk(1), &DOC), peer_id(&dk(1), &[8; 16]));
    assert!(peer_id(&dk(1), &DOC) < 1 << 53);
}

// T6 (the part before the engine): oversized, swapped or altered bodies and
// bad signatures never reach the engine
#[test]
fn altered_oversized_or_misaddressed_updates_never_reach_the_engine() {
    let r = rec(&[(1, Level::Edit, Kind::Person)]);
    let s = seal(DOC, DocKind::Page, 1, 10, b"ops", &key(1));
    assert_eq!(chk(&s, DocKind::Page, b"opz", &own(1), false, &r), Err(Refusal::BodyMismatch));
    let read = Read { peers: &own(1), creates_pages: false };
    assert_eq!(check(&s, &[9; 16], DocKind::Page, b"ops", &read, &r, &Ledger::default()), Err(Refusal::WrongDoc));
    let mut bad = s.clone();
    bad.header.seq = 2;
    assert_eq!(chk(&bad, DocKind::Page, b"ops", &own(1), false, &r), Err(Refusal::BadSignature));
    let big = vec![0u8; MAX_UPDATE + 1];
    let s = seal(DOC, DocKind::Page, 1, 10, &big, &key(1));
    assert_eq!(chk(&s, DocKind::Page, &big, &own(1), false, &r), Err(Refusal::TooLarge));
}

// T19: a guest's new page is refused even with edit access
#[test]
fn a_guests_new_page_is_refused() {
    let r = rec(&[(3, Level::Edit, Kind::Guest)]);
    let s = seal(DOC, DocKind::Sidebar, 1, 10, b"ops", &key(3));
    assert_eq!(chk(&s, DocKind::Sidebar, b"ops", &own(3), true, &r), Err(Refusal::GuestCreates));
    assert_eq!(chk(&s, DocKind::Sidebar, b"ops", &own(3), false, &r), Ok(()));
}

// T20: a revoked device's later updates are refused
#[test]
fn a_revoked_devices_later_updates_are_refused() {
    let mut r = rec(&[(4, Level::Edit, Kind::Person)]);
    let mut l = Ledger::default();
    let first = seal(DOC, DocKind::Page, 1, 10, b"a", &key(4));
    let read = Read { peers: &own(4), creates_pages: false };
    assert_eq!(check(&first, &DOC, DocKind::Page, b"a", &read, &r, &l), Ok(()));
    l.took(&first.header);
    r.revoked.insert(dk(4), 20);
    l.revoked(&dk(4));
    // backdated to before the revoke, with a new sequence number: refused
    let back = seal(DOC, DocKind::Page, 2, 19, b"b", &key(4));
    assert_eq!(check(&back, &DOC, DocKind::Page, b"b", &read, &r, &l), Err(Refusal::AfterRevoke));
    let after = seal(DOC, DocKind::Page, 3, 20, b"c", &key(4));
    assert_eq!(check(&after, &DOC, DocKind::Page, b"c", &read, &r, &l), Err(Refusal::AfterRevoke));
    let stranger = seal(DOC, DocKind::Page, 1, 19, b"a", &key(5));
    assert_eq!(chk(&stranger, DocKind::Page, b"a", &own(5), false, &r), Err(Refusal::NotListed));
}

// a device never claims a position older than one it already used, nor one
// the receiver has not reached
#[test]
fn positions_never_go_back_and_never_run_ahead() {
    let r = rec(&[(6, Level::Edit, Kind::Person)]);
    let mut l = Ledger::default();
    let read = Read { peers: &own(6), creates_pages: false };
    let ok = seal(DOC, DocKind::Page, 1, 40, b"y", &key(6));
    assert_eq!(check(&ok, &DOC, DocKind::Page, b"y", &read, &r, &l), Ok(()));
    l.took(&ok.header);
    l.took(&seal(DOC, DocKind::Page, 2, 60, b"z", &key(6)).header);
    let back = seal(DOC, DocKind::Page, 3, 40, b"w", &key(6));
    assert_eq!(check(&back, &DOC, DocKind::Page, b"w", &read, &r, &l), Err(Refusal::Backdated));
    let ahead = seal(DOC, DocKind::Page, 3, 101, b"v", &key(6));
    assert_eq!(check(&ahead, &DOC, DocKind::Page, b"v", &read, &r, &l), Err(Refusal::Ahead));
}

// a device lowered to view cannot write by naming a position from before,
// even one it never used
#[test]
fn a_lowered_device_cannot_write_at_an_old_position() {
    let mut r = rec(&[]);
    r.levels.insert(dk(6), vec![(0, Level::Edit, Kind::Person), (50, Level::View, Kind::Person)]);
    let l = Ledger::default();
    let read = Read { peers: &own(6), creates_pages: false };
    for at in [1, 40, 49, 50, 99] {
        let s = seal(DOC, DocKind::Page, 9, at, b"x", &key(6));
        assert_eq!(check(&s, &DOC, DocKind::Page, b"x", &read, &r, &l), Err(Refusal::BelowLevel), "at {at}");
    }
    // lowered to comment: comments still go through
    r.levels.insert(dk(6), vec![(0, Level::Edit, Kind::Person), (50, Level::Comment, Kind::Person)]);
    let c = seal(DOC, DocKind::Comments, 9, 20, b"c", &key(6));
    assert_eq!(check(&c, &DOC, DocKind::Comments, b"c", &read, &r, &l), Ok(()));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    // T20: whatever position, sequence number and content a revoked device
    // sends, nothing of it is taken
    #[test]
    fn a_revoked_device_gets_nothing_accepted(sent in 0u64..20, revoke in 1u64..100, at in 0u64..200, seq in 1u64..60, body in proptest::collection::vec(any::<u8>(), 0..32)) {
        let mut r = rec(&[(7, Level::Full, Kind::Person)]);
        r.now = 200;
        let mut l = Ledger::default();
        for q in 1..=sent {
            l.took(&seal(DOC, DocKind::Page, q, 0, b"old", &key(7)).header);
        }
        r.revoked.insert(dk(7), revoke);
        let s = seal(DOC, DocKind::Page, seq, at, &body, &key(7));
        let res = check(&s, &DOC, DocKind::Page, &body, &Read { peers: &own(7), creates_pages: false }, &r, &l);
        prop_assert_eq!(res, Err(Refusal::AfterRevoke));
        // and with the revoke known only from this receiver's own ledger
        r.revoked.clear();
        l.revoked(&dk(7));
        let res = check(&s, &DOC, DocKind::Page, &body, &Read { peers: &own(7), creates_pages: false }, &r, &l);
        prop_assert_eq!(res, Err(Refusal::AfterRevoke));
    }

    // a device lowered below edit gets no page content taken, at any position
    #[test]
    fn a_lowered_device_gets_no_content_accepted(lowered in 1u64..100, to in 0usize..2, at in 0u64..=100, seq in 1u64..60, creates: bool) {
        let mut r = rec(&[]);
        let level = [Level::View, Level::Comment][to];
        r.levels.insert(dk(8), vec![(0, Level::Full, Kind::Person), (lowered, level, Kind::Person)]);
        let s = seal(DOC, DocKind::Page, seq, at, b"edit", &key(8));
        let res = check(&s, &DOC, DocKind::Page, b"edit", &Read { peers: &own(8), creates_pages: creates }, &r, &Ledger::default());
        prop_assert_eq!(res, Err(Refusal::BelowLevel));
    }
}

// T1 (names): a box sees neither the document nor the device in a name
#[test]
fn names_say_nothing_of_the_document_or_device() {
    let k = [3u8; 32];
    let n = update_name(&k, &DOC, &dk(1), 5);
    assert!(!n.contains(&hexs(&DOC)) && !n.contains(&hexs(&dk(1))));
    assert_ne!(n, update_name(&[4; 32], &DOC, &dk(1), 5));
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

#[test]
fn packed_objects_read_back_and_still_check() {
    let r = rec(&[(1, Level::Edit, Kind::Person)]);
    let s = seal(DOC, DocKind::Database, 3, 10, b"rows", &key(1));
    let bytes = pack(&s, b"rows");
    let (back, body) = unpack(&bytes).unwrap();
    assert_eq!(back, s);
    assert_eq!(body, b"rows");
    assert_eq!(chk(&back, DocKind::Database, body, &own(1), false, &r), Ok(()));
    let mut cut = bytes.clone();
    cut.pop();
    assert!(unpack(&cut).is_err());
    // a flipped byte anywhere is refused by unpacking or by the check
    for i in 0..bytes.len() {
        let mut bad = bytes.clone();
        bad[i] ^= 1;
        if let Ok((s2, b2)) = unpack(&bad) {
            assert!(chk(&s2, DocKind::Database, b2, &own(1), false, &r).is_err(), "byte {i}");
        }
    }
}

proptest! {
    // the object reader takes untrusted bytes without panicking
    #[test]
    fn unpack_takes_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = unpack(&bytes);
        let mut framed = b"CPU1".to_vec();
        framed.extend_from_slice(&bytes);
        let _ = unpack(&framed);
    }
}
