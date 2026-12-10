// Which boxes are relays (docs/design/transport.md, Members-only relay
// addresses): a box offers one when it has an address the internet may reach
// it at (its router mapped the relay's two ports, or its owner forwarded
// them), and it is a relay once a box of another home has reached it there
// from outside and said so. No list is kept by hand: each box offers, the
// others check, and a pass older than `stale` lapses until checked again.
//
// The candidate signs what it offers in its record with its binding
// (arbiter::relay_message), marked not yet checked; every box, when it reads
// the signed boxes list, probes the relays of other homes (transport's
// relay::probe: a relay connection over the pinned TLS, then QUIC address
// discovery) and tells each what it found on CHECK_ALPN. A checker's word is
// taken only from a box of another home, by the signed `where`, and only for
// the relay offered now. No box is trusted for more: a lying checker costs
// devices a try at a dead relay, which they check by pin and leave.

use crate::wire::now;
use commonty_transport::iroh::IrohTransport;
use commonty_transport::relay::{probe, Mapping, RelayCert};
use commonty_transport::{Conn, NodeAddr, NodeKey, RelaySpec, Transport};
use std::net::{IpAddr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const CHECK_ALPN: &[u8] = b"commonty/relay-check/1";

// where a relay box listens, on every interface, and asks its router to map
pub const RELAY_TCP: u16 = 443;
pub const RELAY_UDP: u16 = 7842;

type Homes = Box<dyn Fn(&NodeKey) -> Option<String> + Send + Sync>;

#[derive(Default)]
struct State {
    // the relay offered now, and when a box of another home last reached it
    spec: Option<RelaySpec>,
    passed: Option<u64>,
}

pub struct RelayRole {
    pub key: NodeKey,
    pub cert: RelayCert,
    // seconds a check stays good
    pub stale: u64,
    // a box's home, as the storage Worker signed where it is
    homes: Homes,
    state: Mutex<State>,
}

impl RelayRole {
    pub fn new(key: NodeKey, cert: RelayCert, stale: u64, homes: Homes) -> Arc<RelayRole> {
        Arc::new(RelayRole { key, cert, stale, homes, state: Mutex::new(State::default()) })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    // what this box offers now; a new address starts unchecked. True when
    // it moved
    pub fn offer(&self, spec: Option<RelaySpec>) -> bool {
        let mut s = self.state();
        if s.spec == spec {
            return false;
        }
        s.spec = spec;
        s.passed = None;
        true
    }

    pub fn offered(&self) -> Option<RelaySpec> {
        self.state().spec.clone()
    }

    // what the box signs with its binding: the relay, and whether a check
    // from outside holds
    pub fn record(&self, at: u64) -> Option<(RelaySpec, bool)> {
        let s = self.state();
        let ok = s.passed.is_some_and(|p| at.saturating_sub(p) < self.stale);
        s.spec.clone().map(|spec| (spec, ok))
    }

    // a box of another home says it reached `spec` from outside; true when
    // taken
    pub fn heard(&self, from: &NodeKey, spec: &str, at: u64) -> bool {
        let (Some(mine), Some(theirs)) = ((self.homes)(&self.key), (self.homes)(from)) else {
            return false;
        };
        if mine == theirs || *from == self.key {
            return false;
        }
        let mut s = self.state();
        if s.spec.as_ref().map(|r| r.to_string()).as_deref() != Some(spec) {
            return false;
        }
        s.passed = Some(at);
        true
    }

    pub fn home_of(&self, key: &NodeKey) -> Option<String> {
        (self.homes)(key)
    }
}

// What a box may offer: the router's mapping of both ports (recorded as
// such when it chose other outside ports), and only while it has none, the
// address its owner named or a public address it learned (a forwarded port,
// at the relay's own ports)
pub fn candidate(mapped: Option<(SocketAddrV4, SocketAddrV4)>, found: &[SocketAddr], named: Option<IpAddr>, pin: [u8; 32]) -> Option<RelaySpec> {
    if let Some((t, u)) = mapped {
        let spec = if t.port() == RELAY_TCP && u.port() == RELAY_UDP {
            RelaySpec::new(SocketAddr::V4(t), u.port(), pin)
        } else {
            RelaySpec::mapped(SocketAddr::V4(t), u.port(), pin)
        };
        return crate::arbiter::relay_ok(&spec).then_some(spec);
    }
    let at = |ip: IpAddr| RelaySpec::new(SocketAddr::new(ip, RELAY_TCP), RELAY_UDP, pin);
    named.map(at).into_iter().chain(found.iter().map(|a| at(a.ip()))).find(crate::arbiter::relay_ok)
}

// The box's own relay as the box itself reaches it: on its own loopback,
// with its own pin (its router may not let it back in at the public address)
pub fn own_alias(pin: [u8; 32]) -> RelaySpec {
    RelaySpec::new(SocketAddr::from(([127, 0, 0, 1], RELAY_TCP)), RELAY_UDP, pin)
}

// The candidate's side: a checker's word, one line ("ok <spec>"), answered
// "taken" or "not taken"
pub async fn answer(conn: Conn, role: Arc<RelayRole>) {
    while let Ok(mut s) = conn.accept().await {
        let mut line = Vec::new();
        if (&mut s.recv).take(512).read_to_end(&mut line).await.is_err() {
            return;
        }
        let text = String::from_utf8_lossy(&line);
        let taken = text.strip_prefix("ok ").is_some_and(|spec| role.heard(&conn.key(), spec.trim_end(), now()));
        if taken {
            eprintln!("relay: {} reached this box's relay from outside", conn.key());
        }
        let _ = s.send.write_all(if taken { b"taken" } else { b"not taken" }).await;
        let _ = s.send.shutdown().await;
    }
}

// The relays a box's transport goes through: those the signed list says
// passed, those this box reached from outside itself, and its own (on its
// loopback) while it offers one
#[derive(Default)]
pub struct RelaySet {
    parts: tokio::sync::Mutex<(Vec<RelaySpec>, Vec<RelaySpec>, Option<RelaySpec>)>,
}

impl RelaySet {
    pub async fn listed(&self, t: &IrohTransport, l: Vec<RelaySpec>) {
        let mut p = self.parts.lock().await;
        p.0 = l;
        apply(t, &p).await;
    }

    pub async fn probed(&self, t: &IrohTransport, l: Vec<RelaySpec>) {
        let mut p = self.parts.lock().await;
        p.1 = l;
        apply(t, &p).await;
    }

    pub async fn own(&self, t: &IrohTransport, o: Option<RelaySpec>) {
        let mut p = self.parts.lock().await;
        if p.2 != o {
            p.2 = o;
            apply(t, &p).await;
        }
    }
}

async fn apply(t: &IrohTransport, p: &(Vec<RelaySpec>, Vec<RelaySpec>, Option<RelaySpec>)) {
    let mut all: Vec<RelaySpec> = vec![];
    for r in p.0.iter().chain(&p.1).chain(&p.2) {
        if !all.contains(r) {
            all.push(r.clone());
        }
    }
    if let Err(e) = t.set_pinned(&all).await {
        eprintln!("relays: {e}");
    }
}

// The checker's side: each relay of another home probed from here, then
// its box told, over that relay among others, when it answered. What
// answered is used by this box from then on.
pub async fn check_others(
    t: Arc<IrohTransport>,
    set: &RelaySet,
    secret: [u8; 32],
    my_home: Option<String>,
    others: Vec<(NodeKey, Option<String>, RelaySpec)>,
) -> Vec<RelaySpec> {
    let mut good = vec![];
    let mut told = vec![];
    for (key, home, spec) in others {
        if key == t.key() || my_home.is_none() || home.is_none() || home == my_home {
            continue;
        }
        match probe(&spec, secret).await {
            Ok(()) => {
                good.push(spec.clone());
                told.push((key, spec));
            }
            Err(e) => eprintln!("relay check: {} at {}: {e}", key, spec.url),
        }
    }
    set.probed(&t, good.clone()).await;
    for (key, spec) in told {
        match tell(&t, key, &spec).await {
            Ok(a) => eprintln!("relay check: {} at {}: reachable, {a}", key, spec.url),
            Err(e) => eprintln!("relay check: {} at {}: reachable, not told: {e}", key, spec.url),
        }
    }
    good
}

async fn tell(t: &Arc<IrohTransport>, to: NodeKey, spec: &RelaySpec) -> Result<String, String> {
    // the box may only now be taking its place on its own relay: three tries
    let mut last = String::new();
    let mut conn = None;
    for _ in 0..3 {
        match tokio::time::timeout(Duration::from_secs(20), t.dial(&NodeAddr::new(to), CHECK_ALPN)).await {
            Ok(Ok(c)) => {
                conn = Some(c);
                break;
            }
            Ok(Err(e)) => last = e.to_string(),
            Err(_) => last = "no connection".into(),
        }
    }
    let c = conn.ok_or(last)?;
    let mut s = c.open().await.map_err(|e| e.to_string())?;
    s.send.write_all(format!("ok {spec}").as_bytes()).await.map_err(|e| e.to_string())?;
    s.send.shutdown().await.map_err(|e| e.to_string())?;
    let mut a = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), (&mut s.recv).take(64).read_to_end(&mut a)).await;
    c.close("checked");
    Ok(String::from_utf8_lossy(&a).to_string())
}

