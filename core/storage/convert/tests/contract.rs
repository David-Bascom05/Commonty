//! What a box's piece server, its converter and a device lean on: frames and
//! orders round trip and refuse damage, and only a real video container has
//! a demuxer.
use commonty_storage_convert::{burn_of, demuxer, head, parse_range, range_body, split_id, with_id, Order, Start, HEAD, NO_BURN};

#[test]
fn only_real_video_containers_have_a_demuxer() {
    for c in ["mkv", "MP4", "webm", "avi", "ts", "mov"] {
        assert!(demuxer(c).is_some(), "{c}");
    }
    for c in ["", "concat", "hls", "m3u8", "m3u", "image2", "lavfi", "data", "file", "mkv "] {
        assert!(demuxer(c).is_none(), "{c}");
    }
}

#[test]
fn burn_bytes_mean_one_thing_each() {
    assert_eq!(burn_of(NO_BURN), None);
    assert_eq!(burn_of(3), Some(3));
    assert_eq!(burn_of(200), Some(31));
}

#[test]
fn converter_frames_round_trip_and_refuse_damage() {
    let s = Start { container: "mkv".into(), from_ms: 61_500, height: 720, kbps: 2500, total: 1 << 33, copy: 1, burn: NO_BURN };
    let wire = s.encode();
    assert_eq!(Start::decode(&wire).unwrap(), s);
    for n in 0..wire.len() { assert!(Start::decode(&wire[..n]).is_err(), "cut at {n}"); }
    assert!(Start::decode(&[wire, vec![0]].concat()).is_err());
    let r = range_body(7, 1 << 40, 4096);
    assert_eq!(parse_range(&r).unwrap(), (7, 1 << 40, 4096));
    assert!(parse_range(&r[..r.len() - 1]).is_err() && parse_range(&[r.clone(), vec![1]].concat()).is_err());
    assert_eq!(split_id(&with_id(9, b"abc")).unwrap(), (9, &b"abc"[..]));
    assert!(split_id(&[1, 2, 3]).is_err());
}

#[test]
fn an_orders_head_names_its_box_owner_and_device() {
    let o = Order { to: [1; 32], owner: [2; 32], device: [3; 32], at: 1, nonce: [4; 16], container: "mp4".into(),
        from_ms: 0, height: 1080, kbps: 4000, copy: 0, burn: NO_BURN, skip: 0, total: 10, space: false, file: vec![5; 8] };
    let wire = o.encode(&[6; 64]);
    assert_eq!(head(&wire[..HEAD]).unwrap(), ([1; 32], [2; 32], [3; 32]));
    assert!(head(&wire[..HEAD - 1]).is_err());
    let mut wrong = wire.clone();
    wrong[0] ^= 1;
    assert!(head(&wrong).is_err() && Order::decode(&wrong).is_err());
}
