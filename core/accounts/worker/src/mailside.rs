// The users Worker's half of mail (docs/internal/mail.md, Interfaces): it
// publishes the names table the mail Worker routes by, signed with the names
// key, and asks it for notices to members' outside addresses, signed with
// the users key. Both keys are Ed25519 seeds held as Worker secrets
// (NAMES_SEED, USERS_SEED). The outbox holds what is still to be asked; a
// notice to an address not confirmed yet waits and is asked again, and is
// dropped after GIVE_UP. The Durable Object's alarm (or the local service's
// pump) sends what is due: `mail_due`, then `mail_answered` per answer.

use crate::service::{event_key, Event, Failure, Reply, Service, Writes};
use crate::wire::hex32;
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::{self, DEVICE};
use ed25519_dalek::{Signer, SigningKey};
use rand_core::{CryptoRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// what the mail Worker's signed requests and the names table are signed under
pub const NOTICE_CONTEXT: &str = "commonty mail worker v1\n";
pub const NAMES_CONTEXT: &str = "commonty mail names v1\n";
// a notice to an address not confirmed yet is asked again this often
pub const RETRY_SECS: u64 = 10 * 60;
// a names table the mail Worker did not take is sent again this soon, and
// more and more slowly the longer none was taken, to REPUBLISH_SECS: mail from
// outside waits while the table there is old, and a long outage costs no more
// requests than a day without one
pub const TABLE_RETRY_SECS: u64 = 60;
// and given up after this long
pub const GIVE_UP: u64 = 14 * 24 * 60 * 60;
// the names table is signed again this often, so its age bounds how stale
// a ban or a removed device can be at the mail Worker (which refuses changes
// on a table older than three of these)
pub const REPUBLISH_SECS: u64 = 300;
pub const MAILKEY_DOMAIN: &[u8] = b"commonty-accounts-mail-key/v1\0";

// at most this many notices asked of the mail Worker at a time
pub const MAIL_BATCH: usize = 64;

pub struct MailSide {
    pub names: SigningKey,
    pub users: SigningKey,
    // invite links start here (the mail Worker's LINK_ORIGIN)
    pub link_origin: String,
}

// an account's mail key: X25519 of its current key generation (commonty-mail's
// keys::mail_public), published by one of its ways
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailKey {
    pub gen: u64,
    pub key: String,
    pub seq: u64,
    // the device that published it (hex): removing it drops the key
    #[serde(default)]
    pub by: String,
    // its signature of mail_key_bytes, so a sender checks the key itself
    // rather than take any Worker's word for it
    #[serde(default)]
    pub sig: String,
}

// what a way signs to publish its account's mail key
pub fn mail_key_bytes(owner: &Key, account: &Key, by: &Key, seq: u64, gen: u64, key: &Key) -> Vec<u8> {
    let mut b = MAILKEY_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&seq.to_be_bytes());
    b.extend_from_slice(&gen.to_be_bytes());
    b.extend_from_slice(key);
    b
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Publish(u64),
    Event(u64),
}

// one request for the mail Worker: POST `path` with `body` (JSON)
#[derive(Clone, Debug)]
pub struct MailRequest {
    pub target: Target,
    pub path: &'static str,
    pub body: String,
}

impl Service {
    pub fn set_mail(&mut self, m: Option<MailSide>) {
        // the names key also signs each access change's place
        self.access.attester = m.as_ref().map(|m| m.names.clone());
        self.mail = m;
    }

    // the names key alone, for a service with no mail side (tests, local)
    #[doc(hidden)]
    pub fn set_names_key(&mut self, k: ed25519_dalek::SigningKey) {
        self.access.attester = Some(k);
    }

