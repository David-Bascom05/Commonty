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
use commonty_network::kept::Rec;
use commonty_storage::account::{Account, MOST_ACCOUNT_BYTES};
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