// The relay a box runs while it offers one, made again when its address
// moves (clients sign the URL they dialed; the relay takes only its own)
pub struct Running {
    pub spec: RelaySpec,
    pub relay: Arc<commonty_transport::relay::Relay>,
}

// One pass of the candidate's loop: what it may offer now, the relay
// (re)started at it, the box's own alias pinned. True when the offer moved
// (the binding is told again)
pub async fn tend(
    role: &RelayRole,
    mapping: &Mapping,
    t: &IrohTransport,
    set: &RelaySet,
    named: Option<IpAddr>,
    running: &mut Option<Running>,
    start: &(dyn Fn(&RelaySpec) -> futures_util::future::BoxFuture<'static, Result<commonty_transport::relay::Relay, String>> + Sync),
) -> bool {
    mapping.again();
    let found = t.addr().direct;
    let want = candidate(mapping.external(), &found, named, role.cert.pin());
    if running.as_ref().map(|r| &r.spec) != want.as_ref() {
        // the old one let go of its ports first
        if let Some(old) = running.take() {
            if let Ok(r) = Arc::try_unwrap(old.relay) {
                r.shutdown().await;
            }
        }
        if let Some(spec) = &want {
            match start(spec).await {
                Ok(relay) => {
                    eprintln!("relay: offered at {} (qad {})", spec.url, spec.qad);
                    *running = Some(Running { spec: spec.clone(), relay: Arc::new(relay) });
                }
                Err(e) => eprintln!("relay: not started at {}: {e}", spec.url),
            }
        }
    }
    let offer = running.as_ref().map(|r| r.spec.clone());
    set.own(t, offer.as_ref().map(|_| own_alias(role.cert.pin()))).await;
    role.offer(offer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_offers_a_mapping_first_then_a_public_address_never_a_private_one() {
        let pin = [7; 32];
        let mapped = Some(("8.8.8.8:443".parse().unwrap(), "8.8.8.8:7842".parse().unwrap()));
        assert_eq!(candidate(mapped, &[], None, pin).unwrap().to_string(), format!("https://8.8.8.8:443 7842 {}", hex::encode(pin)));
        let found: Vec<SocketAddr> = vec!["192.168.1.2:7481".parse().unwrap(), "9.9.9.9:7481".parse().unwrap()];
        assert_eq!(candidate(None, &found, None, pin).unwrap().url, "https://9.9.9.9:443");
        assert!(candidate(None, &found[..1], None, pin).is_none());
        assert_eq!(candidate(None, &[], Some("1.1.1.1".parse().unwrap()), pin).unwrap().url, "https://1.1.1.1:443");
        // a mapping onto other outside ports is offered as a mapping, and
        // no assumed forward is offered beside a mapping
        let other = Some(("8.8.8.8:44176".parse().unwrap(), "8.8.8.8:36045".parse().unwrap()));
        let got = candidate(other, &found, Some("1.1.1.1".parse().unwrap()), pin).unwrap();
        assert_eq!(got.to_string(), format!("https://8.8.8.8:44176 36045 {} mapped", hex::encode(pin)));
        // onto a low port, or a house or CGNAT address: nothing
        for (t, u) in [("8.8.8.8:22", "8.8.8.8:7842"), ("10.0.0.1:443", "10.0.0.1:7842"), ("100.64.1.1:443", "100.64.1.1:7842")] {
            assert!(candidate(Some((t.parse().unwrap(), u.parse().unwrap())), &found, None, pin).is_none(), "{t}");
        }
        for ip in ["172.16.0.1", "100.127.0.1", "fd00::1", "fe80::1", "::1"] {
            assert!(candidate(None, &[], Some(ip.parse().unwrap()), pin).is_none(), "{ip}");
        }
        assert!(candidate(None, &[], Some("2600:1700::21".parse().unwrap()), pin).is_some());
    }

    #[test]
    fn only_a_box_of_another_home_passes_a_relay_and_only_as_offered_now() {
        let (me, near, far) = (NodeKey([1; 32]), NodeKey([2; 32]), NodeKey([3; 32]));
        let homes: Homes = Box::new(move |k: &NodeKey| match k.0[0] {
            1 | 2 => Some("home-a".into()),
            3 => Some("home-b".into()),
            _ => None,
        });
        let role = RelayRole::new(me, RelayCert::make().unwrap(), 100, homes);
        assert!(role.record(10).is_none());
        let spec = RelaySpec::new("8.8.8.8:443".parse().unwrap(), 7842, role.cert.pin());
        assert!(role.offer(Some(spec.clone())));
        assert_eq!(role.record(10), Some((spec.clone(), false)));
        assert!(!role.heard(&near, &spec.to_string(), 10), "the same home");
        assert!(!role.heard(&NodeKey([9; 32]), &spec.to_string(), 10), "a home not known");
        assert!(!role.heard(&far, "https://8.8.4.4:443 7842 00", 10), "not what is offered");
        assert!(role.heard(&far, &spec.to_string(), 10));
        assert_eq!(role.record(50), Some((spec.clone(), true)));
        assert_eq!(role.record(110), Some((spec.clone(), false)), "a pass lapses");
        // a new address starts unchecked
        let moved = RelaySpec::new("8.8.4.4:443".parse().unwrap(), 7842, role.cert.pin());
        assert!(role.offer(Some(moved.clone())));
        assert_eq!(role.record(20), Some((moved, false)));
    }
}