    // POST /v1/mail-key {account, gen, key, by, seq, signature}
    pub(crate) fn set_mail_key(&mut self, body: &[u8]) -> Result<Reply, Failure> {
        use crate::wire::Malformed;
        #[derive(Deserialize)]
        struct Req {
            account: String,
            gen: u64,
            key: String,
            by: String,
            seq: u64,
            signature: String,
        }
        let bad = || Failure::Malformed(Malformed::Json);
        let r: Req = serde_json::from_slice(body).map_err(|_| bad())?;
        let account = hex32(&r.account).map_err(Failure::Malformed)?;
        let by = hex32(&r.by).map_err(Failure::Malformed)?;
        let key = hex32(&r.key).map_err(Failure::Malformed)?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        if !crate::wire::ed_ok(&by, &mail_key_bytes(&self.owner(), &account, &by, r.seq, r.gen, &key), &sig) {
            return Err(Failure::BadSignature);
        }
        // Only a device listed now publishes (its key opens the generation;
        // a security key, passkey or password never runs the inbox), or the
        // recovery key's root.
        let st = self.state();
        if !commonty_accounts_core::log::is_member(&st.names, &account) {
            return Err(Failure::SignIn(signin::SignInRefused::Removed));
        }
        let Some(i) = signin::find(&st.signin, &account) else {
            return Err(Failure::SignIn(signin::SignInRefused::NotRegistered));
        };
        let ways = &st.signin.accounts[i];
        let is_root = ways.root == by;
        if !is_root && !ways.ways.iter().any(|w| w.key == by && w.kind == DEVICE) {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        // publishing the mail key redirects mail
        self.permits(st, &account, &by, signin::Power::Redirect)?;
        // One step at a time: the sequence by one, the generation the same or
        // the next (a revoke moves it by one; the root, taking the account
        // back, may skip). The Worker cannot see the account's chain on the
        // boxes, so a device listed now is trusted for this; a revoked one is
        // cut off with its key dropped (service.rs).
        match self.mail_keys.get(&account) {
            Some(old) => {
                if r.seq != old.seq + 1 {
                    return Err(Failure::SignIn(signin::SignInRefused::Replayed));
                }
                if r.gen < old.gen || (r.gen > old.gen + 1 && !is_root) {
                    return Err(Failure::SignIn(signin::SignInRefused::Replayed));
                }
            }
            // the count goes on after the key was dropped, and the generation
            // is never an older one; an app that does not know the count
            // begins at 1 again
            None => {
                let (seq, gen) = self.mail_counts.get(&account).copied().unwrap_or_default();
                if (r.seq != 1 && r.seq != seq + 1) || r.gen < gen {
                    return Err(Failure::SignIn(signin::SignInRefused::Replayed));
                }
            }
        }
        let mk = MailKey {
            gen: r.gen,
            key: hex::encode(key),
            seq: r.seq,
            by: hex::encode(by),
            sig: hex::encode(sig),
        };
        let mut reply = Reply::json(json!({ "ok": true }));
        reply.writes.put.insert(format!("x:{}", hex::encode(account)), serde_json::to_string(&mk).unwrap_or_default());
        reply.writes.put.insert("s:dir".into(), "1".into());
        self.mail_keys.insert(account, mk);
        self.dir_dirty = true;
        Ok(reply)
    }

    // The key goes, its count and generation stay: a sender takes no key that
    // counts lower than one they saw
    pub(crate) fn drop_mail_key(&mut self, account: &Key, w: &mut Writes) {
        let Some(old) = self.mail_keys.remove(account) else { return };
        let hexed = hex::encode(account);
        w.delete.push(format!("x:{hexed}"));
        let had = self.mail_counts.entry(*account).or_default();
        *had = (had.0.max(old.seq), had.1.max(old.gen));
        w.put.insert(format!("y:{hexed}"), format!("{}:{}", had.0, had.1));
    }

    // no key now, and the count of the last one for the next to go on from
    pub(crate) fn no_mail_key(&self, account: &str) -> Reply {
        let mut reply = Reply::error(404, "no mail key");
        if let Some((seq, _)) = hex32(account).ok().and_then(|k| self.mail_counts.get(&k)) {
            reply.body = json!({ "error": "no mail key", "seq": seq }).to_string();
        }
        reply
    }

    // What a Worker that lies would serve, unchecked: for the tests of
    // clients that must not believe it
    #[doc(hidden)]
    pub fn serve_mail_key_unchecked(&mut self, account: Key, m: MailKey) {
        self.mail_keys.insert(account, m);
    }

    pub fn mail_key(&self, account: &Key) -> Option<MailKey> {
        self.mail_keys.get(account).cloned()
    }

    // The names table: every account with its names (current first), the
    // keys of its devices, and its mail key
    pub fn names_table(&self, seq: u64) -> String {
        self.names_table_at(seq, self.state().names.now)
    }

    // `issued`: when it was signed; the mail Worker refuses new mail and
    // changes on a table older than its limit, so it is republished every
    // REPUBLISH_SECS even when nothing changed
    pub fn names_table_at(&self, seq: u64, issued: u64) -> String {
        let st = self.state();
        let accounts: Vec<Value> = st
            .names
            .accounts
            .iter()
            .map(|a| {
                let mut names = vec![String::from_utf8_lossy(a.name.bytes()).into_owned()];
                names.extend(a.old.iter().map(|n| String::from_utf8_lossy(n.bytes()).into_owned()));
                // a removed account keeps its names here (never freed) but
                // no device and no mail key: nothing reaches it any more
                let member = commonty_accounts_core::log::is_member(&st.names, &a.key);
                let devices: Vec<String> = signin::find(&st.signin, &a.key)
                    .filter(|_| member)
                    .map(|i| {
                        st.signin.accounts[i]
                            .ways
                            .iter()
                            .filter(|w| w.kind == DEVICE)
                            .map(|w| hex::encode(w.key))
                            .collect()
                    })
                    .unwrap_or_default();
                let mail = self
                    .mail_keys
                    .get(&a.key)
                    .filter(|_| member)
                    .map(|m| json!({ "gen": m.gen, "key": m.key }))
                    .unwrap_or(Value::Null);
                // the account's ban state, checked by the mail Worker itself:
                // banned, nothing new goes in or out; reading lasts until the
                // deadline (docs/design/accounts.md, Bans and download access)
                let policy = match (commonty_accounts_core::policy::current(&st.policies, &a.key).status, st.closed(&a.key)) {
                    // closed by its owner: as a ban's download time, to the
                    // close's deadline; expired: purged (closing.rs)
                    (_, crate::closing::Status::Expired { .. }) => json!({ "state": "purged" }),
                    (commonty_accounts_core::policy::Status::Active, c @ crate::closing::Status::Closed { .. }) => {
                        json!({ "state": "export", "deadline": c.until().unwrap_or(0) })
                    }
                    (s, _) => match s {
                    commonty_accounts_core::policy::Status::Active => json!({ "state": "active" }),
                    commonty_accounts_core::policy::Status::Export { deadline, .. } => json!({ "state": "export", "deadline": deadline }),
                    commonty_accounts_core::policy::Status::Purged { .. } => json!({ "state": "purged" }),
                    },
                };
                // a guest's names hold their place, and no mail goes to or from them
                // (docs/design/games.md, Guests)
                if commonty_accounts_core::log::is_guest_account(a) {
                    return json!({ "account": hex::encode(a.key), "names": names, "devices": [], "mail": null, "policy": policy, "guest": true });
                }
                json!({ "account": hex::encode(a.key), "names": names, "devices": devices, "mail": mail, "policy": policy })
            })
            .collect();
        // purged accounts: the mail Worker drops what it holds for them
        let mut purged: Vec<String> = st.policies.iter().filter(|p| matches!(p.status, commonty_accounts_core::policy::Status::Purged { .. }))
            .map(|p| hex::encode(p.account)).collect();
        purged.extend(st.closing.iter().filter(|c| matches!(c.status, crate::closing::Status::Expired { .. })).map(|c| hex::encode(c.account)));
        purged.sort();
        purged.dedup();
        json!({ "seq": seq, "issued": issued, "accounts": accounts, "purged": purged }).to_string()
    }

    fn signed_notice<R: RngCore + CryptoRng>(&self, m: &MailSide, rng: &mut R, mut msg: Value, now: u64) -> String {
        let mut nonce = [0u8; 16];
        rng.fill_bytes(&mut nonce);
        msg["at"] = json!(now);
        msg["nonce"] = json!(hex::encode(nonce));
        let message = msg.to_string();
        let sig = m.users.sign(format!("{NOTICE_CONTEXT}{message}").as_bytes());
        json!({
            "key": hex::encode(m.users.verifying_key().to_bytes()),
            "message": message,
            "sig": hex::encode(sig.to_bytes()),
        })
        .to_string()
    }

    // what to ask the mail Worker now, in order; `clock` is the time the
    // requests carry (the mail Worker takes them within two minutes of its
    // own), `now` what decides which are due (the same, but in tests)
    pub fn mail_due<R: RngCore + CryptoRng>(&mut self, now: u64, clock: u64, rng: &mut R) -> Vec<MailRequest> {
        let Some(m) = &self.mail else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if !self.dir_dirty && now >= self.dir_published_at.saturating_add(REPUBLISH_SECS) {
            self.dir_dirty = true;
        }
        if self.dir_dirty && self.dir_next_at <= now {
            let seq = self.dir_seq + 1;
            let table = self.names_table_at(seq, clock);
            let sig = m.names.sign(format!("{NAMES_CONTEXT}{table}").as_bytes());
            out.push(MailRequest {
                target: Target::Publish(seq),
                path: "/directory/publish",
                body: json!({ "table": table, "sig": hex::encode(sig.to_bytes()) }).to_string(),
            });
        }
        // a bounded batch each time: "Is this you?" first, the rest after
        let mut due: Vec<Event> = self.outbox.values().filter(|e| e.next_at <= now).cloned().collect();
        due.sort_by_key(|e| (e.event != "removal-asked" && e.event != "root-asked", e.n));
        due.truncate(MAIL_BATCH);
        for e in due {
            let msg = match (e.event.as_str(), e.step) {
                ("verify", _) | ("invite-created", 0) => json!({ "op": "verify", "email": e.to }),
                ("invite-created", _) => json!({
                    "op": "invite",
                    "email": e.to,
                    "by": e.by.clone().unwrap_or_else(|| "Commonty".into()),
                    "link": format!("{}/join#{}", m.link_origin, e.code.clone().unwrap_or_default()),
                }),
                ("device-added", _) => json!({
                    "op": "device",
                    "email": e.to,
                    "username": e.username.clone().unwrap_or_default(),
                    "device": format!("a {}", e.way.clone().unwrap_or_else(|| "device".into())),
                    "when": e.at,
                }),
                ("removal-asked", _) => {
                    let Some(r) = &e.removal else { continue };
                    let ask = |x: &str| {
                        let mut k = [0u8; 32];
                        hex::decode_to_slice(x, &mut k).ok().map(|_| k)
                    };
                    // the hold link names the ask and holds it until it would take effect
                    let token = match (r.hold, ask(&r.account), ask(&r.key), ask(&r.by)) {
                        (true, Some(account), Some(key), Some(by)) => Some(crate::held::token(
                            &m.users,
                            &crate::held::Ask { account, key, by, since: r.since, expires: r.until },
                        )),
                        _ => None,
                    };
                    json!({
                        "op": "removal",
                        "email": e.to,
                        "username": e.username.clone().unwrap_or_default(),
                        "way": e.way.clone().unwrap_or_else(|| "device".into()),
                        "asker": r.asker,
                        "when": e.at,
                        "until": r.until,
                        "hold": token,
                        "contestable": r.contestable,
                    })
                }
                ("root-asked", _) => {
                    let Some(r) = &e.removal else { continue };
                    json!({
                        "op": "root-ask",
                        "email": e.to,
                        "username": e.username.clone().unwrap_or_default(),
                        "when": e.at,
                        "until": r.until,
                    })
                }
                ("account-closed", _) => json!({
                    "op": "account-closed",
                    "email": e.to,
                    "username": e.username.clone().unwrap_or_default(),
                    "when": e.at,
                    "until": e.at.saturating_add(crate::closing::CLOSE_SECONDS),
                }),
                ("account-closing", _) => json!({
                    "op": "account-closing",
                    "email": e.to,
                    "username": e.username.clone().unwrap_or_default(),
                    "until": e.at.saturating_add(crate::closing::REMIND_BEFORE),
                }),
                // the address is forgotten only if nobody uses it now
                ("account-erased", _) => json!({
                    "op": "account-erased",
                    "email": e.to,
                    "username": e.username.clone().unwrap_or_default(),
                    "forget": e.forget && !self.address_in_use(&e.to, now),
                }),
                ("address-changed", _) => json!({
                    "op": "address-changed",
                    "email": e.to,
                    "username": e.username.clone().unwrap_or_default(),
                    "when": e.at,
                }),
                _ => continue,
            };
            out.push(MailRequest {
                target: Target::Event(e.n),
                path: "/notice",
                body: self.signed_notice(m, rng, msg, clock),
            });
        }
        out
    }

    // what the mail Worker answered; what to store
    pub fn mail_answered(&mut self, target: Target, status: u16, now: u64) -> Writes {
        let mut w = Writes::default();
        match target {
            Target::Publish(seq) => {
                // taken; or not newer than the table the mail Worker holds
                // (409): published again with a later number. Refused (422:
                // a name it will not take) or anything else: the same again
                // after a while, never skipped, so a revoke always arrives
                if status == 200 {
                    self.dir_seq = seq;
                    self.dir_dirty = false;
                    self.dir_published_at = now;
                    self.dir_refused = None;
                    w.put.insert("s:dir".into(), "0".into());
                    // kept, or every wake of the Durable Object would sign
                    // and send the table again
                    w.put.insert("s:dirat".into(), now.to_string());
                } else if status == 409 {
                    self.dir_seq = seq;
                } else {
                    // by the time of the last one taken, which is stored: the
                    // same after the Durable Object left memory in between
                    let late = now.saturating_sub(self.dir_published_at.saturating_add(REPUBLISH_SECS));
                    self.dir_next_at = now.saturating_add(late.clamp(TABLE_RETRY_SECS, REPUBLISH_SECS));
                    self.dir_refused = Some(status);
                }
                w.put.insert("s:dirseq".into(), self.dir_seq.to_string());
            }
            Target::Event(n) => {
                let Some(mut e) = self.outbox.get(&n).cloned() else {
                    return w;
                };
                let done = status == 200 && !(e.event == "invite-created" && e.step == 0);
                if done || now >= e.at.saturating_add(GIVE_UP) || status == 400 {
                    self.outbox.remove(&n);
                    w.delete.push(event_key(n));
                    return w;
                }
                if status == 200 {
                    // confirmation asked: the invite itself next
                    e.step = 1;
                    e.next_at = now;
                } else {
                    e.next_at = now.saturating_add(RETRY_SECS);
                }
                w.put.insert(event_key(n), serde_json::to_string(&e).unwrap_or_default());
                self.outbox.insert(n, e);
            }
        }
        w
    }

    // when the alarm should ring next, if anything waits
    pub fn next_mail_at(&self) -> Option<u64> {
        self.mail.as_ref()?;
        // a table that waits to be sent again waits for that alone: its
        // republishing time is past, and would ring every second
        let table = if self.dir_dirty { self.dir_next_at } else { self.dir_published_at.saturating_add(REPUBLISH_SECS) };
        Some(self.outbox.values().map(|e| e.next_at).fold(table, u64::min))
    }

    // the mail Worker refused the last table (its status), for the status page
    pub fn directory_refused(&self) -> Option<u16> {
        self.dir_refused
    }
}
