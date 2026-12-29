// "My servers" (docs/design/games.md, How a guest's device reaches its
// server): the one thing any box tells a guest's device that is not about a
// server on that box. The device shows its account's chain and, just after it
// took an invite, the signed record of that server's guests; the box takes
// both as it takes any record and passes them to the other boxes, then answers
// with the servers whose networks its records have the device on now: the
// controller's signed placement, the two addresses there, and the fleet's
// relays. Never a house address, the users log, the ledger or another's chain.
// A guest who reaches nothing and a stranger get the same empty answer.
//
// Two ways in, one answer: a device already on a server's network asks that
// server's box on the game protocol (game.rs, `{"servers":{..}}`); any other
// (new, or its server moved, to whatever box it finds) sends the same as a
// signed frame (Op::Servers) through the storage Worker's relay, with a
// one-time key the answer is sealed to, so the Worker reads neither a server
// nor a relay's address.
use crate::reach::Book;
use crate::relay_gate::{BoxGuests, Guests};
use crate::server::SKEW;
use crate::wire::{now, Answer, Key, Request, Status};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use commonty_network::addr::{node4, node6, NetId};
use commonty_network::book::{self, Signed};
use commonty_accounts_guests::access::{may, Action};
use commonty_network::kept::Rec;
use commonty_network::records::thing_place;
use commonty_network::rules::{Kind, Network, Node, Role};
use commonty_storage::account::{Account, MOST_ACCOUNT_BYTES};
use commonty_transport::NodeKey;
use serde_json::{json, Value};

/// records of its servers' guests a device may bring in one ask
const MOST_RECORDS: usize = 4;

pub struct MyServers {
    pub guests: BoxGuests,
    /// the reach book, for the relays
    pub book: Box<dyn Fn() -> Book + Send + Sync>,
}

/// What a guest's device asks with: its chain, and the records an accept was
/// answered with (kept::guest_records)
pub fn asking(chain: &Account, records: &[Vec<u8>]) -> Value {
    let records: Vec<_> = records.iter().map(|r| String::from_utf8_lossy(r)).collect();
    json!({ "chain": STANDARD.encode(chain.encode()), "records": records })
}

impl MyServers {
    /// The servers the device `from` reaches, by what it shows
    pub fn list(&self, from: &Key, ask: &Value) -> Value {
        let servers = self.servers(from, ask).unwrap_or_default();
        // the relays that passed their check, all of them: a box sits on any
        // and does not say which (transport.md). To a guest of a server only
        let relays = if servers.is_empty() { json!([]) } else { (self.book)().for_guest().to_json()["records"].clone() };
        json!({ "servers": servers, "relays": relays })
    }

    /// A record of the guests of a server on this box (`here`), brought by a
    /// device that may invite to it: taken as any record is, so only what
    /// the names key signed and only if newer, and passed on. The number of
    /// the one held after that
    pub fn told(&self, here: &NodeKey, from: &NodeKey, record: &str) -> Result<Option<u64>, String> {
        let Some(Rec::GuestsAt { body, .. }) = Rec::decode(record.as_bytes()) else { return Err("not a record of a server's guests".into()) };
        let thing = serde_json::from_str::<Value>(&body).ok().and_then(|b| b["thing"].as_str().map(String::from)).unwrap_or_default();
        let place = thing_place(&self.guests.keeper.facts(now()), here, &thing, from);
        if !may(place, Action::Invite) {
            return Err("no game server of yours on this box".into());
        }
        self.guests.feed.offer(vec![record.as_bytes().to_vec()]);
        Ok(self.guests.keeper.server_record(&thing).map(|(n, _)| n))
    }

    fn servers(&self, from: &Key, ask: &Value) -> Option<Vec<Value>> {
        let chain = ask["chain"].as_str().filter(|c| c.len() <= MOST_ACCOUNT_BYTES * 4 / 3 + 4)?;
        let a = Account::decode(&STANDARD.decode(chain).ok()?).ok()?;
        // its own chain, and a guest's: nothing else is looked at or passed
        // on. The log is asked before a long chain's signatures are checked:
        // a stranger's costs a lookup
        if a.links.is_empty() || a.member(from).is_none() || !self.guests.keeper.is_guests(&a) || !a.valid() || !self.guests.shows(&a) {
            return None;
        }
        let records: Vec<Vec<u8>> = ask["records"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MOST_RECORDS)
            .filter_map(|r| r.as_str().map(|r| r.as_bytes().to_vec()))
            .filter(|r| matches!(Rec::decode(r), Some(Rec::GuestsAt { .. })))
            .collect();
        if !records.is_empty() {
            self.guests.feed.offer(records);
        }
        let node = |n: &commonty_network::rules::Node| json!({ "name": n.name, "owner": n.owner, "v6": n.v6, "v4": n.v4 });
        Some(
            self.guests
                .keeper
                .guest_servers(from, now())
                .into_iter()
                .map(|s| json!({ "thing": s.thing, "placement": s.placement, "server": node(&s.server), "me": node(&s.device) }))
                .collect(),
        )
    }

