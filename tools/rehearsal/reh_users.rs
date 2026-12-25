// the rehearsal's users service, on this machine, its state carried over a stop
use commonty_accounts_worker::local::serve_at;
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use ed25519_dalek::SigningKey;
use std::sync::{Arc, Mutex};

fn main() {
    let admin = std::env::args().nth(1).unwrap();
    let mut s = Service::new([5; 32], vec![std::fs::read_to_string(admin).unwrap().trim().to_string()]);
    s.set_names_key(SigningKey::from_bytes(&[91; 32]));
    s.set_mail(Some(MailSide { names: SigningKey::from_bytes(&[91; 32]), users: SigningKey::from_bytes(&[92; 32]), link_origin: "https://commonty.org".into() }));
    let s = Arc::new(Mutex::new(s));
    serve_at("127.0.0.1:7001", s.clone()).unwrap();
    commonty_accounts_worker::local::pump_forever(s, "http://127.0.0.1:7002".into());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
