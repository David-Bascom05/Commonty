use crate::wire::Key;
use crate::wire::{hex, now};
use commonty_storage::keys::KeySigner;
use commonty_storage::locate::{Named, Seen};
use commonty_storage::repair::{Arbiter, Claim, Lease, Receipt, Report};
use serde_json::{json, Value};
use commonty_transport::RelaySpec;
use std::sync::Arc;
use std::time::Duration;

/// (slot id, sealed bytes) of each "this box is mine" record
pub type MineRecords = Vec<([u8; 32], Vec<u8>)>;

pub const WORKER_CONTEXT: &str = "commonty storage worker v1\n";

// The storage Worker, spoken to by one key: a box's for leases and reports,
// the owner's for status. Each message is signed JSON with a time and a nonce.
pub struct Worker {
    base: String,
    key: Arc<dyn KeySigner>,
    // the Worker's own key, which signs repair receipts
    pub receipts: Option<Key>,
    agent: ureq::Agent,
    // leases a Worker of 0.46 granted by the stripe's name, to be committed
    // by it (Arbiter, below)
    by_stripe: std::sync::Mutex<std::collections::BTreeSet<Lease>>,
}

// what the Worker is told of a piece: its id, never the stripe
pub fn lease_name(l: &Lease) -> String {
    hex(&l.id)
}

// the same piece as Workers and boxes of 0.46 name it
pub fn stripe_lease_name(l: &Lease) -> String {
    format!("{}.{}-{}.{}", hex(&l.bundle), l.k, l.m, l.piece)
}

impl Worker {
    pub fn new(base: &str, key: Arc<dyn KeySigner>) -> Worker {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        Worker {
            base: base.trim_end_matches('/').to_string(),
            key,
            receipts: None,
            agent,
            by_stripe: Default::default(),
        }
    }

    pub fn call(&self, op: &str, fields: Value) -> Result<Value, String> {
        self.post(&format!("storage/{op}"), op, fields)
    }