    /// The same as a signed frame: its body is `asking` with `key`, the
    /// one-time key the answer is sealed to
    pub fn answer(&self, req: &Request) -> Answer {
        if now().abs_diff(req.time) > SKEW {
            return Answer::status(Status::Stale, "signed too long ago or ahead");
        }
        let ask: Option<Value> = serde_json::from_slice(&req.body).ok();
        let to = ask.as_ref().and_then(|a| <[u8; 32]>::try_from(hex::decode(a["key"].as_str()?).ok()?).ok());
        let (Some(ask), Some(to)) = (ask, to) else {
            return Answer::status(Status::Bad, "the body names no one-time key");
        };
        let plain = self.list(&req.from, &ask).to_string();
        match crypto_box::PublicKey::from_bytes(to).seal(&mut crypto_box::aead::OsRng, plain.as_bytes()) {
            Ok(sealed) => Answer::ok(sealed),
            Err(_) => Answer::status(Status::Bad, "not a key to seal to"),
        }
    }
}

/// One server of a guest's device, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mine {
    pub thing: String,
    /// its network with the two nodes this device has to do with
    pub network: Network,
    /// the box it runs on, by the controller's placement, and until when
    pub carrier: Key,
    pub until: u64,
    /// the controller's count for it: the higher is the newer word
    pub seq: u64,
}

/// One server of an answer (`list`), as the device `me` takes it: the
/// placement is the controller's and still good, its box is one of `boxes`
/// (the signed list), and both addresses are those the names make. The box's
/// word is only whether an IPv4 address is this node's or a namesake's.
pub fn mine(v: &Value, me: &Key, controller: &ed25519_dalek::VerifyingKey, boxes: &[Key], now: u64) -> Option<Mine> {
    let placed: Signed = serde_json::from_value(v["placement"].clone()).ok()?;
    let h = book::check(controller, &placed, now)?;
    let p: book::Placement = serde_json::from_str(&placed.placement).ok()?;
    if h.kind != commonty_network::records::HostedKind::GameServer || v["thing"].as_str() != Some(&h.thing) || !boxes.contains(&h.carrier.0) {
        return None;
    }
    let id = NetId::of("game", h.thing.as_bytes());
    let node = |v: &Value, carrier: Key, role: Role| {
        let part = |k: &str| v[k].as_str().filter(|s| !s.is_empty() && commonty_network::addr::label(s) == *s).map(String::from);
        let mut n = Node { name: part("name")?, owner: part("owner")?, carrier: commonty_transport::NodeKey(carrier), role, hosted: role == Role::Hub, v6: std::net::Ipv6Addr::UNSPECIFIED, v4: None };
        (n.v6, n.v4) = (node6(&id, &n.key()), (!v["v4"].is_null()).then(|| node4(&id, &n.key())));
        (v["v6"] == json!(n.v6) && v["v4"] == json!(n.v4)).then_some(n)
    };
    let (server, device) = (node(&v["server"], h.carrier.0, Role::Hub)?, node(&v["me"], *me, Role::Guest)?);
    if server.name != h.name || server.key() == device.key() {
        return None;
    }
    let network = Network { id, kind: Kind::Game, label: server.owner.clone(), nodes: vec![server, device] };
    Some(Mine { thing: h.thing, network, carrier: h.carrier.0, until: p.until, seq: p.seq })
}

/// The relays of an answer: those of the signed list's boxes, each signed by
/// its box and vouched for by the storage Worker.
pub fn relays(v: &Value, worker: &Key, boxes: &[Key], now: u64) -> Vec<commonty_transport::RelaySpec> {
    let mut book = Book::from_json(&json!({ "records": v["relays"] }), worker, now);
    book.keep_only(boxes);
    book.records.values().filter_map(|r| r.relay_record()).filter(|r| r.ok).map(|r| r.spec).collect()
}

/// Asks the box `store` reaches, by a frame: a device no box knows yet.
pub fn ask(store: &crate::remote::RemoteStore, asking: &Value) -> std::io::Result<Value> {
    let bad = |e: &str| std::io::Error::other(format!("my servers: {e}"));
    let once = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
    let mut body = asking.clone();
    body["key"] = json!(hex::encode(once.public_key().to_bytes()));
    let a = store.call(crate::wire::Op::Servers, "", 0, 0, body.to_string().into_bytes())?;
    if a.status != Status::Ok {
        return Err(bad(&format!("{:?}", a.status)));
    }
    let plain = once.unseal(&a.body).map_err(|_| bad("the answer does not open"))?;
    serde_json::from_slice(&plain).map_err(|_| bad("not an answer"))
}
