//! commonty-games-box promises: a game server's files open only in their
//! place, and a backup is taken only in whole pieces.
use commonty_games_box::{check_piece, open, seal, PIECE};
use serde_json::json;

#[test]
fn a_sealed_game_file_opens_only_with_its_key_in_its_place() {
    let key = [3u8; 32];
    let sealed = seal(&key, b"server-1/game.json", b"{\"world\":1}");
    assert_eq!(open(&key, b"server-1/game.json", &sealed).unwrap(), b"{\"world\":1}");
    assert!(open(&key, b"server-2/game.json", &sealed).is_err());
    assert!(open(&[4u8; 32], b"server-1/game.json", &sealed).is_err());
    assert!(open(&key, b"server-1/game.json", &sealed[..30]).is_err());
}

#[test]
fn a_backup_piece_is_taken_only_whole_and_the_total_never_changes() {
    let b64 = |n: usize| commonty_compute_box::qmp::b64(&vec![7u8; n]);
    let total = PIECE + 10;
    let mut seen = None;
    let (bytes, last) = check_piece(&json!({"total": total, "bytes_b64": b64(PIECE as usize), "end": false}), 0, &mut seen).unwrap();
    assert_eq!((bytes.len() as u64, last), (PIECE, false));
    assert!(check_piece(&json!({"total": total, "bytes_b64": b64(10), "end": true}), PIECE, &mut seen).unwrap().1);
    assert!(check_piece(&json!({"total": total + 1, "bytes_b64": b64(10), "end": true}), PIECE, &mut seen).is_err());
    let mut fresh = None;
    assert!(check_piece(&json!({"total": total, "bytes_b64": b64(5), "end": false}), 0, &mut fresh).is_err());
    assert!(check_piece(&json!({"total": 3u64 << 30, "bytes_b64": b64(1), "end": false}), 0, &mut None).is_err());
}
