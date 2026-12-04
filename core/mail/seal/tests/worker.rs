// A message the mail Worker's hold sealed (workers/mail/fixture.mjs) opens
// here, its summary believed as the hold's.
use commonty_mail::open::{open_mail, Me, Origin};
use commonty_mail::sealed::Sealed;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn the_holds_sealing_opens_here() {
    let f: serde_json::Value = serde_json::from_str(include_str!("from-worker.json")).unwrap();
    let sealed = Sealed::decode(&unhex(f["sealed"].as_str().unwrap())).unwrap();
    let secret = [0x42u8; 32];
    let public = commonty_mail::sealed::public_of(&secret).unwrap();
    let hold = ed25519_dalek::SigningKey::from_bytes(&[0x33; 32])
        .verifying_key()
        .to_bytes();
    let ann = vec!["ann".to_string()];
    let o = open_mail(
        &secret,
        &sealed,
        &Me {
            public,
            addresses: &ann,
            hold_keys: &[hold],
        },
        |_| vec![],
    )
    .unwrap();
    assert_eq!(o.origin, Origin::Outside);
    assert_eq!(sealed.head.gen, 5);
    assert_eq!(o.summary.subject, "from the worker");
    assert_eq!(o.summary.checks.dkim, "pass");
    assert_eq!(
        o.raw,
        (0..3000u32)
            .map(|i| ((i * 13) % 256) as u8)
            .collect::<Vec<_>>()
    );
    // the same with a hold key the device does not know: unverified
    let o = open_mail(
        &secret,
        &sealed,
        &Me {
            public,
            addresses: &ann,
            hold_keys: &[],
        },
        |_| vec![],
    )
    .unwrap();
    assert_eq!(o.origin, Origin::Unverified);
    assert_eq!(o.summary.checks.dkim, "");
}
