// Bytes and answers the Rust side makes, for the mail Worker's tests
// (workers/mail/worker.test.mjs): a message sealed here that the Worker's
// code must open, and the address rules run over many inputs and steps, which
// the Worker's copy of them must answer the same.
//   cargo run -p commonty-mail --example fixture > workers/mail/fixture.json
use commonty_mail::member::{hex, seal_for_member};
use commonty_mail::sealed::public_of;
use commonty_mail::summary::{seal_from_hold, Summary};
use commonty_mail_core::address::{kind, AddressKind};
use commonty_mail_core::directory::*;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

// a small fixed generator, so the file only changes when the rules do
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

const WORDS: [&str; 24] = [
    "ann",
    "bob",
    "cy",
    "old-ann",
    "eve",
    "shop.a1",
    "news.b2",
    "x.y",
    "a..b",
    "noalias",
    "Shop.A1",
    "a-.b",
    "a.b-",
    ".ab",
    "ab.",
    "a",
    "a--b",
    "a_b",
    "x.y.z",
    "1.2",
    "news.b2.c",
    "bank.zz",
    "dee",
    "z",
];

fn err(r: Result<(), Refusal>) -> Value {
    match r {
        Ok(()) => Value::Null,
        Err(e) => json!(match e {
            Refusal::NotAUsername => "NotAUsername",
            Refusal::NameTwice => "NameTwice",
            Refusal::NameMoved => "NameMoved",
            Refusal::NotAnAlias => "NotAnAlias",
            Refusal::Taken => "Taken",
            Refusal::TooMany => "TooMany",
            Refusal::TooManyToday => "TooManyToday",
            Refusal::NoSuchAlias => "NoSuchAlias",
            Refusal::NotYours => "NotYours",
        }),
    }
}

fn main() {
    let secret = [0x42u8; 32];
    let public = public_of(&secret).expect("key");
    let raw: Vec<u8> = (0..3000u32).map(|i| (i % 251) as u8).collect();
    let hold = SigningKey::from_bytes(&[0x33; 32]);
    let summary = Summary {
        to: "ann".into(),
        subject: "from rust".into(),
        ..Default::default()
    };
    let sealed = seal_from_hold(&public, 3, &summary, &raw, &hold).expect("seal");
    let device = SigningKey::from_bytes(&[0x17; 32]);
    let s = Summary {
        to: "bob".into(),
        subject: "hi".into(),
        ..Default::default()
    };
    let member =
        seal_for_member(&public, 3, &[0x18; 32], &device, s, b"hello bob").expect("member");

    let mut words: Vec<String> = WORDS.iter().map(|w| w.to_string()).collect();
    words.push("x".repeat(39));
    words.push("x".repeat(40));
    words.push(format!("{}.b", "x".repeat(61)));
    words.push(format!("{}.b", "x".repeat(62)));
    let kinds: Vec<Value> = words
        .iter()
        .map(|w| {
            let k = match kind(w.as_bytes()) {
                AddressKind::Username => "username",
                AddressKind::Alias => "alias",
                AddressKind::Neither => "neither",
            };
            json!([w, k])
        })
        .collect();

    let mut rng = Lcg(7);
    let mut runs = vec![];
    for _ in 0..40 {
        let mut d = new_directory();
        let mut steps = vec![];
        for _ in 0..30 {
            let a = rng.next(3) as u8;
            let w = WORDS[rng.next(WORDS.len() as u64) as usize];
            let (step, r) = match rng.next(4) {
                0 => {
                    let n = rng.next(5);
                    let names: Vec<(String, u8)> = (0..n)
                        .map(|_| (WORDS[rng.next(8) as usize].to_string(), rng.next(3) as u8))
                        .collect();
                    let r = take_names(
                        &mut d,
                        names
                            .iter()
                            .map(|(n, a)| Name {
                                name: n.as_bytes().to_vec(),
                                account: [*a; 32],
                            })
                            .collect(),
                    );
                    (
                        json!({"names": names.iter().map(|(n, a)| json!([n, a])).collect::<Vec<_>>()}),
                        r,
                    )
                }
                1 | 2 => {
                    let day = rng.next(2);
                    let r = make_alias(&mut d, &[a; 32], w.as_bytes(), day);
                    (json!({"make": w, "account": a, "day": day}), r)
                }
                _ => {
                    let on = rng.next(2) == 1;
                    let r = switch_alias(&mut d, &[a; 32], w.as_bytes(), on);
                    (json!({"switch": w, "account": a, "on": on}), r)
                }
            };
            let deliver: Vec<Value> = WORDS
                .iter()
                .map(
                    |w| match commonty_mail_core::directory::deliver(&d, w.as_bytes()) {
                        Some(k) => json!(k[0]),
                        None => Value::Null,
                    },
                )
                .collect();
            steps.push(json!({"step": step, "refused": err(r), "deliver": deliver}));
        }
        runs.push(json!(steps));
    }

    let nonces: Vec<Value> = [
        (0u64, false),
        (1, false),
        (1, true),
        (25, true),
        (0x0102030405060708, false),
    ]
    .iter()
    .map(|&(i, l)| {
        json!([
            i.to_string(),
            l,
            hex(&commonty_mail_core::stream::nonce(i, l))
        ])
    })
    .collect();
    let out = json!({
        "secret": hex(&secret),
        "public": hex(&public),
        "raw_len": raw.len(),
        "summary": String::from_utf8_lossy(&summary.encode()),
        "hold": hex(&hold.verifying_key().to_bytes()),
        "sealed": hex(&sealed.encode()),
        "member": {"sealed": hex(&member.encode()), "device": hex(&device.verifying_key().to_bytes())},
        "nonces": nonces,
        "words": WORDS,
        "kinds": kinds,
        "runs": runs,
    });
    println!("{}", serde_json::to_string(&out).expect("json"));
}