    // the same signed message to another of the Worker's paths
    pub fn post(&self, path: &str, op: &str, mut fields: Value) -> Result<Value, String> {
        let mut nonce = [0u8; 16];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        fields["op"] = json!(op);
        fields["at"] = json!(now());
        fields["nonce"] = json!(hex(&nonce));
        let message = fields.to_string();
        let sig = self
            .key
            .sign(format!("{WORKER_CONTEXT}{message}").as_bytes());
        let body = json!({
            "key": hex(&self.key.public()),
            "message": message,
            "sig": hex(&sig),
        })
        .to_string();
        let mut resp = self
            .agent
            .post(&format!("{}/{path}", self.base))
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        // the fleet's budget, as the Worker says it on every answer
        crate::relay_budget::global().heard(resp.headers().get(crate::relay_budget::HEADER).and_then(|v| v.to_str().ok()), now());
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!("{op}: HTTP {status}: {text}"));
        }
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    // The owner's account (store/src/account.rs), so the Worker knows which
    // devices sign: it proves itself and needs no signature of its own. A
    // conflict (409) means the Worker already has a newer one.
    // the newest account the Worker took for each owner this key signs for
    pub fn account_now(&self) -> Result<Vec<Vec<u8>>, String> {
        let v = self.call("account-now", json!({}))?;
        let mut out = Vec::new();
        if let Some(m) = v["accounts"].as_object() {
            for a in m.values() {
                if let Some(b) = a.as_str().and_then(crate::wire::unhex_vec) {
                    out.push(b);
                }
            }
        }
        Ok(out)
    }

    pub fn account(&self, account: &[u8]) -> Result<(), String> {
        let body = json!({ "account": hex(account) }).to_string();
        let mut resp = self
            .agent
            .post(&format!("{}/storage/account", self.base))
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        match status {
            // 409: it holds a newer one; not so when the users log does not
            // yet say this root, nor when another list was written while it
            // checked this one
            200 => Ok(()),
            409 if !text.contains("the users log") && !text.contains("try again") => Ok(()),
            _ => Err(format!("account: HTTP {status}: {text}")),
        }
    }

    // Every "this box is mine" record (storage's mine.rs), as (slot id,
    // sealed bytes): anyone may ask, and nothing signs the asking
    pub fn mine_list(&self) -> Result<MineRecords, String> {
        let mut resp = self
            .agent
            .post(&format!("{}/storage/mine-list", self.base))
            .header("content-type", "application/json")
            .send(b"{}".as_slice())
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!("mine-list: HTTP {status}: {text}"));
        }
        parse_mine_list(&text)
    }

    // The fleet's boxes, each signed with the Worker's key (fleet_boxes)
    pub fn boxes(&self, worker_key: &Key) -> Result<Vec<FleetBox>, String> {
        fleet_boxes(&self.base, worker_key)
    }

    // The same, asked signed (a member's device or a box of the fleet). The
    // list names keys only: where boxes answer is in the reach book (reach.rs)
    pub fn boxes_signed(&self, worker_key: &Key) -> Result<Vec<FleetBox>, String> {
        self.boxes_signed_text(worker_key).map(|(_, b)| b)
    }

    // the same, with the answer as it came, to keep (listed.rs)
    pub fn boxes_signed_text(&self, worker_key: &Key) -> Result<(String, Vec<FleetBox>), String> {
        let text = self.call("boxes", json!({}))?.to_string();
        let boxes = parse_boxes(&text, worker_key)?;
        Ok((text, boxes))
    }

    // A slot's record put, replaced (handed to `slot`, the key for its next
    // change) or removed (`sealed` None); this Worker's key must be the
    // slot's own
    pub fn mine_put(
        &self,
        id: &[u8; 32],
        slot: &[u8; 32],
        sealed: Option<&[u8]>,
    ) -> Result<(), String> {
        self.call(
            "mine-put",
            json!({ "id": hex(id), "slot": hex(slot), "sealed": sealed.map(hex).unwrap_or_default() }),
        )
        .map(|_| ())
    }

    // Where the boxes are, as this Worker signed it, and the owner's names
    // for homes. Parsed only: the caller checks the signatures
    // (commonty_storage::locate).
    pub fn where_now(&self) -> Result<(Vec<Seen>, Vec<Named>), String> {
        let v = self.call("where", json!({}))?;
        Ok(parse_where(&v))
    }

    // this box's network key, vouched for by its TPM key (tpm.rs), and the
    // relay it offers, for the Worker's voucher that it names this box's own
    // address. The Worker keeps neither: what comes back is this box's own
    // reach record (reach.rs), its addresses signed here, for the book.
    // `relay`: the relay this box offers, and whether a box of another home
    // found it reachable from outside (relay_check)
    // The binding never carries this box's addresses, to any Worker, even
    // one from before the reach book whose list old boxes read them from:
    // during a changeover old boxes reach upgraded ones through the capped
    // relay (David, 2026-12-21; docs/design/addresses.md, Migration)
    pub fn bind(&self, name: &str, at: u64, tpm_sig: &str, addrs: &[String], relay: Option<&(RelaySpec, bool)>) -> Result<crate::reach::Record, String> {
        let signed_at = now();
        let me = self.key.public();
        let addrs_sig = self.key.sign(addrs_message(&me, signed_at, addrs).as_bytes());
        let mut fields = json!({ "name": name, "tpm_at": at, "tpm_sig": tpm_sig });
        let relay = relay.map(|(s, ok)| (s.to_string(), *ok));
        let relay_sig = relay.as_ref().map(|(spec, ok)| self.key.sign(relay_message(&me, signed_at, spec, *ok).as_bytes()));
        if let (Some((spec, ok)), Some(sig)) = (&relay, &relay_sig) {
            fields["relay"] = json!(spec);
            fields["relay_ok"] = json!(ok);
            fields["relay_at"] = json!(signed_at);
            fields["relay_sig"] = json!(hex(sig));
        }
        let answer = self.call("bind", fields)?;
        let vouch = (|| {
            let at = answer["vouch_at"].as_u64()?;
            let sig: [u8; 64] = unhex(answer["vouch_sig"].as_str()?)?.try_into().ok()?;
            Some((at, sig))
        })();
        Ok(crate::reach::Record {
            key: me,
            addrs: addrs.to_vec(),
            addrs_at: signed_at,
            addrs_sig: Some(addrs_sig),
            relay: match (relay, relay_sig, vouch) {
                (Some((spec, ok)), Some(sig), Some((vouch_at, vouch_sig))) => {
                    Some(crate::reach::Relay { spec, ok, at: signed_at, sig, vouch_at, vouch_sig })
                }
                // none offered, or none vouched for: said so, signed, which
                // clears an older relay wherever the book is held
                _ => Some(crate::reach::Relay {
                    spec: String::new(),
                    ok: false,
                    at: signed_at,
                    sig: self.key.sign(relay_message(&me, signed_at, "", false).as_bytes()),
                    vouch_at: 0,
                    vouch_sig: [0; 64],
                }),
            },
            room: None,
        })
    }

    pub fn report(&self, r: &Report) -> Result<Value, String> {
        self.call(
            "report",
            json!({ "report": {
                "stripes": r.stripes, "rebuilt": r.rebuilt, "removed": r.removed,
                "bad_pieces": r.bad_pieces, "waiting": r.waiting, "stuck": r.stuck,
                "no_room": r.no_room, "lease_refused": r.lease_refused,
                "relay_only": r.relay_only,
            }}),
        )
    }
}

