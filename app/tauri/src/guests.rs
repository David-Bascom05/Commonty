//! Guests at game servers, on this device (docs/design/games.md, Guests).
//! A member who manages a server makes a link: a fresh secret, the names
//! log's guest invite and the guestbook's invite for the key it makes, then
//! the secret is shown once in the link and kept nowhere. The link's holder
//! signs up as a guest with it (account.rs, `guest_hold`, `guest_create`), or
//! a guest already here opens it to add the server. Revoking and leaving are
//! guestbook steps; each step's answer is the newly signed ledger, kept and
//! offered to the box at once, as members' devices offer it after a read.
use crate::device::{now, Device};
use crate::signin::Speak;
use commonty_accounts::codes::{guest_key, guest_link, guest_seed, new_secret, parse_guest_link};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_guests as rules;
use commonty_accounts_worker::guestbook::Act;
use commonty_accounts_worker::wire::Act as Step;
use commonty_network::book::Records;
use commonty_storage::keys::DeviceKey;
use serde_json::{json, Value};
use std::sync::Arc;

pub(crate) const LINK_GONE: &str = "That link was used already or taken back: ask for a new one";
pub(crate) const LINK_OLD: &str = "That link has expired: ask for a new one";

/// A refusal of the users Worker in plain words (its own are the rules'
/// names, `refused: NoInvite`)
pub(crate) fn plain(e: String) -> String {
    let says = |w: &str| e.contains(w);
    if says("NameHeld") || says("HeldByOther") || says("refused: Held") {
        "That username is taken: pick another".into()
    } else if says("Expired") {
        LINK_OLD.into()
    } else if says("NoInvite") || says("NotInvited") || says("HasAccount") || says("TokenInUse") || says("BadProof") {
        LINK_GONE.into()
    } else if says("(429)") || says("too many guest sign-ups") || says("TooMany") {
        "Too many sign-ups just now: wait a while and try again".into()
    } else if says("IsMember") {
        "Members join a server from its owner's invite, not a guest link".into()
    } else if says("NotManager") || says("NotMember") {
        "Only the server's owner and managers invite guests".into()
    } else if says("BadName") {
        "That username is 2 to 39 lowercase letters, numbers and single hyphens".into()
    } else {
        e
    }
}

/// A server's thing from what the window names: `thing` whole, or `name`
/// for one of this account's own
fn thing_of(action: &Value, account: &Key) -> Result<String, String> {
    let thing = match (action["thing"].as_str(), action["name"].as_str()) {
        (Some(t), _) => t.to_string(),
        (None, Some(n)) => rules::game_thing(account, n),
        _ => return Err("which server?".into()),
    };
    rules::thing_owner(&thing).map(|_| thing).ok_or_else(|| "not a game server".into())
}

fn hex32(s: &str) -> Result<Key, String> {
    commonty_accounts::users::hex32(s)
}

impl Device {
    /// The window's guest steps: `invite`, `revoke`, `list` (a server's
    /// guests), `servers` (a guest's own), `open` (a guest takes a link)
    /// and `leave`
    pub fn guests(&self, action: &Value) -> Result<Value, String> {
        let account = self.account_key()?;
        match action["do"].as_str() {
            Some("invite") => self.guest_invite(&account, &thing_of(action, &account)?),
            Some("revoke") => {
                let thing = thing_of(action, &account)?;
                let guest = hex32(action["guest"].as_str().ok_or("which guest?")?)?;
                self.guest_step(&account, &Act::Revoke { guest: hex::encode(guest), thing: thing.clone() })?;
                Ok(json!({ "guests": self.guests_at(&thing) }))
            }
            Some("list") => {
                let thing = thing_of(action, &account)?;
                self.ledger_read(&account);
                Ok(json!({ "guests": self.guests_at(&thing) }))
            }
            Some("servers") => Ok(json!({ "servers": self.guest_servers(&account) })),
            Some("server") => self.guest_server(&account, &thing_of(action, &account)?),
            Some("join") => self.guest_join(&account, &thing_of(action, &account)?),
            Some("open") => self.guest_open(&account, action["link"].as_str().ok_or("paste the link")?),
            Some("leave") => {
                let thing = thing_of(action, &account)?;
                self.guest_step(&account, &Act::Leave { thing: Some(thing) })?;
                Ok(json!({ "servers": self.guest_servers(&account) }))
            }
            _ => Err("not a guest step".into()),
        }
    }

    fn me(&self) -> Result<Arc<dyn DeviceKey>, String> {
        self.with_client(|c| Ok(c.device_key()))
    }

