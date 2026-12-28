use commonty_storage_convert::{read_frame, write_frame, Kind, Order, MOST_FRAME};

#[test]
fn an_order_round_trips_and_refuses_damage() {
    let o = Order { to: [1; 32], owner: [2; 32], device: [3; 32], at: 1_700_000_000, nonce: [4; 16], container: "mkv".into(),
        from_ms: 61_500, height: 720, kbps: 2500, copy: 3, burn: 2, skip: 64, total: 1 << 30, space: false, file: vec![9; 1000] };
    let wire = o.encode(&[7; 64]);
    let (back, sig) = Order::decode(&wire).unwrap();
    assert_eq!((back, sig), (o.clone(), [7; 64]));
    // every cut and every extra byte refused, never a panic
    for n in 0..wire.len() { assert!(Order::decode(&wire[..n]).is_err(), "cut at {n}"); }
    assert!(Order::decode(&[wire.clone(), vec![0]].concat()).is_err());
    // what is signed names every field
    let mut other = o.clone();
    other.from_ms += 1;
    assert_ne!(other.signed_bytes(), o.signed_bytes());
    let mut other = o.clone();
    other.file[999] = 0;
    assert_ne!(other.signed_bytes(), o.signed_bytes());
}

#[test]
fn frames_are_bounded() {
    let mut b = Vec::new();
    write_frame(&mut b, Kind::Piece, b"abc").unwrap();
    write_frame(&mut b, Kind::End, b"").unwrap();
    let mut r = std::io::Cursor::new(b.clone());
    assert_eq!(read_frame(&mut r).unwrap(), Some((Kind::Piece, b"abc".to_vec())));
    assert_eq!(read_frame(&mut r).unwrap(), Some((Kind::End, vec![])));
    assert_eq!(read_frame(&mut r).unwrap(), None);
    assert!(read_frame(&mut std::io::Cursor::new(&b[..6])).is_err(), "cut short");
    let mut huge = vec![Kind::Piece as u8];
    huge.extend_from_slice(&((MOST_FRAME + 1) as u32).to_be_bytes());
    assert!(read_frame(&mut std::io::Cursor::new(huge)).is_err(), "never sized past the bound");
    assert!(read_frame(&mut std::io::Cursor::new(vec![99, 0, 0, 0, 0])).is_err(), "not a kind");
    assert!(write_frame(&mut Vec::new(), Kind::Piece, &vec![0; MOST_FRAME + 1]).is_err());
}