// Leases from the Worker. `by` and `now` are the Worker's to know: it names
// the box by the key that signed, and keeps its own clock. When the Worker
// cannot be reached nothing is granted: a rebuild waits rather than risk two.
impl Arbiter for Worker {
    fn claim(&self, lease: &Lease, by: u64, target: u64, seen_gen: u64, _now: u64) -> Claim {
        // `by` is which of the box's disks claims: the one keeping the record
        let ask = |name: String| {
            self.call(
                "claim",
                json!({ "lease": name, "target": target.to_string(), "seen_gen": seen_gen,
                        "owner": hex(&lease.owner), "by": by.to_string() }),
            )
        };
        let mut stripes = false;
        let mut answer = ask(lease_name(lease));
        // a Worker of 0.46 knows a piece by its stripe alone, and refuses an
        // id as no lease at all: asked again as it asks to be. Only for that
        // answer: any other, or none, waits for the next round
        if answer.as_ref().is_err_and(|e| e.starts_with("claim: HTTP 400") && e.contains("not a lease")) {
            stripes = true;
            answer = ask(stripe_lease_name(lease));
        }
        // counted by the stripe's name, it says nothing of rebuilds by the id
        let said = match answer {
            Ok(v) if v["granted"] == json!(true) => Claim::Granted(v["gen"].as_u64().filter(|_| !stripes)),
            _ => Claim::Refused,
        };
        let mut held = self.by_stripe.lock().unwrap_or_else(|e| e.into_inner());
        if said.granted() && stripes {
            held.insert(*lease);
        } else {
            held.remove(lease);
        }
        said
    }

    fn commit(&self, lease: &Lease, _by: u64, _now: u64) -> Option<Receipt> {
        // committed under the name it was claimed by
        let stripes = self.by_stripe.lock().unwrap_or_else(|e| e.into_inner()).remove(lease);
        let fields = if stripes {
            json!({ "lease": stripe_lease_name(lease), "owner": hex(&lease.owner) })
        } else {
            json!({ "lease": lease_name(lease), "owner": hex(&lease.owner),
                    "root": hex(&lease.root), "piece_len": lease.piece_len.to_string() })
        };
        let v = self.call("commit", fields).ok()?;
        let bytes = unhex(v["receipt"].as_str()?)?;
        let r = Receipt::decode(&bytes).ok()?;
        (r.stripe.is_some() == stripes && r.matches(lease) && self.trusts(&r)).then_some(r)
    }

    // a Worker that knows no `release` keeps the claim its ten minutes
    fn release(&self, lease: &Lease, _by: u64) {
        let by_stripe = self.by_stripe.lock().unwrap_or_else(|e| e.into_inner()).remove(lease);
        let name = if by_stripe { stripe_lease_name(lease) } else { lease_name(lease) };
        let _ = self.call("release", json!({ "lease": name, "owner": hex(&lease.owner) }));
    }

    fn trusts(&self, r: &Receipt) -> bool {
        self.receipts.is_some_and(|k| r.signed_by(&k))
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

// What the Worker signs of each of the fleet's boxes: its name and the
// network key its TPM key bound at `at` (workers/storage boxMessage)
pub fn box_message(name: &str, key: &Key, at: u64) -> String {
    format!("commonty storage box v1\n{name}\n{}\n{at}", hex(key))
}

// what a box signs of the addresses it answers on directly (Worker::bind)
pub fn addrs_message(key: &Key, at: u64, addrs: &[String]) -> String {
    format!("commonty storage addrs v1\n{}\n{at}\n{}", hex(key), addrs.join(","))
}

// what a box signs of the relay it offers (`spec` empty for none), and
// whether it was found reachable from outside (relay_check)
pub fn relay_message(key: &Key, at: u64, spec: &str, ok: bool) -> String {
    format!("commonty storage relay v1\n{}\n{at}\n{spec}\n{}", hex(key), u8::from(ok))
}

// A relay a box may name: https to a public address (never a house, CGNAT
// or unique-local one, nor any addr_ok refuses), on the relay's own ports
// (relay_check::RELAY_TCP and RELAY_UDP), or, recorded as its router's
// mapping of them, on the unprivileged ports the router chose: nodes are
// never pointed at a low port of another service
pub fn relay_ok(r: &RelaySpec) -> bool {
    let Some(a) = r.addr() else { return false };
    let own = a.port() == crate::relay_check::RELAY_TCP && r.qad == crate::relay_check::RELAY_UDP;
    let mapping = r.mapped && a.port() >= 1024 && r.qad >= 1024;
    if !(own || mapping) || !public_ip(&a.ip()) {
        return false;
    }
    let probe = match a.ip() {
        std::net::IpAddr::V4(ip) => format!("http://{ip}:{PIECE_PORT}"),
        std::net::IpAddr::V6(ip) => format!("http://[{ip}]:{PIECE_PORT}"),
    };
    addr_ok(&probe)
}

// an address of the internet's: not RFC 1918, CGNAT (100.64/10), loopback,
// link-local or unspecified; for IPv6 global unicast (2000::/3), so never
// unique-local (fc00::/7)
pub fn public_ip(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified() || (o[0] == 100 && (o[1] & 0xc0) == 64))
        }
        std::net::IpAddr::V6(v) => (v.segments()[0] & 0xe000) == 0x2000,
    }
}

// a relay record older than this is not used: its box has not said it again
pub const RELAY_FRESH: u64 = 3 * 24 * 60 * 60;

// One box's relay as it signed it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayRecord {
    pub spec: RelaySpec,
    // found reachable from outside its home by another box
    pub ok: bool,
    pub at: u64,
}