    // one guestbook step by this device, its ledger kept and offered
    fn guest_step(&self, account: &Key, act: &Act) -> Result<(), String> {
        let users = self.users()?;
        let me = self.me()?;
        let ledger = users.guest_step(account, &Speak(me.as_ref()), act).map_err(plain)?;
        self.ledger_taken(&users, &ledger);
        Ok(())
    }

    // a member's device reads the ledger as it shows a server's guests (the
    // feed brings a guest its own); what cannot be read waits for the next
    fn ledger_read(&self, account: &Key) {
        if self.bound().is_some_and(|b| b.guest) {
            return;
        }
        let (Ok(users), Ok(me)) = (self.users(), self.me()) else { return };
        if let Ok(v) = users.guests_ledger(account, &Speak(me.as_ref())) {
            let _ = self.privnet_keeper();
            self.privnet.set_ledger(&v, true);
        }
    }

    // a ledger a step answered: kept, and offered to the box with the rest
    fn ledger_taken(&self, users: &Users, ledger: &Value) {
        let _ = self.privnet_keeper();
        self.privnet.set_ledger(ledger, false);
        self.feed.offer(self.privnet.offered(&users.records(), users.signed_head(), &users.access_held()));
    }

    // a member's link to a server they manage: the names log's guest invite
    // and the guestbook's, for the key the link's secret makes. The secret
    // leaves only in the link
    fn guest_invite(&self, account: &Key, thing: &str) -> Result<Value, String> {
        if self.bound().is_some_and(|b| b.guest) {
            return Err("guests invite nobody".into());
        }
        let users = self.users()?;
        let me = self.me()?;
        let secret = new_secret()?;
        let token = Speaker::public(&guest_key(&secret));
        let st = users.state()?;
        let names = Step::Names(Entry { signer: *account, seq: Users::next_names_seq(&st, account), action: Action::InviteGuest(token), at: 0 });
        users.submit(vec![users.signed(&names, &Speak(me.as_ref()))], json!({})).map_err(plain)?;
        let ledger = users.guest_step(account, &Speak(me.as_ref()), &Act::Invite { thing: thing.to_string(), token: hex::encode(token) }).map_err(plain)?;
        self.ledger_taken(&users, &ledger);
        Ok(json!({ "link": guest_link(&self.cfg.domain, &secret), "expires": now() + rules::INVITE_LIFE }))
    }

    // a guest signed in here takes another link: only the server is added
    fn guest_open(&self, account: &Key, link: &str) -> Result<Value, String> {
        if !self.bound().is_some_and(|b| b.guest) {
            return Err("This link is for someone new to Commonty: send it on to them".into());
        }
        let secret = parse_guest_link(link)?;
        let token = Speaker::public(&guest_key(&secret));
        let proof = rules::prove(&guest_seed(&secret), account);
        let accept = Act::Accept { token: hex::encode(token), name: self.display_name(account), proof: hex::encode(proof) };
        self.guest_step(account, &accept)?;
        Ok(json!({ "servers": self.guest_servers(account) }))
    }

    // the display name this guest took first, kept by the ledger
    fn display_name(&self, account: &Key) -> String {
        let held = self.privnet.held().map(|k| k.guests()).unwrap_or_default();
        held.guests.iter().find(|g| &g.key == account).map(|g| g.name.clone()).or_else(|| self.bound().map(|b| b.username)).unwrap_or_default()
    }

    // a name the shown state lacks (a guest who signed up since) is read afresh, once
    fn username_of(&self, k: &Key) -> Option<String> {
        let find = |st: &commonty_accounts_worker::service::State| st.names.accounts.iter().find(|a| &a.key == k).map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned());
        find(&self.users().ok()?.display_state().0).or_else(|| find(&self.fresh_state().ok()?))
    }

    /// A server's guests, by the ledger this device holds
    pub(crate) fn guests_at(&self, thing: &str) -> Vec<Value> {
        let g = self.privnet.held().map(|k| k.guests()).unwrap_or_default();
        rules::reaching(&g, thing)
            .iter()
            .map(|k| {
                let name = g.guests.iter().find(|x| &x.key == k).map(|x| x.name.clone()).unwrap_or_default();
                json!({ "id": hex::encode(k), "name": name, "username": self.username_of(k), "guest": true })
            })
            .collect()
    }

    /// The servers a guest reaches, by its grants: each with its owner and
    /// its address on the game network
    pub(crate) fn guest_servers(&self, account: &Key) -> Vec<Value> {
        let g = self.privnet.held().map(|k| k.guests()).unwrap_or_default();
        rules::things_of(&g, account)
            .iter()
            .filter_map(|thing| {
                let owner = rules::thing_owner(thing)?;
                let name = thing.rsplit(':').next()?.to_string();
                let by = self.username_of(&owner).unwrap_or_default();
                let address = format!("{name}.{}.internal", commonty_network::addr::label(&by));
                Some(json!({ "thing": thing, "name": name, "owner": by, "address": address }))
            })
            .collect()
    }
}

