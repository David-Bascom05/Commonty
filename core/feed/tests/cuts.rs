// A follower across cuts of its link and restarts of its box
// (docs/design/feed.md, The box keeps the last signals): every change stored at
// the box reaches it as a signal, or the space as a `gap`. On a paused clock,
// the same scripts every run.

use commonty_feed::follow::Space;
use commonty_feed::{Event, Follower, FollowerConfig, Gate, Hub, ALPN};
use commonty_transport::mem::Hub as Switch;
use commonty_transport::{Conn, Error, Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use ed25519_dalek::{Signer, SigningKey};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Everyone;

impl Gate for Everyone {
    fn may_read(&self, _: &[u8; 32], _: &str, _: Option<&[u8; 32]>) -> bool {
        true
    }
    fn serves(&self, _: &str) -> bool {
        true
    }
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// the box's end: while cut it takes nobody
struct End {
    inner: Arc<dyn Transport>,
    cut: AtomicBool,
    conns: Mutex<Vec<Conn>>,
}

impl End {
    fn drop_all(&self) {
        for c in self.conns.lock().unwrap().drain(..) {
            c.close("the link dropped");
        }
    }
}

impl Transport for End {
    fn key(&self) -> NodeKey {
        self.inner.key()
    }
    fn addr(&self) -> NodeAddr {
        self.inner.addr()
    }
    fn dial<'a>(&'a self, to: &'a NodeAddr, alpn: &'a [u8]) -> Boxed<'a, Result<Conn, Error>> {
        self.inner.dial(to, alpn)
    }
    fn accept(&self) -> Boxed<'_, Option<Conn>> {
        Box::pin(async move {
            loop {
                let c = self.inner.accept().await?;
                if self.cut.load(Ordering::SeqCst) {
                    c.close("cut");
                    continue;
                }
                self.conns.lock().unwrap().push(c.clone());
                return Some(c);
            }
        })
    }
    fn close(&self) -> Boxed<'_, ()> {
        self.inner.close()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Change,
    Cut,
    Heal,
    Restart,
}

fn script(seed: u64, len: usize) -> Vec<Step> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            match x % 9 {
                0 => Step::Cut,
                1 | 2 => Step::Heal,
                3 => Step::Restart,
                _ => Step::Change,
            }
        })
        .collect()
}

async fn run(steps: &[Step]) {
    let (switch, roster) = (Switch::new(), Roster::new());
    let key = |b: u8| SigningKey::from_bytes(&[b; 32]);
    let nk = |k: &SigningKey| NodeKey(k.verifying_key().to_bytes());
    let (boxed, device) = (key(1), key(10));
    roster.set(nk(&boxed), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    roster.set(nk(&device), Peer { kind: Kind::Device, name: "phone".into(), owner: String::new() });
    let start = || {
        let inner: Arc<dyn Transport> = switch.node(nk(&boxed), roster.clone(), vec![ALPN.to_vec()]);
        let end = Arc::new(End { inner, cut: AtomicBool::new(false), conns: Mutex::default() });
        let hub = Hub::new(nk(&boxed), Arc::new(Everyone), None, None);
        let (h, e) = (hub.clone(), end.clone());
        let accept = tokio::spawn(async move {
            while let Some(c) = e.accept().await {
                tokio::spawn(h.clone().handle(c));
            }
        });
        (hub, end, accept)
    };
    let (mut hub, mut end, mut accept) = start();
    let space = format!("o/{}/", "01".repeat(32));
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (noted, signer) = (heard.clone(), device.clone());
    let cfg = FollowerConfig {
        me: device.verifying_key().to_bytes(),
        seal: [2; 32],
        push: vec![],
        sign: Arc::new(move |m| signer.sign(m).to_bytes()),
        readers: Arc::new(|_, _| None),
    };
    let _follower = Follower::start(
        &tokio::runtime::Handle::current(),
        switch.node(nk(&device), roster.clone(), vec![]),
        vec![NodeAddr::new(nk(&boxed))],
        vec![Space { prefix: space.clone(), reader: None }],
        cfg,
        Arc::new(move |e| {
            if matches!(e, Event::Changed { .. } | Event::Gap { .. }) {
                noted.lock().unwrap().push(e);
            }
        }),
    );
    // longer than the follower's longest wait between tries
    let settle = || tokio::time::sleep(Duration::from_secs(70));
    settle().await;
    let (mut changes, mut restarted) = (0, false);
    // how much had been heard when the latest change was made
    let mut before_latest = None;
    for (i, step) in steps.iter().chain([&Step::Heal]).enumerate() {
        match step {
            Step::Change => {
                before_latest = Some(heard.lock().unwrap().len());
                changes += 1;
                assert!(hub.stored(&format!("{space}index/laptop.{i}"), b"x"));
            }
            Step::Cut => {
                end.cut.store(true, Ordering::SeqCst);
                end.drop_all();
            }
            Step::Heal => end.cut.store(false, Ordering::SeqCst),
            Step::Restart => {
                accept.abort();
                end.drop_all();
                restarted = true;
                let cut = end.cut.load(Ordering::SeqCst);
                (hub, end, accept) = start();
                end.cut.store(cut, Ordering::SeqCst);
            }
        }
        settle().await;
        let up = !end.cut.load(Ordering::SeqCst);
        if let (true, Some(n)) = (up, before_latest) {
            assert!(heard.lock().unwrap().len() > n, "not told of the latest change after step {i} of {steps:?}");
        }
    }
    // with the box never restarted, every change is signalled, none twice
    if !restarted {
        let heard = heard.lock().unwrap();
        assert!(heard.len() == changes && heard.iter().all(|e| matches!(e, Event::Changed { .. })), "{changes} changes, heard {heard:?} in {steps:?}");
    }
}

#[test]
fn a_follower_hears_of_every_change_or_a_gap_across_cuts_and_restarts() {
    let cases: u64 = std::env::var("NETSIM_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
    let mut whole = 0;
    for seed in 1..=cases {
        let steps = script(seed, 16);
        whole += u64::from(!steps.contains(&Step::Restart));
        tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().unwrap().block_on(run(&steps));
    }
    assert!(whole > 0, "no script without a restart: replay is not checked");
}