// the piece server's port: with the transport's (link::PORT), the only
// ones a box may name for itself
pub const PIECE_PORT: u16 = 7480;

// an address a box may name: http to a unicast IP others can reach, on the
// piece server's port, or udp on the transport's; never this machine,
// link-local, multicast, broadcast, documentation or IPv4-mapped forms, so a
// hostile box cannot point peers at their own local services
pub fn addr_ok(a: &str) -> bool {
    use std::net::IpAddr;
    let (rest, port) = match (a.strip_prefix("http://"), a.strip_prefix("udp://")) {
        (Some(r), _) => (r, PIECE_PORT),
        (_, Some(r)) => (r, crate::link::PORT),
        _ => return false,
    };
    let Some(sa) = (a.len() <= 64).then(|| rest.parse::<std::net::SocketAddr>().ok()).flatten() else {
        return false;
    };
    if sa.port() != port {
        return false;
    }
    match sa.ip() {
        IpAddr::V4(ip) => {
            let o = ip.octets();
            !(ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || ip.is_multicast() || ip.is_broadcast()
                || o[0] == 0 || o[0] >= 240
                || (o[0], o[1], o[2]) == (192, 0, 2) || (o[0], o[1], o[2]) == (198, 51, 100) || (o[0], o[1], o[2]) == (203, 0, 113))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast()
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0], s[1]) == (0x2001, 0x0db8)
                || ip.to_ipv4_mapped().is_some()
                || s[..6] == [0, 0, 0, 0, 0, 0])
        }
    }
}

// An address list as a box may sign it: four at most, each short, none with
// what would let one signature read as two lists. An address this node does
// not take (addr_ok) is left out where the list is used, not a reason to
// refuse it: one odd address (a VPN's, a carrier's, a newer release's kind)
// cut a box off from all the others (2026-12-23)
pub fn addrs_shape(addrs: &[String]) -> bool {
    addrs.len() <= 4 && addrs.iter().all(|a| !a.is_empty() && a.len() <= 64 && a.bytes().all(|c| c.is_ascii_graphic() && c != b','))
}

// One of the fleet's boxes as the Worker signed it; `tpm_sig` the TPM's own
// signature over the binding (tpm.rs), for whoever holds the box's TPM key;
// `addrs` where it answers directly and `relay` its relay, as the box itself
// signed them in its reach record (reach.rs; the Noise handshake there
// checks its key again)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetBox {
    pub name: String,
    pub key: Key,
    pub at: u64,
    pub tpm_sig: Option<String>,
    pub addrs: Vec<String>,
    pub relay: Option<RelayRecord>,
}

fn box_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