// how long a box has to answer about a server
const ASK_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

impl Device {
    // one of this guest's servers, as the ledger names it
    fn guest_server_of(&self, account: &Key, thing: &str) -> Result<Value, String> {
        self.guest_servers(account).into_iter().find(|s| s["thing"] == thing).ok_or_else(|| "you are not invited to that server".into())
    }

    // what the server's box says of it to this device, over its game
    // protocol (commonty_storage_net::game: a guest sees whether it is up,
    // who plays and which mods): None when its box is not known or not reached
    fn game_ask(&self, thing: &str, node: &str, req: Value) -> Option<Value> {
        let keeper = self.privnet.held()?;
        let carrier = keeper.facts(now()).hosted.iter().find(|h| h.thing == thing)?.carrier;
        let (addr, t, rt) = self.with_client(|c| self.net.box_dial_key(c, &carrier.0).ok_or_else(String::new)).ok()?;
        let ask = json!({ "node": node, "req": req }).to_string();
        let got = rt.block_on(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            tokio::time::timeout(ASK_WAIT, async {
                let conn = t.dial(&addr, commonty_storage_net::game::ALPN).await.ok()?;
                let mut s = conn.open().await.ok()?;
                s.send.write_all(ask.as_bytes()).await.ok()?;
                s.send.shutdown().await.ok()?;
                let mut out = Vec::new();
                (&mut s.recv).take(1 << 20).read_to_end(&mut out).await.ok()?;
                Some(out)
            })
            .await
            .ok()
            .flatten()
        })?;
        serde_json::from_slice::<Value>(&got).ok()?.get("ok").cloned()
    }

    // a guest's server page: its address, and whether it is up, who plays
    // and which mods to install where its box answers. No settings,
    // console or logs (games.md, Guests)
    fn guest_server(&self, account: &Key, thing: &str) -> Result<Value, String> {
        let mut s = self.guest_server_of(account, thing)?;
        let node = s["address"].as_str().unwrap_or_default().trim_end_matches(".internal").to_string();
        let status = self.game_ask(thing, &node, json!({ "do": "status" }));
        let (label, tone) = match &status {
            Some(v) if v["asleep"] == true => ("Asleep", "idle"),
            Some(v) if v["status"] == "running" => ("Running", "ok"),
            Some(v) if v["status"] == "starting" => ("Starting", "busy"),
            Some(_) => ("Stopped", "idle"),
            None => ("Not reached", "idle"),
        };
        s["state"] = json!({ "label": label, "tone": tone });
        if status.is_some() {
            s["online"] = self.game_ask(thing, &node, json!({ "do": "players" })).map(|v| v["players"].clone()).unwrap_or(json!([]));
            s["mods"] = self.game_ask(thing, &node, json!({ "do": "mods" })).map(|v| v["mods"].clone()).unwrap_or(json!([]));
        }
        Ok(s)
    }

    // Join: a packet to the server's address on the game network, which
    // wakes it if it is asleep (the first try from the game may time out
    // while it boots)
    fn guest_join(&self, account: &Key, thing: &str) -> Result<Value, String> {
        let s = self.guest_server_of(account, thing)?;
        let address = s["address"].as_str().unwrap_or_default().to_string();
        let (stack, ip) = self.privnet.reach(&address).ok_or("not on the server's network yet: the app is still connecting")?;
        let (_, rt, _) = self.net.router().ok_or("not connected")?;
        rt.block_on(async move {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), stack.open(std::net::SocketAddr::new(ip, 1))).await;
        });
        Ok(json!({ "address": address }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_read_in_plain_words() {
        assert_eq!(plain("the users service refused (409): refused: NoInvite".into()), LINK_GONE);
        assert_eq!(plain("the users service refused (409): refused: Expired".into()), LINK_OLD);
        assert!(plain("the users service refused (409): refused: NameHeld".into()).contains("taken"));
        assert!(plain("the users service refused (429): too many guest sign-ups: wait a while and try again".into()).contains("Too many"));
        assert_eq!(plain("no route".into()), "no route");
    }

    #[test]
    fn a_server_is_named_whole_or_by_its_name_for_ones_own() {
        let me = [7u8; 32];
        let t = thing_of(&json!({ "name": "craft" }), &me).unwrap();
        assert_eq!(t, rules::game_thing(&me, "craft"));
        assert_eq!(thing_of(&json!({ "thing": t }), &[1; 32]).unwrap(), rules::game_thing(&me, "craft"));
        assert!(thing_of(&json!({ "thing": "photos:x" }), &me).is_err());
        assert!(thing_of(&json!({}), &me).is_err());
    }
}