// The Worker's answer to `boxes`: only entries `worker_key` signed, one per
// name (the newest binding) and per key; the rest are left out
pub fn parse_boxes(text: &str, worker_key: &Key) -> Result<Vec<FleetBox>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("boxes: {e}"))?;
    let list = v["boxes"].as_array().ok_or("boxes: no list of boxes")?;
    let Ok(vk) = ed25519_dalek::VerifyingKey::from_bytes(worker_key) else {
        return Err("boxes: the Worker's key is not a key".into());
    };
    let mut out: Vec<FleetBox> = Vec::new();
    for e in list {
        let got = (|| {
            let name = e["name"].as_str().filter(|n| box_name_ok(n))?.to_string();
            let key: Key = unhex(e["key"].as_str()?)?.try_into().ok()?;
            let at = e["at"].as_u64()?;
            let sig: [u8; 64] = unhex(e["sig"].as_str()?)?.try_into().ok()?;
            let sig = ed25519_dalek::Signature::from_bytes(&sig);
            vk.verify_strict(box_message(&name, &key, at).as_bytes(), &sig).ok()?;
            let tpm_sig = e["tpm_sig"].as_str().map(str::to_string);
            let (addrs, relay) = legacy_reach(e, &key);
            Some(FleetBox { name, key, at, tpm_sig, addrs, relay })
        })();
        let Some(b) = got else { continue };
        match out.iter().position(|o| o.name == b.name || o.key == b.key) {
            Some(i) if out[i].at >= b.at => {}
            Some(i) => out[i] = b,
            None => out.push(b),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

// Where a box answers as a storage Worker from before the reach book still
// lists it (docs/design/addresses.md, Migration): the box's own signed
// word, never the Worker's, so the Worker can only withhold it. Kept for the
// release after the reach book's (0.46) and the one after: a box of the old
// release answers no Op::Reach, and without this a box of the new one
// reached every old box through the Cloudflare relay alone (2026-12-20).
// The relay such a list names is never taken: it carries no Worker voucher
// (reach.rs takes a relay only vouched). The reach book's newer record wins
// (reach::Book::apply).
pub fn legacy_reach(e: &Value, key: &Key) -> (Vec<String>, Option<RelayRecord>) {
    let Ok(bk) = ed25519_dalek::VerifyingKey::from_bytes(key) else {
        return (Vec::new(), None);
    };
    let addrs = (|| {
        let addrs: Vec<String> = e["addrs"].as_array()?.iter().map(|a| a.as_str().map(str::to_string)).collect::<Option<_>>()?;
        if addrs.is_empty() || !addrs_shape(&addrs) {
            return None;
        }
        let at = e["addrs_at"].as_u64()?;
        let sig: [u8; 64] = unhex(e["addrs_sig"].as_str()?)?.try_into().ok()?;
        bk.verify_strict(addrs_message(key, at, &addrs).as_bytes(), &ed25519_dalek::Signature::from_bytes(&sig)).ok()?;
        (now().saturating_sub(at) < crate::reach::ADDRS_FRESH && at <= now().saturating_add(crate::reach::AHEAD)).then_some(addrs)
    })()
    .unwrap_or_default();
    let addrs = addrs.into_iter().filter(|a| addr_ok(a)).collect();
    (addrs, None)
}

// The fleet's boxes from the Worker at `base`, each signed with its key
// (`worker_key`, fleet.json's storageWorkerKey): anyone may ask, nothing
// signs the asking, and a Worker away costs ten seconds at most
pub fn fleet_boxes(base: &str, worker_key: &Key) -> Result<Vec<FleetBox>, String> {
    fleet_boxes_text(base, worker_key).map(|(_, b)| b)
}

// The same, tried again within `total`, each try given `each` at most: one
// name lookup that hangs or one bad answer is not a list that cannot be had
pub fn fleet_boxes_within(base: &str, worker_key: &Key, total: Duration, each: Duration) -> Result<Vec<FleetBox>, String> {
    let end = std::time::Instant::now() + total;
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        match ask_boxes(base, worker_key, each.min(left)) {
            Ok((_, boxes)) => return Ok(boxes),
            Err(e) => {
                let pause = Duration::from_millis(500);
                if end.saturating_duration_since(std::time::Instant::now()) <= pause {
                    return Err(e);
                }
                std::thread::sleep(pause);
            }
        }
    }
}

// the same, with the answer as it came
pub fn fleet_boxes_text(base: &str, worker_key: &Key) -> Result<(String, Vec<FleetBox>), String> {
    ask_boxes(base, worker_key, Duration::from_secs(10))
}

fn ask_boxes(base: &str, worker_key: &Key, within: Duration) -> Result<(String, Vec<FleetBox>), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(within))
        .build()
        .into();
    let mut resp = agent
        .post(&format!("{}/storage/boxes", base.trim_end_matches('/')))
        .header("content-type", "application/json")
        .send(b"{}".as_slice())
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("boxes: HTTP {status}: {text}"));
    }
    let boxes = parse_boxes(&text, worker_key)?;
    Ok((text, boxes))
}

// The Worker's answer to `mine-list`. A list that does not read is an
// error, never an empty list: an empty one would say the member has no
// boxes (storage's mine::settle never lets a list shrink what is drained)
pub fn parse_mine_list(text: &str) -> Result<MineRecords, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("mine-list: {e}"))?;
    let records = v["records"]
        .as_array()
        .ok_or("mine-list: no list of records")?;
    records
        .iter()
        .map(|r| {
            let id = r["id"]
                .as_str()
                .and_then(unhex)
                .and_then(|b| b.try_into().ok())
                .ok_or("mine-list: a record without an id")?;
            let sealed = r["sealed"]
                .as_str()
                .and_then(unhex)
                .ok_or("mine-list: a record without sealed bytes")?;
            Ok((id, sealed))
        })
        .collect()
}

// the Worker's answer to `where`; entries that do not read are left out
pub fn parse_where(v: &Value) -> (Vec<Seen>, Vec<Named>) {
    let key = |e: &Value, f: &str| -> Option<[u8; 32]> { unhex(e[f].as_str()?)?.try_into().ok() };
    let sig = |e: &Value| -> Option<[u8; 64]> { unhex(e["sig"].as_str()?)?.try_into().ok() };
    let list = |f: &str| v[f].as_array().cloned().unwrap_or_default();
    let seen = list("statements")
        .iter()
        .filter_map(|e| {
            Some(Seen {
                box_key: key(e, "box")?,
                region: e["region"].as_str()?.to_string(),
                home: e["home"].as_str()?.to_string(),
                at: e["at"].as_u64()?,
                sig: sig(e)?,
            })
        })
        .collect();
    let named = list("named")
        .iter()
        .filter_map(|e| {
            Some(Named {
                box_key: key(e, "box")?,
                home: e["home"].as_str()?.to_string(),
                at: e["at"].as_u64()?,
                signer: key(e, "signer")?,
                sig: sig(e)?,
            })
        })
        .collect();
    (seen, named)
}

#[cfg(test)]
mod mine_list_tests {
    use super::parse_mine_list;

    #[test]
    fn a_list_that_does_not_read_is_an_error() {
        let id = "a1".repeat(32);
        let good = format!(r#"{{"records":[{{"id":"{id}","sealed":"abcd"}}]}}"#);
        assert_eq!(parse_mine_list(&good).unwrap().len(), 1);
        assert_eq!(parse_mine_list(r#"{"records":[]}"#).unwrap().len(), 0);
        for bad in [
            "{}".to_string(),
            r#"{"records":null}"#.to_string(),
            "not json".to_string(),
            r#"{"records":[{"id":"zz","sealed":"abcd"}]}"#.to_string(),
            format!(r#"{{"records":[{{"id":"{id}"}}]}}"#),
            format!(r#"{{"records":[{{"id":"{id}","sealed":"abc"}}]}}"#),
        ] {
            assert!(parse_mine_list(&bad).is_err(), "{bad}");
        }
    }
}

#[cfg(test)]
mod boxes_tests {
    use super::{box_message, hex, parse_boxes};
    use ed25519_dalek::{Signer, SigningKey};

    // only what the Worker's key signed is taken, the newest binding per name
    #[test]
    fn only_boxes_the_worker_signed_are_taken() {
        let worker = SigningKey::from_bytes(&[9; 32]);
        let other = SigningKey::from_bytes(&[8; 32]);
        let entry = |by: &SigningKey, name: &str, key: [u8; 32], at: u64| {
            let sig = by.sign(box_message(name, &key, at).as_bytes());
            serde_json::json!({ "name": name, "key": hex(&key), "at": at, "tpm_sig": "x", "sig": hex(&sig.to_bytes()) })
        };
        let list = serde_json::json!({ "boxes": [
            entry(&worker, "home1", [1; 32], 10),
            entry(&other, "box-7f3a", [2; 32], 10),
            entry(&worker, "home1", [3; 32], 20),
            entry(&worker, "../etc", [4; 32], 10),
            { "name": "box-1", "key": hex(&[5; 32]), "at": 10, "sig": hex(&worker.sign(box_message("box-1", &[6; 32], 10).as_bytes()).to_bytes()) },
        ]})
        .to_string();
        let got = parse_boxes(&list, &worker.verifying_key().to_bytes()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].name.as_str(), got[0].key, got[0].at), ("home1", [3; 32], 20));
        assert_eq!(got[0].tpm_sig.as_deref(), Some("x"));
        assert!(parse_boxes("{}", &worker.verifying_key().to_bytes()).is_err());
    }

    // An old Worker's list (before the reach book) still carries where each
    // box answers: taken only as the box itself signed it, fresh, and only
    // until the reach book says newer (docs/design/addresses.md, Migration)
    #[test]
    fn an_old_workers_list_gives_addresses_only_as_the_box_signed_them() {
        use super::{addrs_message, now};
        let worker = SigningKey::from_bytes(&[9; 32]);
        let boxk = SigningKey::from_bytes(&[7; 32]);
        let key = boxk.verifying_key().to_bytes();
        let entry = |addrs: &[&str], by: &SigningKey, at: u64| {
            let addrs: Vec<String> = addrs.iter().map(|a| a.to_string()).collect();
            let sig = worker.sign(box_message("home1", &key, 10).as_bytes());
            let asig = by.sign(addrs_message(&key, at, &addrs).as_bytes());
            serde_json::json!({ "boxes": [{ "name": "home1", "key": hex(&key), "at": 10, "sig": hex(&sig.to_bytes()),
                "addrs": addrs, "addrs_at": at, "addrs_sig": hex(&asig.to_bytes()) }] }).to_string()
        };
        let wk = worker.verifying_key().to_bytes();
        let t = now();
        let got = parse_boxes(&entry(&["http://192.168.1.21:7480", "udp://192.168.1.21:7481"], &boxk, t), &wk).unwrap();
        assert_eq!(got[0].addrs, vec!["http://192.168.1.21:7480", "udp://192.168.1.21:7481"]);
        // signed by the Worker instead of the box, not an address, or too old: none
        assert!(parse_boxes(&entry(&["http://192.168.1.21:7480"], &worker, t), &wk).unwrap()[0].addrs.is_empty());
        assert!(parse_boxes(&entry(&["http://evil.example:80"], &boxk, t), &wk).unwrap()[0].addrs.is_empty());
        let old = t - crate::reach::ADDRS_FRESH;
        assert!(parse_boxes(&entry(&["http://192.168.1.21:7480"], &boxk, old), &wk).unwrap()[0].addrs.is_empty());
        // a relay the old list names, even signed by the box: never taken,
        // it carries no Worker voucher
        let spec = "https://81.2.69.142:443 7842 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let mut with_relay: serde_json::Value = serde_json::from_str(&entry(&["http://192.168.1.21:7480"], &boxk, t)).unwrap();
        with_relay["boxes"][0]["relay"] = serde_json::json!(spec);
        with_relay["boxes"][0]["relay_ok"] = serde_json::json!(true);
        with_relay["boxes"][0]["relay_at"] = serde_json::json!(t);
        with_relay["boxes"][0]["relay_sig"] = serde_json::json!(hex(&boxk.sign(super::relay_message(&key, t, spec, true).as_bytes()).to_bytes()));
        let got = parse_boxes(&with_relay.to_string(), &wk).unwrap();
        assert!(got[0].relay.is_none() && got[0].addrs.len() == 1, "an unvouched relay from an old list");
        // a Worker of the reach book lists keys only: nothing
        let bare = serde_json::json!({ "boxes": [{ "name": "home1", "key": hex(&key), "at": 10,
            "sig": hex(&worker.sign(box_message("home1", &key, 10).as_bytes()).to_bytes()) }] }).to_string();
        let got = parse_boxes(&bare, &wk).unwrap();
        assert!(got[0].addrs.is_empty() && got[0].relay.is_none());
    }

    // a relay only at a public address and on the relay's own ports
    #[test]
    fn a_relay_is_named_only_public_on_its_own_ports() {
        use super::relay_ok;
        use commonty_transport::RelaySpec;
        let at = |s: &str, q: u16| RelaySpec::new(s.parse().unwrap(), q, [1; 32]);
        assert!(relay_ok(&at("8.8.8.8:443", 7842)));
        assert!(relay_ok(&at("[2600:1700::21]:443", 7842)));
        assert!(relay_ok(&RelaySpec::mapped("8.8.8.8:44176".parse().unwrap(), 36045, [1; 32])));
        assert!(!relay_ok(&RelaySpec::mapped("8.8.8.8:22".parse().unwrap(), 36045, [1; 32])));
        assert!(!relay_ok(&RelaySpec::mapped("10.0.0.1:44176".parse().unwrap(), 36045, [1; 32])));
        for (a, q) in [("8.8.8.8:8443", 7842), ("8.8.8.8:443", 47842), ("10.0.0.1:443", 7842), ("172.20.0.1:443", 7842),
            ("192.168.1.2:443", 7842), ("100.64.0.1:443", 7842), ("127.0.0.1:443", 7842), ("[fd00::1]:443", 7842), ("[fe80::1]:443", 7842),
            ("192.0.2.1:443", 7842)] {
            assert!(!relay_ok(&at(a, q)), "{a} {q}");
        }
    }

    // never a box's own machine, link-local, multicast, broadcast,
    // documentation or mapped forms, nor another port
    #[test]
    fn a_box_may_not_point_at_local_services() {
        use super::addr_ok;
        for good in ["http://192.168.1.21:7480", "http://10.0.0.2:7480", "http://8.8.4.4:7480", "http://[2600:1700::21]:7480", "http://[fd00::2]:7480",
            "udp://192.168.1.21:7481", "udp://[2600:1700::21]:7481"] {
            assert!(addr_ok(good), "{good}");
        }
        for bad in [
            "http://127.0.0.1:7480", "http://0.0.0.0:7480", "http://169.254.1.1:7480", "http://224.0.0.1:7480",
            "http://255.255.255.255:7480", "http://192.0.2.1:7480", "http://198.51.100.1:7480", "http://203.0.113.1:7480",
            "http://[::1]:7480", "http://[::]:7480", "http://[fe80::1]:7480", "http://[ff02::1]:7480", "http://[2001:db8::1]:7480",
            "http://[::ffff:127.0.0.1]:7480", "http://[::ffff:192.168.1.21]:7480", "http://[::127.0.0.1]:7480",
            "http://192.168.1.21:22", "http://192.168.1.21:7490", "https://192.168.1.21:7480", "http://host:7480",
            "udp://192.168.1.21:7480", "http://192.168.1.21:7481", "udp://127.0.0.1:7481", "udp://[::1]:7481", "tcp://192.168.1.21:7481",
        ] {
            assert!(!addr_ok(bad), "{bad}");
        }
    }
}

// a box of this release under Workers of both kinds (docs/design/
// addresses.md, Mixed releases): the released one itself is run by the VM
// test storage-mixed
#[cfg(test)]
mod lease_tests {
    use super::*;
    use commonty_storage::repair::StripePiece;
    use ed25519_dalek::{Signer, SigningKey};
    use std::io::{Read, Write};
    use std::sync::Mutex;

    // a storage Worker's claim and commit, answered by `answer(op, lease)`;
    // the leases it was asked for
    fn worker(answer: impl Fn(&str, &str) -> (u16, Value) + Send + 'static) -> (Worker, Arc<Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let kept = asked.clone();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let body = loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break None;
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some((_, body)) = text.split_once("\r\n\r\n") {
                        if let Ok(v) = serde_json::from_str::<Value>(body) {
                            break Some(v);
                        }
                    }
                };
                let Some(v) = body else { continue };
                let m: Value = serde_json::from_str(v["message"].as_str().unwrap()).unwrap();
                let lease = m["lease"].as_str().unwrap().to_string();
                kept.lock().unwrap().push(format!("{} {lease}", m["op"].as_str().unwrap()));
                let (status, body) = answer(m["op"].as_str().unwrap(), &lease);
                let body = body.to_string();
                let _ = write!(s, "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        let mut w = Worker::new(&url, Arc::new(SigningKey::from_bytes(&[1; 32])));
        w.receipts = Some(SigningKey::from_bytes(&[9; 32]).verifying_key().to_bytes());
        (w, asked)
    }

    fn lease() -> Lease {
        Lease { owner: [3; 32], bundle: [4; 32], k: 2, m: 1, piece: 1, id: [5; 32], root: [6; 32], piece_len: 10 }
    }

    fn signed(l: &Lease, stripes: bool) -> String {
        let key = SigningKey::from_bytes(&[9; 32]);
        let mut r = Receipt { owner: l.owner, id: l.id, place: 7, gen: 1, by: key.verifying_key().to_bytes(), sig: [0; 64], stripe: None };
        let m = if stripes {
            let p = StripePiece { bundle: l.bundle, k: l.k, m: l.m, piece: l.piece };
            r.stripe = Some(p);
            Receipt::stripe_message(&l.owner, &p, 7, 1)
        } else {
            Receipt::message(&l.owner, &l.id, 7, 1)
        };
        r.sig = Signer::sign(&key, &m).to_bytes();
        hex(&r.encode())
    }

    #[test]
    fn a_worker_of_0_46_is_asked_by_the_stripe_and_its_receipt_taken() {
        let l = lease();
        let by_stripe = stripe_lease_name(&l);
        let name = by_stripe.clone();
        let (w, asked) = worker(move |op, asked| match (op, asked == name) {
            (_, false) => (400, json!("not a lease")),
            ("claim", _) => (200, json!({ "granted": true, "gen": 0 })),
            _ => (200, json!({ "committed": true, "receipt": signed(&lease(), true) })),
        });
        assert_eq!(w.claim(&l, 1, 7, 0, 0), Claim::Granted(None));
        let r = w.commit(&l, 1, 0).expect("the released Worker's receipt");
        assert!(r.matches(&l) && r.stripe.is_some() && w.trusts(&r));
        // on disk and back, as the box keeps it; another piece's it is not
        let back = Receipt::decode(&r.encode()).unwrap();
        assert_eq!(back, r);
        assert!(!back.matches(&Lease { piece: 0, ..l }) && !back.matches(&Lease { owner: [8; 32], ..l }));
        assert_eq!(*asked.lock().unwrap(), vec![format!("claim {}", lease_name(&l)), format!("claim {by_stripe}"), format!("commit {by_stripe}")]);
    }

    // the stripe is told to a Worker that knows nothing else, never to one
    // that is failing, refusing or away
    #[test]
    fn a_worker_of_this_release_never_hears_the_stripe() {
        let l = lease();
        let (w, asked) = worker(|op, _| match op {
            "claim" => (200, json!({ "granted": true, "gen": 3 })),
            _ => (200, json!({ "committed": true, "receipt": signed(&lease(), false) })),
        });
        assert_eq!(w.claim(&l, 1, 7, 0, 0), Claim::Granted(Some(3)));
        assert!(w.commit(&l, 1, 0).is_some_and(|r| r.stripe.is_none()));
        assert!(asked.lock().unwrap().iter().all(|a| a.ends_with(&lease_name(&l))));
        for (status, body) in [(200, json!({ "granted": false })), (429, json!("busy")), (500, json!("not a lease")), (403, json!("no")), (400, json!("bad message"))] {
            let (w, asked) = worker(move |_, _| (status, body.clone()));
            assert_eq!(w.claim(&l, 1, 7, 0, 0), Claim::Refused);
            assert_eq!(*asked.lock().unwrap(), vec![format!("claim {}", lease_name(&l))], "HTTP {status}");
        }
    }
}

#[cfg(test)]
mod fleet_boxes_tests {
    use super::*;
    use std::io::{Read, Write};

    // a Worker whose answers are `answers` in turn, the last one to every try
    // from there on; None never answers. Each try has a thread of its own, so
    // a slow one holds up no other
    fn worker(answers: Vec<Option<(u16, &'static str)>>) -> String {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for (n, c) in server.incoming().enumerate() {
                let Ok(mut c) = c else { return };
                let answer = answers[n.min(answers.len() - 1)];
                std::thread::spawn(move || {
                    let (mut request, mut some) = (Vec::new(), [0; 4096]);
                    // whole, or until the asker has given up
                    while answer.is_none() || !request.ends_with(b"\r\n\r\n{}") {
                        match c.read(&mut some) {
                            Ok(n) if n > 0 => request.extend_from_slice(&some[..n]),
                            _ => return,
                        }
                    }
                    let Some((status, body)) = answer else { return };
                    let _ = write!(c, "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                });
            }
        });
        at
    }

    #[test]
    fn one_hung_or_bad_answer_is_asked_again() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[1; 32]).verifying_key().to_bytes();
        let list = Some((200, r#"{"boxes":[]}"#));
        let (total, each) = (Duration::from_secs(6), Duration::from_secs(1));
        for first in [None, Some((500, "no")), Some((200, "not json"))] {
            let at = worker(vec![first, list]);
            assert_eq!(fleet_boxes_within(&at, &key, total, each).unwrap(), Vec::new(), "{first:?}");
        }
        // a Worker that never answers is given up on in time
        let at = worker(vec![None]);
        let began = std::time::Instant::now();
        assert!(fleet_boxes_within(&at, &key, Duration::from_secs(3), each).is_err());
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}
