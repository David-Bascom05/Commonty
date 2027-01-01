// The users Worker's logic, without Cloudflare (docs/design/accounts.md,
// Names and Signing in). `handle` answers one request and says what the
// Durable Object must store: the object stores it before answering, and
// drops its state if storing fails, so storage and memory never part.
//
// What it keeps: the log (names and sign-in records, signed, hash-chained,
// append-only), and beside it, never in the log: name holds (30 minutes),
// password files and guess counts, the join mailbox new devices use, each
// account's outside email address (private) and the outbox of emails to send.

use crate::password;
use commonty_accounts_core::policy::{self, Purpose};
use crate::wire::{
    chain, email_bytes, hex32, hold_bytes, invites_bytes, parse, signed_bytes, to_entry, verify, Act, Hash, Kind, Malformed,
    Record, Sig, Signed,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use commonty_accounts_core::guess::{self, Guesses};
use commonty_accounts_core::hold::{self, Hold, HoldRefused};
use commonty_accounts_core::log::{self, holder, new_names, Action, Key, Names, Refused};
use commonty_accounts_core::signin::{self, new_sign_in, Change, SignIn, SignInRefused, PASSWORD};
use commonty_accounts_core::username::Name;
use rand_core::{CryptoRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Malformed(Malformed),
    BadSignature,
    Refused(Refused),
    SignIn(SignInRefused),
    Hold(HoldRefused),
    // a removal put on hold from the member's email: the recovery key decides it
    Held,
    // the stored log does not replay: never expected, the object refuses to serve
    Corrupt(u64),
    // an access record's rules refused the change (orgs.rs)
    Access(String),
    // paced: too many of something in a while (limits.rs)
    TooMany(String),
}

impl Failure {
    pub fn status(&self) -> u16 {
        match self {
            Failure::Malformed(_) => 400,
            Failure::BadSignature => 403,
            Failure::Refused(_) | Failure::SignIn(_) | Failure::Hold(_) | Failure::Held | Failure::Access(_) => 409,
            Failure::Corrupt(_) => 500,
            Failure::TooMany(_) => 429,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Failure::Malformed(m) => format!("malformed: {m:?}"),
            Failure::BadSignature => "bad signature".into(),
            Failure::Refused(r) => format!("refused: {r:?}"),
            Failure::SignIn(r) => format!("refused: {r:?}"),
            Failure::Hold(r) => format!("refused: {r:?}"),
            Failure::Held => "refused: Held".into(),
            Failure::Corrupt(i) => format!("stored log does not replay at {i}"),
            Failure::Access(r) => format!("refused: {r}"),
            Failure::TooMany(r) => r.clone(),
        }
    }
}

// What the log builds: names, and who speaks for each account
#[derive(Clone, Debug)]
pub struct State {
    pub policies: Vec<policy::Policy>,
    // accounts closed by their owners (closing.rs)
    pub closing: Vec<crate::closing::Closing>,
    // recovery contacts (recovery_contacts.rs)
    pub contacts: Vec<crate::recovery_contacts::Contact>,
    // First ban's accepted global log position, used to prove that repair
    // content was admitted before export-only status began.
    pub policy_positions: BTreeMap<Key, u64>,
    pub names: Names,
    pub signin: SignIn,
    // the accounts the fleet's signed config declares (declared.rs)
    pub declared: crate::declared::Book,
    // the fleet's key, which names.owner stops being at the first claim
    pub fleet: Key,
}

impl State {
    pub fn new(owner: Key) -> State {
        State {
            policies: Vec::new(),
            closing: Vec::new(),
            contacts: Vec::new(),
            policy_positions: BTreeMap::new(),
            names: new_names(owner),
            signin: new_sign_in(),
            declared: crate::declared::Book::default(),
            fleet: owner,
        }
    }

    // a declared account's kind ("test"), for every reader of the log
    pub fn declared_kind(&self, account: &Key) -> Option<&'static str> {
        self.declared.kind_of(account).map(|k| k.word())
    }

    // What a declared account may not do, and what nobody may do to one
    // (accounts.md, Declared accounts): checked on every reader's replay
    fn declared_refuses(&self, e: &log::Entry) -> Result<(), Failure> {
        let no = |why: &str| Err(Failure::Access(why.into()));
        let declared = self.declared.declared_ever(&e.signer);
        match &e.action {
            Action::Claim(n) => {
                if let Some(k) = self.declared.name_for(n.bytes()) {
                    if k != e.signer {
                        return no("DeclaredName");
                    }
                }
                if declared && self.declared.of(&e.signer).is_none_or(|d| d.name.bytes() != n.bytes()) {
                    return no("DeclaredName");
                }
                Ok(())
            }
            Action::Rename(n) | Action::Found(n, _) => {
                if declared {
                    return no("DeclaredAccount");
                }
                if self.declared.name_for(n.bytes()).is_some() {
                    return no("DeclaredName");
                }
                Ok(())
            }
            Action::Heartbeat => Ok(()),
            Action::ProposeAdmin(k) | Action::ApproveAdmin(k) if self.declared.declared_ever(k) => no("DeclaredAccount"),
            // inviting, asking for invites, guests, admin steps: none by a declared account
            _ if declared => no("DeclaredAccount"),
            _ => Ok(()),
        }
    }

    fn declare(&mut self, d: &crate::wire::Declaration) -> Result<(), Failure> {
        let signin = &self.signin;
        let change = crate::declared::plan(&self.declared, &self.names, &self.fleet, &d.file, |k| signin::taken(signin, k))
            .map_err(Failure::Access)?;
        for k in &change.added {
            if !log::contains_key(&self.names.invited, k) && log::account_of(&self.names.accounts, k).is_none() {
                self.names.invited.push(*k);
            }
        }
        for k in &change.ended {
            if log::account_of(&self.names.accounts, k).is_some() {
                // as an admin's removal: the name stays held, the account acts no more
                if !log::is_removed(&self.names, k) {
                    self.names.removed.push(*k);
                }
                signin::drop_ways(&mut self.signin, k);
            } else {
                self.names.invited.retain(|i| i != k);
            }
        }
        self.declared.take(&d.file, &change);
        Ok(())
    }

    // One record's rules: who signed speaks for the account, then the names
    // log's or the sign-in rules. Holds are the Worker's own, checked apart.
    pub fn apply(&mut self, act: &Act, by: &Key) -> Result<(), Failure> {
        match act {
            Act::Policy(e) => {
                if !log::is_member(&self.names, &e.target) { return Err(Failure::Refused(Refused::NoAccount)); }
                if e.target == self.names.owner { return Err(Failure::Refused(Refused::IsOwner)); }
                if !signin::speaker_ok(&self.signin, &self.names, &e.signer, by) {
                    return Err(Failure::SignIn(SignInRefused::NotSpeaker));
                }
                signin::may_in(&self.signin, &e.signer, &[], by, signin::Power::Grant).map_err(Failure::SignIn)?;
                let admin = self.current_admin(&e.signer);
                policy::apply(&mut self.policies, e, admin).map_err(|r| Failure::Access(format!("policy: {r:?}")))
            }
            Act::Closing(e) => self.apply_closing(e, by, u64::MAX),
            Act::Contact(e) => self.apply_contact(e, by),
            Act::Declare(d) => self.declare(d),
            Act::Names(e) => {
                if !matches!(e.action, Action::Heartbeat) && !self.access(&e.signer, Purpose::ContentWrite, e.at) && log::is_member(&self.names, &e.signer) {
                    return Err(Failure::Access("account is export-only".into()));
                }
                self.declared_refuses(e)?;
                signin::check_entry(&self.signin, &self.names, e, by).map_err(Failure::SignIn)?;
                log::apply(&mut self.names, e).map_err(Failure::Refused)?;
                // a removed or closed account's ways go with it, never to speak again
                if let Action::Remove(k) = e.action {
                    signin::drop_ways(&mut self.signin, &k);
                }
                if let Action::Close = e.action {
                    signin::drop_ways(&mut self.signin, &e.signer);
                }
                Ok(())
            }
            Act::SignIn(st) => {
                self.signed_in(st, |signin, names| signin::apply(signin, names, st))
            }
        }
    }

    pub fn access(&self, account: &Key, purpose: Purpose, now: u64) -> bool {
        log::is_member(&self.names, account)
            && policy::allows(policy::current(&self.policies, account).status, purpose, now)
            && crate::closing::allows(self.closed(account), purpose)
    }

    // whether, and since when, the account is closed (closing.rs)
    pub fn closed(&self, account: &Key) -> crate::closing::Status {
        crate::closing::current(&self.closing, account).status
    }

    // A close, restore or expiry (closing.rs) at log index `index`: the
    // close by the root in force, a restore by any way that may grant, an
    // expiry by nobody once the deadline has passed. Expiry ends the
    // account: it is removed from the members (its names stay held for good,
    // as a removed account's) and its ways are dropped.
    fn apply_closing(&mut self, e: &crate::closing::Entry, by: &Key, index: u64) -> Result<(), Failure> {
        use crate::closing::Change;
        // an expiry still applies to a closed account an admin removed since:
        // its data is erased all the same (the removal itself erases nothing)
        let removed = log::is_removed(&self.names, &e.account);
        if !log::is_member(&self.names, &e.account) && !(removed && e.change == Change::Expire) {
            return Err(Failure::Refused(Refused::NoAccount));
        }
        if e.account == self.names.owner {
            return Err(Failure::Refused(Refused::IsOwner));
        }
        if e.by != *by {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        let i = signin::find(&self.signin, &e.account).ok_or(Failure::SignIn(SignInRefused::NotRegistered))?;
        let root = self.signin.accounts[i].root;
        match e.change {
            // a banned account's end is its ban's (accounts.md, Bans)
            Change::Close => {
                if policy::current(&self.policies, &e.account).status != policy::Status::Active {
                    return Err(Failure::Access("closing: the account is banned".into()));
                }
            }
            Change::Restore => {
                if !signin::speaks(&self.signin.accounts[i], by) {
                    return Err(Failure::SignIn(SignInRefused::NotSpeaker));
                }
                signin::may_in(&self.signin, &e.account, &[], by, signin::Power::Grant).map_err(Failure::SignIn)?;
            }
            Change::Expire => {
                if e.by != e.account {
                    return Err(Failure::SignIn(SignInRefused::NotSpeaker));
                }
            }
        }
        let next = crate::closing::advance(crate::closing::current(&self.closing, &e.account), e, &root, index)
            .map_err(|r| Failure::Access(format!("closing: {r:?}")))?;
        crate::closing::set(&mut self.closing, next);
        // a close is the person's own act: no contact goes on asking past it
        if e.change == Change::Close {
            self.stop_contact(&e.account, e.at);
        }
        if e.change == Change::Expire {
            if !removed {
                self.names.removed.push(e.account);
            }
            signin::drop_ways(&mut self.signin, &e.account);
            self.contacts.retain(|c| c.account != e.account);
        }
        Ok(())
    }

    // A sign-in step, and what it means for a recovery contact: a new
    // recovery key stops an ask, and a device that is gone, or asked to go,
    // takes a naming of this week with it: the recovery key's removal takes
    // a week itself, in which the naming would come to count
    fn signed_in(&mut self, st: &signin::Step, apply: impl FnOnce(&mut SignIn, &Names) -> Result<(), SignInRefused>) -> Result<(), Failure> {
        let root = |s: &SignIn| signin::find(s, &st.account).map(|i| s.accounts[i].root);
        let before = root(&self.signin);
        apply(&mut self.signin, &self.names).map_err(Failure::SignIn)?;
        if before.is_some() && root(&self.signin) != before {
            self.stop_contact(&st.account, st.at);
        }
        let c = crate::recovery_contacts::current(&self.contacts, &st.account);
        if let Some(d) = c.named {
            let stays = signin::find(&self.signin, &st.account).is_some_and(|i| {
                let w = &self.signin.accounts[i];
                signin::speaks(w, &d.by) && signin::pending_of(&w.pending, &d.by).is_none()
            });
            if !stays {
                let next = crate::recovery_contacts::way_gone(c, &d.by, st.at);
                crate::recovery_contacts::set(&mut self.contacts, next);
            }
        }
        Ok(())
    }

    fn stop_contact(&mut self, account: &Key, at: u64) {
        let c = crate::recovery_contacts::current(&self.contacts, account);
        if c.named.is_some() {
            crate::recovery_contacts::set(&mut self.contacts, crate::recovery_contacts::stop(c, at));
        }
    }

    // An account's recovery contact, as the log has it
    pub fn contact(&self, account: &Key) -> crate::recovery_contacts::Contact {
        crate::recovery_contacts::current(&self.contacts, account)
    }

    // Whether `proof` shows, for `message`, a device of the very account the
    // naming `d` of `account` means, and that account is a member's that may
    // act: not removed, banned or closed, and no device of it being removed.
    // Asked by the Worker at each step and part, and by each box at each
    // share and read: who left gets nothing. The contact's account
    pub fn is_contact(&self, account: &Key, d: &crate::recovery_contacts::Named, proof: &crate::recovery_contacts::Proof, message: &[u8], now: u64) -> Result<Key, Failure> {
        let not = |why: &str| Err(Failure::Access(format!("contact: {why}")));
        if proof.account == *account || crate::recovery_contacts::who(&self.fleet, account, &proof.account, &proof.salt) != d.who {
            return not("NotContact");
        }
        if !self.access(&proof.account, Purpose::ContentWrite, now) {
            return not("NotMember");
        }
        let Some(i) = signin::find(&self.signin, &proof.account) else { return not("NotMember") };
        if !signin::speaks(&self.signin.accounts[i], &proof.by) {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        signin::may_in(&self.signin, &proof.account, &[], &proof.by, signin::Power::Grant).map_err(Failure::SignIn)?;
        if !crate::wire::ed_ok(&proof.by, &crate::recovery_contacts::proof_bytes(&self.fleet, account, &proof.account, message), &proof.signature) {
            return Err(Failure::BadSignature);
        }
        Ok(proof.account)
    }

    // A step of a recovery contact (recovery_contacts.rs): the person's by a
    // way of theirs or the recovery key, naming and opening only by one
    // that may grant; the contact's by the contact's key. Nothing for an
    // account that is removed, banned or closed, but for what stops a contact
    fn apply_contact(&mut self, e: &crate::recovery_contacts::Entry, by: &Key) -> Result<(), Failure> {
        use crate::recovery_contacts::Change;
        if e.by != *by {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        if !log::is_member(&self.names, &e.account) {
            return Err(Failure::Refused(Refused::NoAccount));
        }
        let i = signin::find(&self.signin, &e.account).ok_or(Failure::SignIn(SignInRefused::NotRegistered))?;
        if !e.change.stops() && !self.access(&e.account, Purpose::ContentWrite, e.at) {
            return Err(Failure::Access("contact: the account is banned or closed".into()));
        }
        if !e.change.by_contact() {
            if !signin::speaks(&self.signin.accounts[i], by) {
                return Err(Failure::SignIn(SignInRefused::NotSpeaker));
            }
            signin::may_in(&self.signin, &e.account, &[], by, contact_power(&e.change)).map_err(Failure::SignIn)?;
        }
        // a contact's key is no key anything else uses
        if let Change::Name { key, .. } | Change::Accept { key, .. } = e.change {
            let others = self.contacts.iter().filter_map(|c| c.named).any(|d| d.key == key || d.contact() == Some(key));
            if others || key == self.fleet || signin::taken(&self.signin, &key) || signin::named(&self.names, &key) {
                return Err(Failure::Refused(log::Refused::KeyInUse));
            }
        }
        let next = crate::recovery_contacts::advance(self.contact(&e.account), e).map_err(|r| Failure::Access(format!("contact: {r:?}")))?;
        crate::recovery_contacts::set(&mut self.contacts, next);
        Ok(())
    }

    pub fn current_admin(&self, account: &Key) -> bool {
        log::is_admin(&self.names, account) && self.access(account, Purpose::FleetParticipation, 0)
    }

    // the record at `index` of the log: its rules, and the name rule of its place in the log
    pub fn apply_at(&mut self, act: &Act, by: &Key, index: u64) -> Result<(), Failure> {
        match act {
            Act::Policy(e) => {
                self.apply(act, by)?;
                if matches!(e.change, policy::Change::Ban { .. }) { self.policy_positions.insert(e.target, index); }
                Ok(())
            }
            Act::Closing(e) => self.apply_closing(e, by, index),
            Act::Contact(_) => self.apply(act, by),
            Act::SignIn(st) => {
                self.signed_in(st, |signin, names| signin::apply_at(signin, names, st, index))
            }
            Act::Declare(_) => self.apply(act, by),
            Act::Names(e) => {
                self.apply(act, by)?;
                log::fresh_at(e, index).map_err(Failure::Refused)
            }
        }
    }

    pub fn username(&self, account: &Key) -> Option<String> {
        log::account_of(&self.names.accounts, account)
            .map(|i| String::from_utf8_lossy(self.names.accounts[i].name.bytes()).into_owned())
    }

    // the account holding a name, now or as an earlier name
    pub fn account_named(&self, name: &str) -> Option<Key> {
        holder(&self.names.accounts, name.as_bytes()).map(|i| self.names.accounts[i].key)
    }

    // the member holding a name: none once removed (logins, mail, lookups)
    pub fn member_named(&self, name: &str) -> Option<Key> {
        self.account_named(name).filter(|k| log::is_member(&self.names, k))
    }
}

// What a step of a recovery contact asks of the way that signs it: naming and
// opening what any grant does; stopping one, what every way of the account
// may always do. The contact's own steps are no way's.
pub fn contact_power(c: &crate::recovery_contacts::Change) -> signin::Power {
    use crate::recovery_contacts::Change;
    match c {
        Change::Name { .. } | Change::Open => signin::Power::Grant,
        _ => signin::Power::Contest,
    }
}

// a check of a log as served: the chain from zero, every signature, every rule
pub fn check_log(owner: Key, admins: &[String], records: &[Record]) -> Result<State, Failure> {
    let mut st = State::new(owner);
    let mut head = [0u8; 32];
    check_more(owner, admins, &mut st, &mut head, 0, records)?;
    Ok(st)
}

// The log checked on from `from`, the records after those `st` and `head`
// came from: what a reader that keeps its state applies of each new page
pub fn check_more(
    owner: Key,
    admins: &[String],
    st: &mut State,
    head: &mut [u8; 32],
    from: u64,
    records: &[Record],
) -> Result<(), Failure> {
    for (i, r) in records.iter().enumerate() {
        let i = from + i as u64;
        let kind = Kind::from_path(&r.signed.action).ok_or(Failure::Corrupt(i))?;
        let p = to_entry(&owner, kind, &r.signed, r.at).map_err(Failure::Malformed)?;
        if !verify(&owner, admins, &p) {
            return Err(Failure::BadSignature);
        }
        *head = chain(head, i, r.at, &signed_bytes(&owner, &p.act, &p.by), &p.sig.bytes());
        if r.index != i || hex::encode(*head) != r.hash {
            return Err(Failure::Corrupt(i));
        }
        st.apply_at(&p.act, &p.by, i)?;
    }
    Ok(())
}

// Another copy of the users log (a box's, or the one the feed brings a
// device): its records from a point on and the newest head the Worker signed
// that they reach. Whoever reads one checks it (the chain, every signature,
// every rule, the head's signature): nothing it says is taken unchecked.
pub trait LogCopy: Send + Sync {
    fn log_after(&self, from: u64) -> Option<(Vec<Record>, crate::wire::SignedHead)>;
    // the copy holds proof the Worker signed two histories: never read
    fn forked(&self) -> bool {
        false
    }
}

pub const PAGE: u64 = 500;
// at most this many addresses changed away from within a week
pub const PREV_EMAILS: usize = 8;
// at most one address change in this long
pub const EMAIL_EVERY: u64 = 600;

// an address changed away from: until when it still hears, and the way that
// had set it (hex; none: set at sign-up)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prev {
    pub address: String,
    pub until: u64,
    pub by: Option<String>,
    // when it was set (rows of the first shapes: unknown)
    #[serde(default)]
    pub set_at: Option<u64>,
}
// a join request or answer waits this long in the mailbox
pub const MAILBOX_SECS: u64 = 15 * 60;
pub const MAILBOX_MAX: usize = 1000;
pub const MAILBOX_BYTES: usize = 16 * 1024;
// a login started and not finished is forgotten after this long
pub const LOGIN_SECS: u64 = 120;
pub const EMAIL_MAX: usize = 254;

// What the mail Worker is asked to do about an outside address
// (docs/design/email.md, Notices; mailside.rs sends it): confirm a new
// address ("verify"), an invite, a new way in added ("device-added"), and the
// old address told of a change ("address-changed").
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Event {
    pub n: u64,
    pub event: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    // who invited: the inviter's username
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    // an invite asks Cloudflare to confirm the address first (step 0), then
    // sends the invite once it is confirmed (step 1)
    #[serde(default)]
    pub step: u8,
    // not before this time: a notice to an address not confirmed yet waits
    #[serde(default)]
    pub next_at: u64,
    // the invite's code, for the invite email only
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    // the kind of way added: device, security key, passkey, password
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<String>,
    pub index: u64,
    pub at: u64,
    // a removal asked of a vouched way ("removal-asked")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<Removal>,
    // the account an address change is of, hex
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    // an erased account's last notice: the mail side forgets the address
    // too, when no other account uses it
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forget: bool,
}

// what a "removal-asked" notice says, and the ask its link holds
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    pub account: String,
    pub key: String,
    pub by: String,
    pub since: u64,
    // when it takes effect
    pub until: u64,
    // who asked: "device", "passkey", ..., "recovery key", "unapproved"
    pub asker: String,
    // asked by a vouched way: the email carries a hold link
    pub hold: bool,
    // a vouched way's step cancels it
    #[serde(default)]
    pub contestable: bool,
}

// an address with its domain in lower case
pub fn lower_domain(x: &str) -> String {
    match x.rsplit_once('@') {
        Some((local, domain)) => format!("{local}@{}", domain.to_ascii_lowercase()),
        None => x.to_string(),
    }
}

// the same address: exactly, but for the case of its domain (the local
// part is the mail server's to read; a +tag may be another mailbox)
pub fn same_address(a: &str, b: &str) -> bool {
    let norm = |x: &str| match x.rsplit_once('@') {
        Some((local, domain)) => format!("{local}@{}", domain.to_ascii_lowercase()),
        None => x.to_string(),
    };
    norm(a) == norm(b)
}

pub fn way_name(kind: u8) -> &'static str {
    match kind {
        signin::DEVICE => "device",
        signin::SECURITY_KEY => "security key",
        signin::PASSKEY => "passkey",
        _ => "password",
    }
}

// what the object must store, in one put, before it answers
#[derive(Debug, Default, PartialEq)]
pub struct Writes {
    pub put: BTreeMap<String, String>,
    pub delete: Vec<String>,
    // every stored key under each of these goes too (an expired account's
    // rows that are not all in memory: closing.rs)
    pub delete_prefix: Vec<String>,
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    pub writes: Writes,
    // new events, for the object to hand to the mail side if it is bound
    pub events: Vec<Event>,
    // an access record's page for the object to read from storage (orgs.rs)
    pub page: Option<Box<Page>>,
    // stored values to read and hand back (`supply`) before asking again,
    // and a prefix to list (`supply_list`): what this request needs that a
    // cold start does not load (orgs.rs, Book::ensure)
    pub need: Vec<String>,
    pub list: Option<String>,
    // seconds to wait before asking again, on a refusal that passes by itself
    pub retry_after: Option<u64>,
}

/// How often one request is asked again for the rows it names (glue.rs).
pub const MOST_ASKS: usize = 4;

// changes `start`..`end` of a record, read from storage and sent as
// { record, count, changes }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub record: String,
    pub start: String,
    pub end: String,
    pub count: u64,
    // how many kinds of things the apps of everybody in the record know
    pub knows: u8,
}

impl Reply {
    pub(crate) fn json(v: Value) -> Reply {
        Reply {
            status: 200,
            body: v.to_string(),
            writes: Writes::default(),
            events: Vec::new(),
            page: None,
            need: Vec::new(),
            list: None,
            retry_after: None,
        }
    }

    pub(crate) fn error(status: u16, message: &str) -> Reply {
        Reply {
            status,
            body: json!({ "error": message }).to_string(),
            writes: Writes::default(),
            events: Vec::new(),
            page: None,
            need: Vec::new(),
            list: None,
            retry_after: None,
        }
    }

    // a refusal that passes: the wait in the body, where older clients do
    // not look, and in Retry-After
    pub(crate) fn wait(status: u16, message: &str, secs: u64) -> Reply {
        let mut r = Reply::error(status, message);
        r.body = json!({ "error": message, "retry_after": secs }).to_string();
        r.retry_after = Some(secs);
        r
    }

    /// What a request still naming rows after MOST_ASKS is told: asking
    /// again as it is would end the same way, so not "busy".
    pub fn asked_too_much() -> Reply {
        Reply::error(500, "this request needs more stored rows than the service reads for one request")
    }

    fn failure(f: Failure) -> Reply {
        Reply::error(f.status(), &f.message())
    }
}

pub fn record_key(index: u64) -> String {
    // fixed width, so the storage's key order is the log's order
    format!("e:{index:020}")
}

pub(crate) fn event_key(n: u64) -> String {
    format!("o:{n:020}")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct HoldJson {
    invite: String,
    name: String,
    until: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Mail {
    at: u64,
    body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PasswordJson {
    cid: String,
    file: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct GuessJson {
    spent: u64,
    locked_until: u64,
}

struct Login {
    account: Key,
    state: Vec<u8>,
    at: u64,
}

// several records taken in at once, or none: a sign-up's claim and its ways
// in, an invite and its email. Private fields never enter the log.
#[derive(Deserialize)]
struct Batch {
    entries: Vec<Signed>,
    // the outside address: of the invited person (with an invite), else of
    // the account the batch is about
    #[serde(default)]
    email: Option<String>,
    // the invite's code, for the invite email
    #[serde(default)]
    code: Option<String>,
    // an OPAQUE registration upload, for the password way the batch adds,
    // and the credential id its registration was given
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    password_cid: Option<String>,
    // who the recovery contact is whose step the batch holds: shown to the
    // Worker and kept in no record
    #[serde(default)]
    contact: Option<crate::recovery_contacts::Proof>,
}

pub struct Service {
    owner: Key,
    admins: Vec<String>,
    state: State,
    records: Vec<Record>,
    head: Hash,
    holds: Vec<Hold>,
    guesses: BTreeMap<Key, Guesses>,
    emails: BTreeMap<Key, String>,
    // the last address change's sequence number, per account
    email_seq: BTreeMap<Key, u64>,
    // each account's password file, under the credential id it was
    // registered with (never the account key: see password_register)
    passwords: BTreeMap<Key, (Vec<u8>, Vec<u8>)>,
    // a registration's credential id, until the add-way that commits it
    pending_cid: BTreeMap<Key, Vec<u8>>,
    // the last registration's sequence number, per account
    reg_seq: BTreeMap<Key, u64>,
    logins: BTreeMap<String, Login>,
    mailbox: BTreeMap<String, Mail>,
    pub(crate) outbox: BTreeMap<u64, Event>,
    pub(crate) next_event: u64,
    opaque: Option<Vec<u8>>,
    // each account's mail key, as one of its ways published it
    pub(crate) mail_keys: BTreeMap<Key, crate::mailside::MailKey>,
    // how many kinds of things each device's app knows, and the day it last
    // said so, by account and way (`kinds_known`): an app from before it said
    // so counts as the first four
    pub(crate) kinds: BTreeMap<(Key, Key), (u8, u64)>,
    // the day the first of them said so
    pub(crate) kinds_from: Option<u64>,
    // the names table must be published again (mailside.rs); the last seq
    pub(crate) dir_dirty: bool,
    pub(crate) dir_seq: u64,
    // not before this time, after the mail Worker refused a table (and why)
    pub(crate) dir_next_at: u64,
    // when the mail Worker last took the names table (not stored: after a
    // restart it is published again at once)
    pub(crate) dir_published_at: u64,
    pub(crate) dir_refused: Option<u16>,
    pub(crate) mail: Option<crate::mailside::MailSide>,
    // the fleet's TMDB read token (the secret TMDB_TOKEN), handed to a
    // member's ways; never stored with the object (movies.md, Metadata)
    tmdb: Option<String>,
    // devices may ask to replace a lost recovery key (ask-root, cancel-root,
    // and the rotation an ask completes): only once the app and the boxes
    // that read the log know those steps (ROOT_ASK = "open" in wrangler.toml)
    root_ask: bool,
    contacts_open: bool,
    contact_parts: crate::contact_parts::Parts,
    // removals put on hold from email (held.rs), by when they were held
    pub(crate) held: BTreeMap<u64, crate::held::Held>,
    pub(crate) next_held: u64,
    // the address each account changed from, and until when it still hears
    // of removals asked
    prev_emails: BTreeMap<Key, Vec<Prev>>,
    // the way that set each account's current address (none: set at sign-up),
    // and when it was last changed
    email_by: BTreeMap<Key, Key>,
    email_at: BTreeMap<Key, u64>,
    // when the current address was first set (changing back keeps it)
    email_set: BTreeMap<Key, u64>,
    // the address each account signed up with: set by no way, for good
    signup_email: BTreeMap<Key, String>,
    // the way (or root) that added each way, and when, from the log: rebuilt
    // at restore
    added_by: BTreeMap<Key, (Key, u64)>,
    // the access records (orgs.rs)
    #[doc(hidden)]
    pub access: crate::orgs::Book,
    #[doc(hidden)]
    pub mls: crate::mls::Store,
    #[doc(hidden)]
    pub content: crate::content::Store,
    // the Git number counter (numbers.rs)
    pub(crate) numbers: crate::numbers::Numbers,
    // the order of Git repository records (visibility.rs)
    pub(crate) visibility: crate::visibility::Visibility,
    // the order of key lists and public buckets (ordered.rs)
    pub(crate) ordered: crate::ordered::Ordered,
    // the guests ledger (guestbook.rs)
    pub(crate) guestbook: crate::guestbook::Book,
    // sign-in attempts per account and source, in memory only (limits.rs)
    limits: crate::limits::Limits,
    // allowance tokens (allowance.rs)
    pub(crate) allowance: crate::allowance::Allowance,
    // closed accounts whose expiry the rules refused (never expected): not
    // asked again until a restart, so the alarm does not ring for them
    stuck: std::collections::BTreeSet<Key>,
    // the source of the request in hand (handle_from), for those counts;
    // never stored
    source: Option<String>,
}

fn b64(s: &str) -> Result<Vec<u8>, Failure> {
    B64.decode(s).map_err(|_| Failure::Malformed(Malformed::Json))
}

fn good_email(e: &str) -> bool {
    e.len() <= EMAIL_MAX
        && e.contains('@')
        && !e.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '<' || c == '>')
}


impl Service {
    pub fn new(owner: Key, admins: Vec<String>) -> Service {
        Service {
            owner,
            admins,
            state: State::new(owner),
            records: Vec::new(),
            head: [0; 32],
            holds: Vec::new(),
            guesses: BTreeMap::new(),
            emails: BTreeMap::new(),
            email_seq: BTreeMap::new(),
            passwords: BTreeMap::new(),
            pending_cid: BTreeMap::new(),
            reg_seq: BTreeMap::new(),
            logins: BTreeMap::new(),
            mailbox: BTreeMap::new(),
            outbox: BTreeMap::new(),
            next_event: 0,
            opaque: None,
            mail_keys: BTreeMap::new(),
            kinds: BTreeMap::new(),
            kinds_from: None,
            dir_dirty: false,
            dir_seq: 0,
            dir_next_at: 0,
            dir_published_at: 0,
            dir_refused: None,
            mail: None,
            tmdb: None,
            root_ask: false,
            contacts_open: false,
            contact_parts: Default::default(),
            held: BTreeMap::new(),
            next_held: 0,
            prev_emails: BTreeMap::new(),
            email_by: BTreeMap::new(),
            email_at: BTreeMap::new(),
            email_set: BTreeMap::new(),
            signup_email: BTreeMap::new(),
            added_by: BTreeMap::new(),
            access: crate::orgs::Book::default(),
            mls: crate::mls::Store::default(),
            content: crate::content::Store::default(),
            numbers: crate::numbers::Numbers::default(),
            visibility: crate::visibility::Visibility::default(),
            ordered: crate::ordered::Ordered::default(),
            guestbook: crate::guestbook::Book::default(),
            limits: Default::default(),
            allowance: Default::default(),
            stuck: Default::default(),
            source: None,
        }
    }

    pub fn owner(&self) -> Key {
        self.owner
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn records(&self) -> &[Record] {
        &self.records
    }

    pub fn head(&self) -> Hash {
        self.head
    }

    // Every address of an account's that hears of what ends or opens it: the
    // current one, those left this week, the sign-up one
    fn told_at(&self, on_file: &BTreeMap<Key, String>, account: &Key, at: u64) -> Vec<String> {
        let mut tos: Vec<String> = Vec::new();
        let left = self.prev_emails.get(account).into_iter().flatten().filter(|p| at < p.until).map(|p| &p.address);
        for to in on_file.get(account).into_iter().chain(left).chain(self.signup_email.get(account)) {
            if !tos.iter().any(|x| same_address(x, to)) {
                tos.push(to.clone());
            }
        }
        tos
    }

    // Until when the notice `e` of a recovery contact stands: a naming's week,
    // an ask's wait, an opening. None: what it tells of is over
    pub(crate) fn contact_notice(&self, e: &Event) -> Option<u64> {
        use crate::recovery_contacts::Phase;
        let mut account = [0u8; 32];
        hex::decode_to_slice(e.account.as_deref()?, &mut account).ok()?;
        let d = self.state.contact(&account).named?;
        let told = self.records.get(e.index as usize)?.at;
        match (e.event.as_str(), d.phase) {
            ("contact-named", _) => (d.since == told).then(|| d.counts_from()),
            ("contact-asked", Phase::Asked { since, .. }) => (since == told).then(|| since.saturating_add(d.wait())),
            ("contact-open", Phase::Opened { since, .. }) => (since == told).then_some(since),
            _ => None,
        }
    }

    // "Is this you?" notices of asks no longer waiting are not sent
    fn drop_stale_notices(&mut self, w: &mut Writes) {
        let stale: Vec<u64> = self
            .outbox
            .values()
            .filter(|e| e.event == "removal-asked")
            .filter(|e| {
                let Some(r) = &e.removal else { return true };
                let (Ok(account), Ok(key), Ok(by)) = (hex32(&r.account), hex32(&r.key), hex32(&r.by)) else {
                    return true;
                };
                let Some(a) = signin::find(&self.state.signin, &account) else { return true };
                !signin::pending_of(&self.state.signin.accounts[a].pending, &key)
                    .is_some_and(|p| p.by == by && p.since == r.since)
            })
            .map(|e| e.n)
            .chain(self.outbox.values().filter(|e| e.event.starts_with("contact-") && self.contact_notice(e).is_none()).map(|e| e.n))
            .collect();
        for n in stale {
            self.outbox.remove(&n);
            w.put.remove(&event_key(n));
            w.delete.push(event_key(n));
        }
    }

    // who added a way, as the log says
    fn note_added(&mut self, act: &Act, at: u64) {
        if let Act::SignIn(st) = act {
            match st.change {
                Change::Add(w) | Change::Register(_, w) => {
                    self.added_by.insert(w.key, (st.by, at));
                }
                _ => {}
            }
        }
    }

    // An address `setter` set is the asker's own: it is the asker, or a way
    // in the asker's line of adds added, or that set the address, within
    // WAIT before the ask (or after).
    // A way added earlier, the owner's own devices a stolen asker approved
    // long before, counts as no one's
    pub(crate) fn askers_own(&self, setter: &Key, asker: &Key, since: u64, set_at: Option<u64>) -> bool {
        if setter == asker {
            return true;
        }
        // added, or the address set, within WAIT before the ask (or since)
        let set_lately = set_at.is_some_and(|t| t.saturating_add(signin::WAIT) >= since);
        let recent = set_lately
            || match self.added_by.get(setter) {
                Some((_, at)) => at.saturating_add(signin::WAIT) >= since,
                None => false,
            };
        if !recent {
            return false;
        }
        let mut at = *setter;
        for _ in 0..=self.added_by.len() {
            if at == *asker {
                return true;
            }
            match self.added_by.get(&at) {
                Some((parent, _)) if parent != &at => at = *parent,
                _ => return false,
            }
        }
        false
    }

    pub fn len(&self) -> u64 {
        self.records.len() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn holds(&self) -> &[Hold] {
        &self.holds
    }

    pub fn outbox(&self) -> Vec<Event> {
        self.outbox.values().cloned().collect()
    }

    // A request naming an access record whose snapshot is not in memory:
    // the answer asks the object to read it first (None: nothing needed)
    fn record_needed(&mut self, body: &[u8]) -> Option<Reply> {
        let v: Value = serde_json::from_slice(body).ok()?;
        let id = hex32(v["record"].as_str().or_else(|| v["read"]["record"].as_str())?).ok()?;
        let key = self.access.ensure(&id).err()?;
        let mut r = Reply::json(Value::Null);
        r.need = vec![key];
        Some(r)
    }

    // A record read by one of its people (checked by `read`): the app says how
    // many kinds it knows, kept per device, written when it changes and once a
    // week. The answer carries the least any app of the record's people knows,
    // of those that still speak for them and read a record in the last 30 days
    // (and the week a row may be old); somebody never heard of counts as an old app,
    // and so does each device never heard of while devices have been asked for less
    // than that long: it may only have been off
    fn kinds_known(&mut self, mut reply: Reply, body: &[u8], now: u64) -> Reply {
        use commonty_accounts_core::access::{Who, NAMED, SERVICES};
        #[derive(Deserialize)]
        struct Said {
            record: String,
            account: String,
            by: String,
            #[serde(default)]
            knows: Option<u8>,
        }
        let Ok(said) = serde_json::from_slice::<Said>(body) else { return reply };
        let (Ok(record), Ok(account), Ok(by)) = (hex32(&said.record), hex32(&said.account), hex32(&said.by)) else { return reply };
        let first = NAMED as u8;
        let (knows, day) = (said.knows.unwrap_or(first).clamp(first, SERVICES as u8), now / 86400);
        if self.kinds.get(&(account, by)).is_none_or(|(k, d)| *k != knows || day >= d + 7) {
            self.kinds.insert((account, by), (knows, day));
            reply.writes.put.insert(format!("z:{}:{}", hex::encode(account), hex::encode(by)), format!("{knows}:{day}"));
        }
        // a device not heard from for that long has no say, and its row goes
        let old: Vec<Key> = self.kinds.range((account, [0; 32])..=(account, [255; 32])).filter(|(_, (_, d))| d + 37 < day).map(|((_, b), _)| *b).collect();
        for b in old {
            self.kinds.remove(&(account, b));
            reply.writes.delete.push(format!("z:{}:{}", hex::encode(account), hex::encode(b)));
        }
        let from = *self.kinds_from.get_or_insert_with(|| {
            reply.writes.put.insert("s:kindsfrom".into(), day.to_string());
            day
        });
        let Some(held) = self.access.held(&record) else { return reply };
        let people = held.access.org.members.iter().map(|m| m.key).chain(held.access.grants.iter().filter_map(|g| match g.who {
            Who::Person(p) => Some(p),
            _ => None,
        }));
        let least = people
            .map(|p| {
                let silent = day < from + 37
                    && signin::find(&self.state.signin, &p).is_some_and(|i| {
                        let ways = &self.state.signin.accounts[i].ways;
                        ways.iter().any(|w| w.kind == signin::DEVICE && !self.kinds.contains_key(&(p, w.key)))
                    });
                if silent {
                    return first;
                }
                let rows = self.kinds.range((p, [0; 32])..=(p, [255; 32]));
                rows.filter(|((_, by), (_, d))| d + 37 >= day && signin::speaker_ok(&self.state.signin, &self.state.names, &p, by)).map(|(_, (k, _))| *k).min().unwrap_or(first)
            })
            .min()
            .unwrap_or(first);
        if let Some(p) = reply.page.as_mut() {
            p.knows = least;
        }
        if let Ok(mut v) = serde_json::from_str::<Value>(&reply.body) {
            if v.is_object() {
                v["knows"] = least.into();
                reply.body = v.to_string();
            }
        }
        reply
    }

    // a stored value read because an answer asked for it (None: not there)
    pub fn supply(&mut self, key: &str, value: Option<String>) {
        self.content.supply(key, value.clone());
        self.numbers.supply(key, value.clone());
        self.visibility.supply(key, value.clone());
        self.ordered.supply(key, value.clone());
        self.guestbook.supply(key, value.clone());
        self.allowance.supply(key, value.clone());
        self.access.supply(key, value);
    }

    // the guests' rows, keys and values, from one listing (guestbook.rs)
    pub fn guestbook_rows(&mut self, rows: Vec<(String, String)>) {
        self.guestbook.supply_rows(rows);
    }

    // the keys under a prefix an answer asked to list
    pub fn supply_list(&mut self, prefix: &str, keys: Vec<String>) {
        if !self.allowance.supply_list(prefix, keys.clone()) {
            self.access.listed = Some((prefix.to_string(), keys));
        }
    }

    // The object's storage, every key and value, as `handle`'s writes left
    // it. Records replay through the rules and the chain without checking
    // signatures again (each was checked when taken in).
    pub fn restore(owner: Key, admins: Vec<String>, stored: Vec<(String, String)>) -> Result<Service, Failure> {
        let mut s = Service::new(owner, admins);
        let mut records = Vec::new();
        let mut access = Vec::new();
        for (k, v) in stored {
            if k == crate::content::SWEPT {
                continue;
            }
            if k.starts_with(crate::content::STORED) || k.starts_with(crate::content::INDEX) || k.starts_with(crate::content::READERS) || k.starts_with(crate::content::REFS) || k.starts_with(crate::content::UNSAVED) {
                s.content.supply(&k, Some(v));
                continue;
            }
            if s.mls.restore_one(&k, &v)? {
                continue;
            }
            if s.contact_parts.restore_one(&k, &v).ok_or(Failure::Corrupt(u64::MAX))? {
                continue;
            }
            if k.starts_with(crate::orgs::STORED)
                || k.starts_with(crate::orgs::SNAPSHOT)
                || k.starts_with(crate::orgs::MARK)
                || k.starts_with(crate::orgs::INDEX)
            {
                access.push((k, v));
                continue;
            }
            let bad = || Failure::Corrupt(u64::MAX);
            if k.starts_with("e:") {
                let r: Record = serde_json::from_str(&v).map_err(|_| bad())?;
                records.push(r);
            } else if let Some(key) = k.strip_prefix("m:") {
                s.emails.insert(hex32(key).map_err(|_| bad())?, v);
            } else if let Some(key) = k.strip_prefix("n:") {
                s.email_seq.insert(hex32(key).map_err(|_| bad())?, v.parse().map_err(|_| bad())?);
            } else if let Some(key) = k.strip_prefix("p:") {
                let f: PasswordJson = serde_json::from_str(&v).map_err(|_| bad())?;
                s.passwords.insert(
                    hex32(key).map_err(|_| bad())?,
                    (hex::decode(&f.cid).map_err(|_| bad())?, b64(&f.file).map_err(|_| bad())?),
                );
            } else if let Some(key) = k.strip_prefix("c:") {
                s.pending_cid.insert(hex32(key).map_err(|_| bad())?, hex::decode(&v).map_err(|_| bad())?);
            } else if let Some(key) = k.strip_prefix("r:") {
                s.reg_seq.insert(hex32(key).map_err(|_| bad())?, v.parse().map_err(|_| bad())?);
            } else if let Some(key) = k.strip_prefix("g:") {
                let account = hex32(key).map_err(|_| bad())?;
                let g: GuessJson = serde_json::from_str(&v).map_err(|_| bad())?;
                s.guesses.insert(
                    account,
                    Guesses {
                        account,
                        spent: g.spent,
                        locked_until: g.locked_until,
                    },
                );
            } else if k == "h:" {
                let hs: Vec<HoldJson> = serde_json::from_str(&v).map_err(|_| bad())?;
                for h in hs {
                    s.holds.push(Hold {
                        invite: hex32(&h.invite).map_err(|_| bad())?,
                        name: Name::stored(h.name.as_bytes()).ok_or_else(bad)?,
                        until: h.until,
                    });
                }
            } else if let Some(id) = k.strip_prefix("j:") {
                s.mailbox.insert(id.to_string(), serde_json::from_str(&v).map_err(|_| bad())?);
            } else if k.starts_with("o:") {
                let e: Event = serde_json::from_str(&v).map_err(|_| bad())?;
                s.next_event = s.next_event.max(e.n + 1);
                s.outbox.insert(e.n, e);
            } else if k == "s:opaque" {
                s.opaque = Some(b64(&v).map_err(|_| bad())?);
            } else if let Some(key) = k.strip_prefix("x:") {
                s.mail_keys.insert(hex32(key).map_err(|_| bad())?, serde_json::from_str(&v).map_err(|_| bad())?);
            } else if let Some(key) = k.strip_prefix("z:") {
                let (account, by) = key.split_once(':').ok_or_else(bad)?;
                let (knows, day) = v.split_once(':').ok_or_else(bad)?;
                s.kinds.insert((hex32(account).map_err(|_| bad())?, hex32(by).map_err(|_| bad())?), (knows.parse().map_err(|_| bad())?, day.parse().map_err(|_| bad())?));
            } else if k == "s:kindsfrom" {
                s.kinds_from = Some(v.parse().map_err(|_| bad())?);
            } else if k == "s:dir" {
                s.dir_dirty = v == "1";
            } else if k == "s:dirseq" {
                s.dir_seq = v.parse().map_err(|_| bad())?;
            } else if k == "s:dirat" {
                s.dir_published_at = v.parse().map_err(|_| bad())?;
            } else if let Some(key) = k.strip_prefix("v:") {
                // a list with who set each, a list, or one address as rows
                // were first written
                #[derive(Deserialize)]
                #[serde(untagged)]
                enum Rows {
                    Full(Vec<Prev>),
                    Many(Vec<(String, u64)>),
                    One((String, u64)),
                }
                let list = match serde_json::from_str::<Rows>(&v).map_err(|_| bad())? {
                    Rows::Full(l) => l,
                    Rows::Many(l) => l.into_iter().map(|(address, until)| Prev { address, until, by: None, set_at: None }).collect(),
                    Rows::One((address, until)) => vec![Prev { address, until, by: None, set_at: None }],
                };
                s.prev_emails.insert(hex32(key).map_err(|_| bad())?, list);
            } else if let Some(key) = k.strip_prefix("b:") {
                s.email_by.insert(hex32(key).map_err(|_| bad())?, hex32(&v).map_err(|_| bad())?);
            } else if let Some(key) = k.strip_prefix("f:") {
                s.signup_email.insert(hex32(key).map_err(|_| bad())?, v);
            } else if let Some(key) = k.strip_prefix("w:") {
                s.email_set.insert(hex32(key).map_err(|_| bad())?, v.parse().map_err(|_| bad())?);
            } else if let Some(key) = k.strip_prefix("t:") {
                s.email_at.insert(hex32(key).map_err(|_| bad())?, v.parse().map_err(|_| bad())?);
            } else if let Some(n) = k.strip_prefix("q:") {
                let n: u64 = n.parse().map_err(|_| bad())?;
                s.held.insert(n, serde_json::from_str(&v).map_err(|_| bad())?);
                s.next_held = s.next_held.max(n + 1);
            } else if k == "s:events" {
                s.next_event = s.next_event.max(v.parse().map_err(|_| bad())?);
            }
        }
        records.sort_by_key(|r| r.index);
        for r in records {
            let i = r.index;
            let kind = Kind::from_path(&r.signed.action).ok_or(Failure::Corrupt(i))?;
            let p = to_entry(&owner, kind, &r.signed, r.at).map_err(|_| Failure::Corrupt(i))?;
            let head = chain(&s.head, i, r.at, &signed_bytes(&owner, &p.act, &p.by), &p.sig.bytes());
            if i != s.len() || hex::encode(head) != r.hash {
                return Err(Failure::Corrupt(i));
            }
            s.state.apply_at(&p.act, &p.by, i).map_err(|_| Failure::Corrupt(i))?;
            s.note_added(&p.act, r.at);
            s.records.push(r);
            s.head = head;
        }
        s.access = crate::orgs::Book::restore(access);
        Ok(s)
    }

    pub fn page(&self, from: u64, limit: u64) -> Value {
        let start = from.min(self.len()) as usize;
        let end = (start as u64).saturating_add(limit).min(self.len()) as usize;
        let mut v = json!({
            "count": self.len(),
            "head": hex::encode(self.head),
            "entries": &self.records[start..end],
        });
        if let Some(h) = self.signed_head() {
            v["signed"] = json!(h);
        }
        v
    }

    // The whole log's head, signed with the names key (wire::SignedHead):
    // none while the Worker has no names key
    pub fn signed_head(&self) -> Option<crate::wire::SignedHead> {
        let names = self.mail.as_ref().map(|m| m.names.clone()).or_else(|| self.access.attester.clone())?;
        let at = self.records.last().map_or(0, |r| r.at);
        Some(crate::wire::SignedHead::sign(&self.owner, &names, self.len(), &self.head, at))
    }

    fn holds_write(&self, w: &mut Writes) {
        let hs: Vec<HoldJson> = self
            .holds
            .iter()
            .map(|h| HoldJson {
                invite: hex::encode(h.invite),
                name: String::from_utf8_lossy(h.name.bytes()).into_owned(),
                until: h.until,
            })
            .collect();
        w.put.insert("h:".into(), serde_json::to_string(&hs).unwrap_or_default());
    }

    // Records taken in together, or none.
    pub fn batch(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let b: Batch = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        if b.entries.is_empty() || b.entries.len() > 16 {
            return Err(Failure::Malformed(Malformed::Json));
        }
        if let Some(e) = &b.email {
            if !good_email(e) {
                return Err(Failure::Malformed(Malformed::Json));
            }
        }
        // an invite's code must be the code of the invite it comes with
        if let Some(code) = &b.code {
            let key = crate::wire::invite_code_key(code).ok_or(Failure::Malformed(Malformed::Key))?;
            let invites = b.entries.iter().any(|e| e.action == "invite" && e.key.as_deref() == Some(hex::encode(key).as_str()));
            if !invites {
                return Err(Failure::Malformed(Malformed::Key));
            }
        }
        // never before the latest access change, so every change keeps its place
        let at = now.max(self.state.names.now).max(self.access.latest_at);
        let mut state = self.state.clone();
        let mut holds = self.holds.clone();
        let mut head = self.head;
        let mut made = Vec::new();
        let mut acts = Vec::new();
        // the inviters of the guests this batch signs up
        let mut signed_up: Vec<Key> = Vec::new();
        for signed in &b.entries {
            let raw = serde_json::to_vec(signed).map_err(|_| Failure::Malformed(Malformed::Json))?;
            let (_, p) = parse(&self.owner, &raw, at).map_err(Failure::Malformed)?;
            if !verify(&self.owner, &self.admins, &p) {
                return Err(Failure::BadSignature);
            }
            if let Act::Names(e) = &p.act {
                // organisations are founded once they open (orgs::ROUTES)
                if matches!(e.action, Action::Found(..)) && !crate::orgs::ROUTES {
                    return Err(Failure::Access("NotOpen".into()));
                }
                if let Action::Claim(n) | Action::Rename(n) | Action::Found(n, _) = &e.action {
                    // a held name goes only to the invite holding it, by a claim or a rename
                    if !hold::may_claim(&holds, &e.signer, n.bytes(), at) {
                        return Err(Failure::Hold(HoldRefused::HeldByOther));
                    }
                }
            }
            if let Act::SignIn(st) = &p.act {
                self.held_refuses(&state, st)?;
                // readers that do not know a device's ask yet refuse the log with it
                if !self.root_ask && matches!(st.change, Change::AskRoot(_) | Change::CancelRoot | Change::RootByDevice(_)) {
                    return Err(Failure::Access("NotOpen".into()));
                }
            }
            // readers that do not know a recovery contact refuse the log with
            // one. Closed again later, it still takes what stops a contact
            if matches!(&p.act, Act::Contact(e) if !e.change.stops()) && !self.contacts_open {
                return Err(Failure::Access("NotOpen".into()));
            }
            // an expiry is the Worker's own (expire_due), never sent
            if matches!(&p.act, Act::Closing(e) if e.change == crate::closing::Change::Expire) {
                return Err(Failure::Malformed(Malformed::Action));
            }
            // a declaration is the fleet config's word, alone in its batch,
            // and takes no name someone holds for 30 minutes
            if let Act::Declare(d) = &p.act {
                if b.entries.len() != 1 || b.email.is_some() || b.password.is_some() {
                    return Err(Failure::Malformed(Malformed::Action));
                }
                if !d.file.fresh() {
                    return Err(Failure::Malformed(Malformed::Name));
                }
                if d.file.accounts.iter().any(|a| holds.iter().any(|h| h.name.bytes() == a.name.bytes() && h.invite != a.key && h.until > at)) {
                    return Err(Failure::Hold(HoldRefused::HeldByOther));
                }
            }
            let account = match &p.act {
                Act::Policy(e) => e.signer,
                Act::Closing(e) => e.account,
                Act::Contact(e) => e.account,
                Act::Names(e) => e.signer,
                Act::SignIn(st) => st.account,
                Act::Declare(d) => d.signer,
            };
            let power = match &p.act {
                Act::Policy(_) => Some(signin::Power::Grant),
                Act::Closing(_) => Some(signin::Power::Grant),
                Act::Contact(e) => (!e.change.by_contact()).then(|| contact_power(&e.change)),
                Act::Names(e) => Some(signin::entry_power(&e.action)),
                Act::SignIn(st) => Some(signin::step_power(&state.signin, st)),
                Act::Declare(_) => None,
            };
            if let Some(power) = power {
                self.permits(&state, &account, &p.by, power)?;
            }
            // a rotation's witness grants too, holds included
            if let Act::SignIn(st) = &p.act {
                if let Change::Root(_, witness) = st.change {
                    self.permits(&state, &account, &witness, signin::Power::Witness)?;
                }
            }
            // an organisation's key is no key the sign-in records use either
            if let Act::Names(e) = &p.act {
                if let Action::Found(_, k) = &e.action {
                    if signin::taken(&state.signin, k) || signin::named(&state.names, k) {
                        return Err(Failure::Refused(log::Refused::KeyInUse));
                    }
                }
            }
            if let Act::Policy(e) = &p.act {
                match e.change {
                    policy::Change::Ban { at: signed_at } | policy::Change::Purge { at: signed_at } => {
                        if signed_at > now || now - signed_at > 60 { return Err(Failure::Access("policy timestamp is not current".into())); }
                    }
                    policy::Change::Extend { .. } => {}
                }
            }
            // a guest's sign-up (a claim through an open guest invite, as the
            // batch has left the state so far): each one paced per inviter
            // and per source; one over refuses the whole batch
            if let Act::Names(e) = &p.act {
                if matches!(e.action, Action::Claim(_)) {
                    if let Some(i) = log::guest_invite_of(&state.names.guest_invites, &e.signer) {
                        let inviter = state.names.guest_invites[i].by;
                        let pending = signed_up.iter().filter(|k| **k == inviter).count() as u32;
                        if !self.limits.guest_sign_up(&inviter, &e.signer, self.source.as_deref(), pending, now) {
                            return Err(Failure::TooMany("too many guest sign-ups: wait a while and try again".into()));
                        }
                        signed_up.push(inviter);
                    }
                }
            }
            state.apply_at(&p.act, &p.by, self.len() + made.len() as u64)?;
            // a contact's step only from a device of the account the naming
            // means, and only while that account is a member's
            if let Act::Contact(e) = &p.act {
                if e.change.by_contact() {
                    let proof = b.contact.as_ref().ok_or_else(|| Failure::Access("contact: NoProof".into()))?;
                    let d = state.contact(&e.account).named.ok_or_else(|| Failure::Access("contact: NotNamed".into()))?;
                    let who = state.is_contact(&e.account, &d, proof, &signed_bytes(&self.owner, &p.act, &p.by), at)?;
                    self.permits(&state, &who, &proof.by, signin::Power::Grant)?;
                }
            }
            // a new name meets today's rule, wherever it lands in the log
            if let Act::Names(e) = &p.act {
                log::fresh(e).map_err(Failure::Refused)?;
            }
            if let Act::Names(e) = &p.act {
                if matches!(e.action, Action::Claim(_)) {
                    holds = hold::release(&holds, &e.signer, at);
                }
            }
            // a replaced or spent first invite's hold goes with it
            holds.retain(|h| log::contains_key(&state.names.invited, &h.invite));
            let index = self.len() + made.len() as u64;
            head = chain(&head, index, at, &signed_bytes(&self.owner, &p.act, &p.by), &p.sig.bytes());
            let mut signed = signed.clone();
            if let Sig::Ssh(_) = p.sig {
                signed.by = None;
            }
            made.push(Record {
                index,
                at,
                signed,
                hash: hex::encode(head),
            });
            acts.push(p.act);
        }
        // a password file only with the password way it belongs to
        let mut password = None;
        if let Some(up) = &b.password {
            let account = acts
                .iter()
                .find_map(|a| match a {
                    Act::SignIn(st) => match st.change {
                        Change::Add(w) if w.kind == PASSWORD => Some(st.account),
                        Change::Register(_, w) if w.kind == PASSWORD => Some(st.account),
                        _ => None,
                    },
                    _ => None,
                })
                .ok_or(Failure::Malformed(Malformed::Action))?;
            let file = password::password_file(&b64(up)?).map_err(|_| Failure::Malformed(Malformed::Json))?;
            // only the credential id this account's own signed registration was given
            let cid = b
                .password_cid
                .as_deref()
                .and_then(|c| hex::decode(c).ok())
                .filter(|c| self.pending_cid.get(&account) == Some(c))
                .ok_or(Failure::Malformed(Malformed::Key))?;
            password = Some((account, (cid, file)));
        }

        let mut w = Writes::default();
        let mut events = Vec::new();
        for r in &made {
            w.put.insert(record_key(r.index), serde_json::to_string(r).unwrap_or_default());
        }
        // the private address: an invite's, or a new account's at its claim.
        // An existing account changes it only on its own (POST /v1/email), so
        // a notice of a new way in always goes to the address already on file.
        let mut new_email = None;
        if let Some(email) = &b.email {
            let target = acts
                .iter()
                .find_map(|a| match a {
                    Act::Names(e) => match e.action {
                        Action::Invite(k) => Some(k),
                        Action::Claim(_) => Some(e.signer),
                        _ => None,
                    },
                    _ => None,
                })
                .ok_or(Failure::Malformed(Malformed::Action))?;
            if self.emails.contains_key(&target) && log::account_of(&self.state.names.accounts, &target).is_some() {
                return Err(Failure::Malformed(Malformed::Action));
            }
            // a guest's name is linked to no address (games.md, Guests)
            if log::guest_invite_of(&self.state.names.guest_invites, &target).is_some()
                || log::guest_invite_of(&state.names.guest_invites, &target).is_some()
                || log::account_of(&state.names.accounts, &target).is_some_and(|i| log::is_guest_account(&state.names.accounts[i]))
            {
                return Err(Failure::Malformed(Malformed::Action));
            }
            // an invite email says who invited: the fleet's key is no one, so
            // the first invite's code is handed over, never emailed
            let by_fleet = acts.iter().any(|a| matches!(a, Act::Names(e) if e.signer == self.owner));
            if by_fleet {
                return Err(Failure::Malformed(Malformed::Action));
            }
            new_email = Some((target, lower_domain(email)));
        }
        // notices go to the address on file before this batch
        let on_file = self.emails.clone();
        let mut fresh_address = None;
        if let Some((target, email)) = new_email {
            w.put.insert(format!("m:{}", hex::encode(target)), email.clone());
            // a new account's own address is confirmed with Cloudflare; an
            // invite's is, before its invite is sent
            let invited_here = acts.iter().any(|a| matches!(a, Act::Names(e) if matches!(e.action, Action::Invite(_))));
            if !invited_here && on_file.get(&target) != Some(&email) {
                fresh_address = Some((target, email.clone()));
            }
            // remembered for good: set at sign-up, by no way
            w.put.insert(format!("f:{}", hex::encode(target)), email.clone());
            self.signup_email.insert(target, email.clone());
            self.emails.insert(target, email);
        }
        if let Some((account, (cid, file))) = password {
            let pj = PasswordJson { cid: hex::encode(&cid), file: B64.encode(&file) };
            w.put.insert(format!("p:{}", hex::encode(account)), serde_json::to_string(&pj).unwrap_or_default());
            w.delete.push(format!("c:{}", hex::encode(account)));
            self.pending_cid.remove(&account);
            self.passwords.insert(account, (cid, file));
        }
        // each notice with the account it is about, so an erased account's
        // waiting notices are found by that and never by an address
        struct Ev {
            index: u64,
            event: &'static str,
            to: String,
            username: Option<String>,
            by: Option<String>,
            code: Option<String>,
            way: Option<String>,
            account: Key,
            next_at: u64,
        }
        let ev = |index: u64, event: &'static str, to: String, username: Option<String>, account: Key| Ev {
            index, event, to, username, by: None, code: None, way: None, account, next_at: at,
        };
        let mut evs: Vec<Ev> = Vec::new();
        if let Some((target, to)) = fresh_address {
            evs.push(ev(made[0].index, "verify", to, None, target));
        }
        for (r, act) in made.iter().zip(&acts) {
            match act {
                Act::Policy(_) | Act::Declare(_) => {}
                // closed: told to every address that would hear of a removal
                // (the current one, those left this week, the sign-up one),
                // and reminded a week before the deadline
                Act::Closing(e) => {
                    if e.change == crate::closing::Change::Close {
                        let name = state.username(&e.account);
                        for to in self.told_at(&on_file, &e.account, at) {
                            evs.push(ev(r.index, "account-closed", to, name.clone(), e.account));
                        }
                        if let Some(to) = on_file.get(&e.account).or_else(|| self.signup_email.get(&e.account)) {
                            let mut remind = ev(r.index, "account-closing", to.clone(), name.clone(), e.account);
                            remind.next_at = at.saturating_add(crate::closing::CLOSE_SECONDS).saturating_sub(crate::closing::REMIND_BEFORE);
                            evs.push(remind);
                        }
                    }
                }
                // a naming, an ask and an opening are told to every address
                // that hears of a closing; an ask again half way and three
                // days before its wait is over (mailside.rs says until when)
                Act::Contact(e) => {
                    use crate::recovery_contacts::{Change, DAY};
                    let event = match e.change {
                        Change::Name { .. } => "contact-named",
                        Change::Ask => "contact-asked",
                        Change::Open | Change::Take => "contact-open",
                        _ => continue,
                    };
                    let name = state.username(&e.account);
                    let mut times = vec![at];
                    if let (Change::Ask, Some(d)) = (e.change, state.contact(&e.account).named) {
                        times.extend([at.saturating_add(d.wait() / 2), at.saturating_add(d.wait()).saturating_sub(3 * DAY)]);
                    }
                    for to in self.told_at(&on_file, &e.account, at) {
                        for t in &times {
                            let mut v = ev(r.index, event, to.clone(), name.clone(), e.account);
                            // who it is, where they have shown it: never at the naming
                            v.by = b.contact.as_ref().filter(|_| e.change.by_contact()).and_then(|p| state.username(&p.account));
                            v.next_at = *t;
                            evs.push(v);
                        }
                    }
                }
                Act::Names(e) => {
                    if let Action::Invite(k) = e.action {
                        if let Some(to) = self.emails.get(&k) {
                            let mut v = ev(r.index, "invite-created", to.clone(), None, k);
                            v.by = state.username(&e.signer);
                            v.code = b.code.clone();
                            evs.push(v);
                        }
                    }
                }
                Act::SignIn(st) => {
                    if let Change::Add(way) = st.change {
                        if let Some(to) = on_file.get(&st.account) {
                            let mut v = ev(r.index, "device-added", to.clone(), state.username(&st.account), st.account);
                            v.way = Some(way_name(way.kind).to_string());
                            evs.push(v);
                        }
                    }
                }
            }
        }
        for v in evs {
            let e = Event {
                n: self.next_event,
                event: v.event.into(),
                to: v.to,
                username: v.username,
                by: v.by,
                step: 0,
                next_at: v.next_at,
                code: v.code,
                way: v.way,
                index: v.index,
                // a reminder is dated when it is due, so it is not given up before
                at: v.next_at,
                removal: None,
                account: Some(hex::encode(v.account)),
                forget: false,
            };
            self.next_event += 1;
            w.put.insert(event_key(e.n), serde_json::to_string(&e).unwrap_or_default());
            self.outbox.insert(e.n, e.clone());
            events.push(e);
        }
        // a restore takes the closed account's reminder back
        for act in &acts {
            if let Act::Closing(e) = act {
                if e.change == crate::closing::Change::Restore {
                    let hexed = hex::encode(e.account);
                    let gone: Vec<u64> = self.outbox.values()
                        .filter(|x| x.event == "account-closing" && x.account.as_deref() == Some(hexed.as_str()))
                        .map(|x| x.n).collect();
                    for n in gone {
                        self.outbox.remove(&n);
                        w.put.remove(&event_key(n));
                        w.delete.push(event_key(n));
                    }
                }
            }
        }
        // a removal of a vouched way asked: told to the address on file ("Is
        // this you?"), with a hold link when a vouched way asked
        let mut told: Vec<(Key, Key)> = Vec::new();
        for (r, act) in made.iter().zip(&acts) {
            let Act::SignIn(st) = act else { continue };
            let Change::Remove(k) = st.change else { continue };
            // one notice per ask still waiting at the end of the batch
            if told.contains(&(st.account, k)) {
                continue;
            }
            // each address with the way that set it: the current one (if
            // any) and those left this week
            let mut tos: Vec<(String, Option<Key>, Option<u64>)> = Vec::new();
            if let Some(to) = on_file.get(&st.account) {
                tos.push((to.clone(), self.email_by.get(&st.account).copied(), self.email_set.get(&st.account).copied()));
            }
            for pv in self.prev_emails.get(&st.account).map(|v| v.as_slice()).unwrap_or(&[]) {
                if at < pv.until {
                    tos.push((pv.address.clone(), pv.by.as_deref().map(|b| hex32(b).unwrap_or([0; 32])), pv.set_at));
                }
            }
            let Some(a) = signin::find(&state.signin, &st.account) else { continue };
            let ways = &state.signin.accounts[a];
            let Some(p) = signin::pending_of(&ways.pending, &k) else { continue };
            if p.since != st.at || p.by != st.by {
                continue;
            }
            told.push((st.account, k));
            let kind = |key: &Key| ways.ways.iter().find(|x| x.key == *key).map(|x| x.kind);
            let asker = if p.by == ways.root {
                "recovery key".to_string()
            } else if p.contestable {
                "unapproved".to_string()
            } else {
                way_name(kind(&p.by).unwrap_or(signin::DEVICE)).to_string()
            };
            // one notice per address; its link if any record of that address
            // (current or left) was set by neither the way asked of nor the asker
            let mut addresses: Vec<(String, bool)> = Vec::new();
            for (to, set_by, set_at) in &tos {
                let free = !set_by.is_some_and(|b| b == p.key || self.askers_own(&b, &p.by, p.since, *set_at));
                match addresses.iter_mut().find(|(a, _)| same_address(a, to)) {
                    Some(e) => e.1 |= free,
                    None => addresses.push((to.clone(), free)),
                }
            }
            for (to, free) in addresses {
                let e = Event {
                    n: self.next_event,
                    event: "removal-asked".into(),
                    to,
                    username: state.username(&st.account),
                    by: None,
                    step: 0,
                    next_at: at,
                    code: None,
                    way: kind(&k).map(|x| way_name(x).to_string()),
                    index: r.index,
                    at,
                    account: None,
                    forget: false,
                    removal: Some(Removal {
                        account: hex::encode(st.account),
                        key: hex::encode(k),
                        by: hex::encode(p.by),
                        since: p.since,
                        until: p.since.saturating_add(p.wait),
                        asker: asker.clone(),
                        // never to an address the way asked of set (it would hold
                        // its own removal), or the asker or a way it added lately
                        // set (it would hold its own ask and freeze the way it
                        // asked of)
                        hold: crate::held::holdable(&state, &st.account, &p) && free,
                        contestable: p.contestable,
                    }),
                };
                self.next_event += 1;
                w.put.insert(event_key(e.n), serde_json::to_string(&e).unwrap_or_default());
                self.outbox.insert(e.n, e.clone());
                events.push(e);
            }
        }
        // a device asked to replace the recovery key: every address on file
        // and those left this week hear of it ("Is this you?")
        for (r, act) in made.iter().zip(&acts) {
            let Act::SignIn(st) = act else { continue };
            let Change::AskRoot(k) = st.change else { continue };
            let Some(a) = signin::find(&state.signin, &st.account) else { continue };
            if state.signin.accounts[a].root_ask.is_none_or(|x| x.new != k || x.since != st.at) {
                continue;
            }
            let mut tos: Vec<String> = on_file.get(&st.account).cloned().into_iter().collect();
            for pv in self.prev_emails.get(&st.account).map(|v| v.as_slice()).unwrap_or(&[]) {
                if at < pv.until && !tos.iter().any(|t| same_address(t, &pv.address)) {
                    tos.push(pv.address.clone());
                }
            }
            for to in tos {
                let e = Event {
                    n: self.next_event,
                    event: "root-asked".into(),
                    to,
                    username: state.username(&st.account),
                    by: None,
                    step: 0,
                    next_at: at,
                    code: None,
                    way: Some(way_name(signin::DEVICE).to_string()),
                    index: r.index,
                    at,
                    account: None,
                    forget: false,
                    removal: Some(Removal {
                        account: hex::encode(st.account),
                        key: hex::encode(k),
                        by: hex::encode(st.by),
                        since: st.at,
                        until: st.at.saturating_add(signin::WAIT),
                        asker: way_name(signin::DEVICE).to_string(),
                        hold: false,
                        contestable: false,
                    }),
                };
                self.next_event += 1;
                w.put.insert(event_key(e.n), serde_json::to_string(&e).unwrap_or_default());
                self.outbox.insert(e.n, e.clone());
                events.push(e);
            }
        }
        if !events.is_empty() {
            w.put.insert("s:events".into(), self.next_event.to_string());
        }
        // a cancelled invite takes its address and its unsent email with it
        for a in &acts {
            if let Act::Names(e) = a {
                // (an open invite only: a used one's key is a member's, and
                // so is the address kept under it)
                if let Action::CancelInvite(k) = e.action.clone() {
                    if log::account_of(&state.names.accounts, &k).is_some() {
                        continue;
                    }
                    if self.emails.remove(&k).is_some() {
                        w.delete.push(format!("m:{}", hex::encode(k)));
                    }
                    if let Some(index) = self.invite_index(&k) {
                        let gone: Vec<u64> = self
                            .outbox
                            .values()
                            .filter(|ev| ev.event == "invite-created" && ev.index == index)
                            .map(|ev| ev.n)
                            .collect();
                        for n in gone {
                            self.outbox.remove(&n);
                            w.delete.push(event_key(n));
                        }
                    }
                }
            }
        }
        // a removed or closed account's mail key and password go with it, and
        // so do those of a declared account a newer declaration ended
        let ended: Vec<Key> = self
            .state
            .declared
            .current
            .iter()
            .map(|d| d.key)
            .filter(|k| state.declared.of(k).is_none())
            .collect();
        let gone_keys = acts
            .iter()
            .filter_map(|a| match a {
                Act::Names(e) => match e.action {
                    Action::Remove(k) => Some(k),
                    Action::Close => Some(e.signer),
                    _ => None,
                },
                _ => None,
            })
            .chain(ended);
        for k in gone_keys {
            if self.mail_keys.remove(&k).is_some() {
                w.delete.push(format!("x:{}", hex::encode(k)));
            }
            if self.passwords.remove(&k).is_some() {
                w.delete.push(format!("p:{}", hex::encode(k)));
            }
        }
        // a mail key goes with the way that published it: the next unlock of
        // a device still in publishes it again
        for a in &acts {
            if let Act::SignIn(st) = a {
                if let Change::Remove(k) = st.change {
                    // only asked (a vouched way, waiting): still listed, its key stays
                    let still = signin::find(&state.signin, &st.account)
                        .is_some_and(|i| signin::listed(&state.signin.accounts[i].ways, &k));
                    if !still && self.mail_keys.get(&st.account).is_some_and(|m| m.by == hex::encode(k)) {
                        self.mail_keys.remove(&st.account);
                        w.delete.push(format!("x:{}", hex::encode(st.account)));
                    }
                }
                // a replaced root's mail key goes with it, as a removed way's
                if let Change::Root(..) | Change::RootByDevice(_) = st.change {
                    let speaks = |by: &str| {
                        signin::find(&state.signin, &st.account).is_some_and(|i| {
                            let ways = &state.signin.accounts[i];
                            by == hex::encode(ways.root) || ways.ways.iter().any(|x| by == hex::encode(x.key))
                        })
                    };
                    if self.mail_keys.get(&st.account).is_some_and(|m| !speaks(&m.by)) {
                        self.mail_keys.remove(&st.account);
                        w.delete.push(format!("x:{}", hex::encode(st.account)));
                    }
                }
            }
        }
        // a password way removed takes its file with it
        for a in &acts {
            if let Act::SignIn(st) = a {
                let left = signin::find(&state.signin, &st.account)
                    .map(|i| state.signin.accounts[i].ways.iter().any(|w| w.kind == PASSWORD))
                    .unwrap_or(false);
                if !left && self.passwords.remove(&st.account).is_some() {
                    w.delete.push(format!("p:{}", hex::encode(st.account)));
                }
            }
        }
        // the mail Worker's names table follows names, ways, mail keys and removals
        if acts.iter().any(|a| match a {
            Act::Names(e) => matches!(e.action, Action::Claim(_) | Action::Rename(_) | Action::Remove(_) | Action::Found(..) | Action::Close),
            Act::SignIn(_) | Act::Policy(_) | Act::Closing(_) | Act::Declare(_) => true,
            Act::Contact(_) => false,
        }) {
            self.dir_dirty = true;
            w.put.insert("s:dir".into(), "1".into());
        }
        let holds_changed = holds.len() != self.holds.len();
        for inviter in &signed_up {
            self.limits.guest_signed_up(inviter, now);
        }
        self.state = state;
        self.holds = holds;
        self.head = head;
        self.records.extend(made.iter().cloned());
        for a in &acts {
            self.note_added(a, at);
        }
        if holds_changed {
            self.holds_write(&mut w);
        }
        self.held_prune(now, &mut w);
        self.drop_stale_notices(&mut w);
        self.contact_parts.prune(&self.state, &mut w);
        Ok(Reply {
            status: 200,
            body: json!({ "entries": made }).to_string(),
            writes: w,
            events,
            page: None,
            need: Vec::new(),
            list: None,
            retry_after: None,
        })
    }

    // POST /v1/hold {invite, name, signature}: 30 minutes, never in the log
    fn hold(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            invite: String,
            name: String,
            signature: String,
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let invite = hex32(&r.invite).map_err(Failure::Malformed)?;
        // the fleet's key is never invited, so never holds a name
        if invite == self.owner {
            return Err(Failure::Hold(HoldRefused::NotInvited));
        }
        let name = Name::new(r.name.as_bytes()).ok_or(Failure::Malformed(Malformed::Name))?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        if !crate::wire::ed_ok(&invite, &hold_bytes(&self.owner, &invite, name.bytes()), &sig) {
            return Err(Failure::BadSignature);
        }
        // a declared name only for its key, and a declared key only its name
        let declared_for = self.state.declared.name_for(name.bytes());
        if declared_for.is_some_and(|k| k != invite)
            || self.state.declared.declared_ever(&invite) && declared_for != Some(invite)
        {
            return Err(Failure::Hold(HoldRefused::HeldByOther));
        }
        // never before the latest access change, so every change keeps its place
        let at = now.max(self.state.names.now).max(self.access.latest_at);
        let holds = hold::place(&self.state.names, &self.holds, &invite, &name, at).map_err(Failure::Hold)?;
        self.holds = holds;
        let until = hold::hold_of(&self.holds, &invite, at).map(|i| self.holds[i].until).unwrap_or(at);
        let mut reply = Reply::json(json!({ "name": r.name, "until": until }));
        self.holds_write(&mut reply.writes);
        Ok(reply)
    }

    // the join mailbox: a new device's request and its answer, each written
    // once under a name only those shown the code know, gone after 15 minutes
    fn mailbox_put(&mut self, id: &str, body: &[u8], now: u64) -> Reply {
        if body.len() > MAILBOX_BYTES {
            return Reply::error(413, "too large");
        }
        let mut w = Writes::default();
        let gone: Vec<String> = self
            .mailbox
            .iter()
            .filter(|(_, m)| now >= m.at.saturating_add(MAILBOX_SECS))
            .map(|(k, _)| k.clone())
            .collect();
        for k in gone {
            self.mailbox.remove(&k);
            w.delete.push(format!("j:{k}"));
        }
        if self.mailbox.contains_key(id) {
            return Reply {
                writes: w,
                ..Reply::error(409, "already written")
};
        }
        if self.mailbox.len() >= MAILBOX_MAX {
            // room comes when the oldest message's time is up
            let oldest = self.mailbox.values().map(|m| m.at).min().unwrap_or(now);
            return Reply {
                writes: w,
                ..Reply::wait(503, "the mailbox is full: try again in a few minutes", oldest.saturating_add(MAILBOX_SECS).saturating_sub(now))
            };
        }
        let m = Mail {
            at: now,
            body: B64.encode(body),
        };
        w.put.insert(format!("j:{id}"), serde_json::to_string(&m).unwrap_or_default());
        self.mailbox.insert(id.to_string(), m);
        Reply {
            writes: w,
            ..Reply::json(json!({ "ok": true }))
}
    }

    // POST /v1/email {account, email, by, seq, signature}: an account's
    // outside address changed on its own, by one of its ways (seq above the
    // last change's); the old address is told
    fn email(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            account: String,
            email: String,
            by: String,
            seq: u64,
            signature: String,
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&r.account).map_err(Failure::Malformed)?;
        let by = hex32(&r.by).map_err(Failure::Malformed)?;
        if !good_email(&r.email) {
            return Err(Failure::Malformed(Malformed::Json));
        }
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        if !crate::wire::ed_ok(&by, &email_bytes(&self.owner, &account, &by, r.seq, &r.email), &sig) {
            return Err(Failure::BadSignature);
        }
        // kept with its domain in lower case, so addresses compare as mailed
        let r = Req { email: lower_domain(&r.email), ..r };
        if signin::find(&self.state.signin, &account).is_none()
            || !signin::speaker_ok(&self.state.signin, &self.state.names, &account, &by)
        {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        // never from a way whose removal is asked or held, nor while any ask
        // is held: where "Is this you?" goes does not move
        self.permits(&self.state, &account, &by, signin::Power::Redirect)?;
        if r.seq <= self.email_seq.get(&account).copied().unwrap_or(0) {
            return Err(Failure::SignIn(SignInRefused::Replayed));
        }
        // the address already on file: nothing to change (and no way takes
        // over who set it)
        if self.emails.get(&account).is_some_and(|e| same_address(e, &r.email)) {
            return Err(Failure::SignIn(SignInRefused::Taken));
        }
        // every address changed away from in the last week, kept to hear of
        // removals and of each change after it: never more than PREV_EMAILS
        let mut prev: Vec<Prev> =
            self.prev_emails.get(&account).cloned().unwrap_or_default().into_iter().filter(|p| now < p.until).collect();
        // a new address is refused once PREV_EMAILS were left this week; one
        // already on the list (changing back) never is
        let known = prev.iter().any(|p| same_address(&p.address, &r.email));
        if !known && prev.len() >= PREV_EMAILS {
            return Err(Failure::SignIn(SignInRefused::Waiting));
        }
        // one change in EMAIL_EVERY, back and forth included: the notices
        // each change sends stay few
        if self.email_at.get(&account).is_some_and(|t| now < t.saturating_add(EMAIL_EVERY)) {
            return Err(Failure::SignIn(SignInRefused::Waiting));
        }
        let mut w = Writes::default();
        let mut events = Vec::new();
        let mut n = self.next_event;
        let mut add = |event: &str, to: String, username: Option<String>| {
            events.push(Event {
                n,
                event: event.into(),
                to,
                username,
                by: None,
                step: 0,
                next_at: now,
                code: None,
                way: None,
                index: self.records.len() as u64,
                at: now,
                removal: None,
                account: Some(hex::encode(account)),
                forget: false,
            });
            n += 1;
        };
        // "Is this you?" to the address it changes from, and to every address
        // changed away from within the week
        // (one unsent at a time per address: back and forth sends no more)
        // (this account's notices only: two accounts may share an address)
        let me = Some(hex::encode(account));
        let unsent: Vec<String> = self
            .outbox
            .values()
            .filter(|e| e.event == "address-changed" && e.account == me)
            .map(|e| e.to.clone())
            .collect();
        let mut before = None;
        if let Some(old) = self.emails.get(&account) {
            if !unsent.iter().any(|u| same_address(u, old)) {
                add("address-changed", old.clone(), self.state.username(&account));
            }
            before = Some(old.clone());
        }
        for pv in &prev {
            let same_as_before = before.as_ref().is_some_and(|b| same_address(b, &pv.address));
            if !same_as_before && !same_address(&pv.address, &r.email) && !unsent.iter().any(|u| same_address(u, &pv.address)) {
                add("address-changed", pv.address.clone(), self.state.username(&account));
            }
        }
        // one unsent confirmation per account and address
        let me_hex = Some(hex::encode(account));
        if !self.outbox.values().any(|e| e.event == "verify" && e.account == me_hex && same_address(&e.to, &r.email)) {
            add("verify", r.email.clone(), None);
        }
        for e in &events {
            w.put.insert(event_key(e.n), serde_json::to_string(e).unwrap_or_default());
        }
        w.put.insert("s:events".into(), n.to_string());
        w.put.insert(format!("m:{}", hex::encode(account)), r.email.clone());
        w.put.insert(format!("n:{}", hex::encode(account)), r.seq.to_string());
        for e in &events {
            self.outbox.insert(e.n, e.clone());
        }
        self.next_event = n;
        // the address it was changed from hears of removals asked for the
        // week after too: a changed address hides no "Is this you?"
        if let Some(old) = before {
            let until = now.saturating_add(signin::WAIT);
            let set_by = self.email_by.get(&account).map(hex::encode);
            let set_at = self.email_set.get(&account).copied();
            match prev.iter_mut().find(|p| same_address(&p.address, &old)) {
                Some(e) => {
                    e.until = until;
                    e.by = set_by;
                    e.set_at = set_at;
                }
                None => prev.push(Prev { address: old, until, by: set_by, set_at }),
            }
        }
        w.put.insert(format!("v:{}", hex::encode(account)), serde_json::to_string(&prev).unwrap_or_default());
        // changing back to an address left this week: it keeps who set it
        // first, and when
        let signed_up_with = self.signup_email.get(&account).is_some_and(|a| same_address(a, &r.email));
        let (set_by, set_at) = match prev.iter().find(|p| same_address(&p.address, &r.email)) {
            _ if signed_up_with => (None, 0),
            Some(p) => (p.by.as_deref().and_then(|b| hex32(b).ok()), p.set_at.unwrap_or(0)),
            None => (Some(by), now),
        };
        match set_by {
            Some(b) => {
                w.put.insert(format!("b:{}", hex::encode(account)), hex::encode(b));
                self.email_by.insert(account, b);
            }
            None => {
                w.delete.push(format!("b:{}", hex::encode(account)));
                self.email_by.remove(&account);
            }
        }
        w.put.insert(format!("w:{}", hex::encode(account)), set_at.to_string());
        self.email_set.insert(account, set_at);
        w.put.insert(format!("t:{}", hex::encode(account)), now.to_string());
        self.prev_emails.insert(account, prev);
        self.email_at.insert(account, now);
        self.emails.insert(account, r.email);
        self.email_seq.insert(account, r.seq);
        Ok(Reply {
            writes: w,
            events,
            ..Reply::json(json!({ "ok": true }))
})
    }

    // Closed accounts whose 90 days of log time are over (closing.rs): each
    // gets its expiry record, which nobody signs and the rules take only
    // now, and everything kept here about it that can be erased is. What
    // stays is the log itself (its names, held for good, its keys and its
    // dates) and the small tables that say it is gone.
    pub fn expire_due(&mut self, now: u64) -> Writes {
        let mut w = Writes::default();
        let at = now.max(self.state.names.now).max(self.access.latest_at);
        let due: Vec<(Key, u64)> = self
            .state
            .closing
            .iter()
            .filter(|c| !self.stuck.contains(&c.account))
            .filter(|c| matches!(c.status, crate::closing::Status::Closed { since, .. } if at >= since.saturating_add(crate::closing::CLOSE_SECONDS)))
            .map(|c| (c.account, c.revision.saturating_add(1)))
            .collect();
        for (account, seq) in due {
            let act = Act::Closing(crate::closing::Entry { account, by: account, seq, change: crate::closing::Change::Expire, at });
            let sig = Sig::Ed([0; 64]);
            let index = self.len();
            let mut state = self.state.clone();
            if let Err(f) = state.apply_at(&act, &account, index) {
                #[cfg(not(target_arch = "wasm32"))]
                eprintln!("closing: {} does not expire: {}", hex::encode(account), f.message());
                let _ = f;
                self.stuck.insert(account);
                continue;
            }
            let head = chain(&self.head, index, at, &signed_bytes(&self.owner, &act, &account), &sig.bytes());
            let r = Record { index, at, signed: crate::wire::request(&act, &account, &sig), hash: hex::encode(head) };
            w.put.insert(record_key(index), serde_json::to_string(&r).unwrap_or_default());
            // its ways, before the expiry drops them: their key packages go
            let ways: Vec<Key> = signin::find(&self.state.signin, &account)
                .map(|i| self.state.signin.accounts[i].ways.iter().map(|x| x.key).collect())
                .unwrap_or_default();
            let username = self.state.username(&account);
            self.state = state;
            self.head = head;
            self.records.push(r);
            self.forget_account(&account, &ways, username, index, at, &mut w);
            self.contact_parts.prune(&self.state, &mut w);
            self.dir_dirty = true;
            w.put.insert("s:dir".into(), "1".into());
        }
        w
    }

    // Whether any account still uses this outside address: as its current
    // one, its sign-up one or one it left that still hears (unexpired), in
    // any case (as the mail Worker's toLowerCase). Asked again when the last
    // notice is sent: an address the mail side forgets must be nobody's
    pub(crate) fn address_in_use(&self, to: &str, now: u64) -> bool {
        let to = to.to_lowercase();
        let same = |x: &str| x.to_lowercase() == to;
        self.emails.values().any(|x| same(x))
            || self.signup_email.values().any(|x| same(x))
            || self.prev_emails.values().flatten().any(|p| now < p.until && same(&p.address))
    }

    // when the next closed account expires, for the alarm
    pub fn next_expiry_at(&self) -> Option<u64> {
        self.state.closing.iter().filter(|c| !self.stuck.contains(&c.account)).filter_map(|c| match c.status {
            crate::closing::Status::Closed { since, .. } => Some(since.saturating_add(crate::closing::CLOSE_SECONDS)),
            _ => None,
        }).min()
    }

    // Everything this Worker keeps about an expired account beyond its log
    // records: its addresses (but for one last notice, which drops itself
    // once sent), password file, mail key, guess and sequence counts, asks
    // held from email, notices waiting, its ways' MLS key packages, its Git
    // visibility rows and its own access record.
    fn forget_account(&mut self, account: &Key, ways: &[Key], username: Option<String>, index: u64, at: u64, w: &mut Writes) {
        let hexed = hex::encode(account);
        let mut addresses: Vec<String> = Vec::new();
        let current = self.emails.remove(account);
        addresses.extend(current.clone());
        addresses.extend(self.signup_email.remove(account));
        addresses.extend(self.prev_emails.remove(account).unwrap_or_default().into_iter().map(|p| p.address));
        self.email_seq.remove(account);
        self.email_by.remove(account);
        self.email_at.remove(account);
        self.email_set.remove(account);
        self.passwords.remove(account);
        self.pending_cid.remove(account);
        self.reg_seq.remove(account);
        self.guesses.remove(account);
        self.mail_keys.remove(account);
        self.kinds.retain(|(a, _), _| a != account);
        w.delete_prefix.push(format!("z:{hexed}:"));
        self.logins.retain(|_, l| l.account != *account);
        for p in ["m:", "f:", "v:", "n:", "b:", "w:", "t:", "p:", "c:", "r:", "g:", "x:"] {
            w.delete.push(format!("{p}{hexed}"));
        }
        // notices still waiting for it, and asks held from its email
        let gone: Vec<u64> = self
            .outbox
            .values()
            .filter(|e| e.account.as_deref() == Some(hexed.as_str()) || e.removal.as_ref().is_some_and(|r| r.account == hexed))
            .map(|e| e.n)
            .collect();
        for n in gone {
            self.outbox.remove(&n);
            w.put.remove(&event_key(n));
            w.delete.push(event_key(n));
        }
        let held: Vec<u64> = self.held.iter().filter(|(_, h)| h.account == *account).map(|(n, _)| *n).collect();
        for n in held {
            self.held.remove(&n);
            w.delete.push(crate::held::held_key(n));
        }
        for k in ways {
            self.mls.forget_way(k);
            w.delete.push(format!("k:{}", hex::encode(k)));
        }
        self.visibility.forget(account);
        w.delete_prefix.push(format!("{}{hexed}:", crate::visibility::PREFIX));
        w.delete.push(format!("{}{hexed}", crate::visibility::MIGRATED));
        self.ordered.forget(account);
        w.delete_prefix.push(format!("{}{hexed}:", crate::ordered::PREFIX));
        w.delete.push(format!("{}{hexed}", crate::ordered::COUNT));
        let id = crate::orgs::record_id(&self.owner, account);
        self.access.forget(&id, account);
        let id = hex::encode(id);
        w.delete_prefix.push(format!("{}{id}:", crate::orgs::STORED));
        w.delete.push(format!("{}{id}", crate::orgs::SNAPSHOT));
        w.delete.push(format!("{}{id}", crate::orgs::INDEX));
        w.delete_prefix.push(format!("{}{hexed}:", crate::orgs::MARK));
        // one last notice to the address it had, and the mail side forgets
        // that address unless another account still uses it
        if let Some(to) = current.or_else(|| addresses.first().cloned()) {
            let shared = self.address_in_use(&to, at);
            let e = Event {
                n: self.next_event,
                event: "account-erased".into(),
                to,
                username,
                by: None,
                step: 0,
                next_at: at,
                code: None,
                way: None,
                index,
                at,
                removal: None,
                account: Some(hexed.clone()),
                forget: !shared,
            };
            self.next_event += 1;
            w.put.insert(event_key(e.n), serde_json::to_string(&e).unwrap_or_default());
            self.outbox.insert(e.n, e);
        }
    }

    // the log record of the newest invite of `k`
    fn invite_index(&self, k: &Key) -> Option<u64> {
        let key = hex::encode(k);
        self.records
            .iter()
            .rev()
            .find(|r| (r.signed.action == "invite" || r.signed.action == "invite-guest") && r.signed.key.as_deref() == Some(key.as_str()))
            .map(|r| r.index)
    }

    // POST /v1/invites {account, by, at, signature}: the open invites, with
    // the addresses they went to, for an admin. Signed by one of the admin's
    // ways within 5 minutes of now (a read: a replay shows the same list)
    fn invites(&self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            account: String,
            by: String,
            at: u64,
            signature: String,
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&r.account).map_err(Failure::Malformed)?;
        let by = hex32(&r.by).map_err(Failure::Malformed)?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        if !crate::wire::ed_ok(&by, &invites_bytes(&self.owner, &account, &by, r.at), &sig) {
            return Err(Failure::BadSignature);
        }
        if r.at.abs_diff(now) > 300 {
            return Err(Failure::SignIn(SignInRefused::Replayed));
        }
        if signin::find(&self.state.signin, &account).is_none()
            || !signin::speaker_ok(&self.state.signin, &self.state.names, &account, &by)
        {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        self.permits(&self.state, &account, &by, signin::Power::Use)?;
        let names = &self.state.names;
        if !self.state.current_admin(&account) {
            return Err(Failure::Refused(log::Refused::NotAdmin));
        }
        // an invite stays listed in the log once used: open ones have no account
        let open: Vec<Value> = names
            .invited
            .iter()
            .filter(|k| log::account_of(&names.accounts, k).is_none())
            .map(|k| {
                let at = self.invite_index(k).and_then(|i| self.records.get(i as usize)).map(|r| r.at);
                // a member's guest invite: no address, and no admin asked
                let guest = log::guest_invite_of(&names.guest_invites, k).is_some();
                json!({ "key": hex::encode(k), "email": self.emails.get(k), "at": at, "guest": guest })
            })
            .collect();
        Ok(Reply::json(json!(open)))
    }

    // whoever knows the name may clear it: a joined device clears its request
    // and answer at once rather than leave them 15 minutes
    fn mailbox_delete(&mut self, id: &str) -> Reply {
        let mut r = Reply::json(json!({ "ok": true }));
        if self.mailbox.remove(id).is_some() {
            r.writes.delete.push(format!("j:{id}"));
        }
        r
    }

    fn mailbox_get(&self, id: &str, now: u64) -> Reply {
        match self.mailbox.get(id) {
            Some(m) if now < m.at.saturating_add(MAILBOX_SECS) => Reply {
                status: 200,
                body: m.body.clone(),
                writes: Writes::default(),
                events: Vec::new(),
                page: None,
                need: Vec::new(),
                list: None,
                retry_after: None,
},
            _ => Reply::error(404, "nothing there"),
        }
    }

    // The OPAQUE server setup, made once at the first password request and
    // stored with that request's writes whatever its outcome (`handle` adds
    // them to every reply), so memory and storage never hold two setups.
    fn ensure_setup<R: RngCore + CryptoRng>(&mut self, rng: &mut R) -> Writes {
        let mut w = Writes::default();
        if self.opaque.is_none() {
            let s = password::new_setup(rng);
            w.put.insert("s:opaque".into(), B64.encode(&s));
            self.opaque = Some(s);
        }
        w
    }

    fn setup(&self) -> Result<Vec<u8>, Failure> {
        self.opaque.clone().ok_or(Failure::Corrupt(u64::MAX))
    }

    // A guess spent, or refused while the account's password is locked: every
    // OPRF evaluation counts, registering included
    fn spend_guess(&mut self, account: &Key, now: u64, w: &mut Writes) -> Result<Guesses, Box<Reply>> {
        let g = self.guesses.get(account).copied().unwrap_or_else(|| guess::fresh(account));
        if !guess::may_guess(&g, now) {
            return Err(Box::new(Reply::error(
                429,
                &format!("too many tries: the password is locked until {}", g.locked_until),
            )));
        }
        let g = guess::guessed(&g, now);
        w.put.insert(
            format!("g:{}", hex::encode(account)),
            serde_json::to_string(&GuessJson {
                spent: g.spent,
                locked_until: g.locked_until,
            })
            .unwrap_or_default(),
        );
        self.guesses.insert(*account, g);
        Ok(g)
    }

    // POST /v1/password/register {account, request, by, seq, signature}:
    // signed by the account's root or one of its ways, its sequence above the
    // last, and a guess spent. The OPRF is evaluated under a fresh random
    // credential id, never the one logins use: it becomes the login's only
    // when a signed add-way commits the upload made with it, so registering
    // can never be used to test passwords against the live key.
    fn password_register<R: RngCore + CryptoRng>(&mut self, rng: &mut R, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let v: Value = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(v["account"].as_str().unwrap_or_default()).map_err(Failure::Malformed)?;
        let by = hex32(v["by"].as_str().unwrap_or_default()).map_err(Failure::Malformed)?;
        let seq = v["seq"].as_u64().ok_or(Failure::Malformed(Malformed::Json))?;
        let req = b64(v["request"].as_str().unwrap_or_default())?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(v["signature"].as_str().unwrap_or_default(), &mut sig)
            .map_err(|_| Failure::Malformed(Malformed::Signature))?;
        if !crate::wire::ed_ok(&by, &crate::wire::register_bytes(&self.owner, &account, &by, seq, &req), &sig) {
            return Err(Failure::BadSignature);
        }
        if signin::find(&self.state.signin, &account).is_none()
            || !signin::speaker_ok(&self.state.signin, &self.state.names, &account, &by)
        {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        // registering a password grants a way
        self.permits(&self.state, &account, &by, signin::Power::Grant)?;
        if seq <= self.reg_seq.get(&account).copied().unwrap_or(0) {
            return Err(Failure::SignIn(SignInRefused::Replayed));
        }
        let mut cid = vec![0u8; 32];
        rng.fill_bytes(&mut cid);
        let answer = password::register_answer(&self.setup()?, &req, &cid)
            .map_err(|_| Failure::Malformed(Malformed::Json))?;
        let mut w = Writes::default();
        if let Err(r) = self.spend_guess(&account, now, &mut w) {
            return Ok(*r);
        }
        w.put.insert(format!("r:{}", hex::encode(account)), seq.to_string());
        w.put.insert(format!("c:{}", hex::encode(account)), hex::encode(&cid));
        self.reg_seq.insert(account, seq);
        self.pending_cid.insert(account, cid.clone());
        Ok(Reply {
            writes: w,
            ..Reply::json(json!({ "response": B64.encode(answer), "cid": hex::encode(cid) }))
})
    }

    // POST /v1/password/login {name, request}: one guess, counted now
    fn password_login<R: RngCore + CryptoRng>(&mut self, rng: &mut R, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let v: Value = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let name = v["name"].as_str().unwrap_or_default();
        let req = b64(v["request"].as_str().unwrap_or_default())?;
        let Some(account) = self.state.member_named(name) else {
            return Ok(Reply::error(404, "no such account"));
        };
        // the login's credential id is the registered one; an account with
        // no password gets an answer under its key, which opens nothing
        // a password whose removal is asked or held answers as no password
        // does: the login opens nothing, and says nothing about why
        let stopped = signin::find(&self.state.signin, &account).is_some_and(|i| {
            self.state.signin.accounts[i].ways.iter().filter(|x| x.kind == PASSWORD).any(|x| {
                self.permits(&self.state, &account, &x.key, signin::Power::SignIn).is_err()
            })
        });
        let (cid, file) = match self.passwords.get(&account) {
            Some((cid, file)) if !stopped => (cid.clone(), Some(file.clone())),
            _ => (account.to_vec(), None),
        };
        // everything that can fail first; memory changes after
        let (state, answer) = password::login_answer(rng, &self.setup()?, file.as_deref(), &req, &cid)
            .map_err(|_| Failure::Malformed(Malformed::Json))?;
        let mut w = Writes::default();
        let g = match self.spend_guess(&account, now, &mut w) {
            Ok(g) => g,
            Err(r) => return Ok(*r),
        };
        let mut id = [0u8; 16];
        rng.fill_bytes(&mut id);
        let id = hex::encode(id);
        self.logins.retain(|_, l| now < l.at.saturating_add(LOGIN_SECS));
        self.logins.insert(id.clone(), Login { account, state, at: now });
        Ok(Reply {
            writes: w,
            ..Reply::json(json!({
                "id": id,
                "account": hex::encode(account),
                "response": B64.encode(answer),
                "left": guess::FREE_GUESSES.saturating_sub(g.spent),
            }))
})
    }

    // POST /v1/password/finish {id, finalization}: a right password starts the count again
    fn password_finish(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let v: Value = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let id = v["id"].as_str().unwrap_or_default();
        let fin = b64(v["finalization"].as_str().unwrap_or_default())?;
        let Some(login) = self.logins.remove(id) else {
            return Ok(Reply::error(404, "that login is over: start again"));
        };
        if now >= login.at.saturating_add(LOGIN_SECS) {
            return Ok(Reply::error(404, "that login is over: start again"));
        }
        if password::login_check(&login.state, &fin).is_err() {
            return Ok(Reply::error(403, "wrong password"));
        }
        // a password whose removal is asked or held opens nothing meanwhile
        if let Some(i) = signin::find(&self.state.signin, &login.account) {
            let w = &self.state.signin.accounts[i];
            let stopped = w.ways.iter().filter(|x| x.kind == PASSWORD).any(|x| {
                self.permits(&self.state, &login.account, &x.key, signin::Power::SignIn).is_err()
            });
            if stopped {
                return Ok(Reply::error(403, "this password's removal waits: it opens nothing until then"));
            }
        }
        self.guesses.insert(login.account, guess::fresh(&login.account));
        let mut reply = Reply::json(json!({ "ok": true }));
        reply.writes.delete.push(format!("g:{}", hex::encode(login.account)));
        Ok(reply)
    }

    pub fn set_contacts(&mut self, open: bool) {
        self.contacts_open = open;
    }

    pub fn set_root_ask(&mut self, open: bool) {
        self.root_ask = open;
    }

    pub fn set_tmdb(&mut self, token: Option<String>) {
        self.tmdb = token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    }

    // POST /v1/tmdb {account, by, at, signature}: the TMDB read token, to one
    // of a member's ways, now. The device asks TMDB itself, so no Worker or
    // box learns a title
    fn tmdb(&self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            account: String,
            by: String,
            at: u64,
            signature: String,
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&r.account).map_err(Failure::Malformed)?;
        let by = hex32(&r.by).map_err(Failure::Malformed)?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        if !crate::wire::ed_ok(&by, &crate::wire::tmdb_bytes(&self.owner, &account, &by, r.at), &sig) {
            return Err(Failure::BadSignature);
        }
        if r.at.abs_diff(now) > 300 {
            return Err(Failure::SignIn(SignInRefused::Replayed));
        }
        if signin::find(&self.state.signin, &account).is_none()
            || !log::is_member(&self.state.names, &account)
            || !signin::speaker_ok(&self.state.signin, &self.state.names, &account, &by)
        {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        self.permits(&self.state, &account, &by, signin::Power::Use)?;
        Ok(match &self.tmdb {
            Some(t) => Reply::json(json!({ "token": t })),
            None => Reply::error(404, "no TMDB token is set"),
        })
    }

    // one event handed over; any before it stay until handed over too
    pub fn ack_one(&mut self, n: u64) -> Writes {
        let mut w = Writes::default();
        if self.outbox.remove(&n).is_some() {
            w.delete.push(event_key(n));
        }
        w
    }


    /// `handle`, for a request from `source` (the Worker's CF-Connecting-IP):
    /// password logins are counted per account and per source first
    #[allow(clippy::too_many_arguments)]
    pub fn handle_from<R: RngCore + CryptoRng>(
        &mut self,
        source: Option<&str>,
        method: &str,
        path: &str,
        query: Option<&str>,
        body: &[u8],
        now: u64,
        rng: &mut R,
    ) -> Reply {
        if method == "POST" && path == "/v1/password/login" {
            let name = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v["name"].as_str().map(str::to_string))
                .unwrap_or_default();
            // only an account the log holds is counted: the count is bounded
            // by the log, and no such account is answered as before
            if self.state.member_named(&name).is_some() && !self.limits.sign_in(&name, source, now) {
                return Reply::error(429, "too many sign-in tries: wait a while and try again");
            }
        }
        // guest sign-ups are paced in batch(), by this source (limits.rs)
        self.source = source.map(str::to_string);
        let r = self.handle(method, path, query, body, now, rng);
        self.source = None;
        r
    }

    // The answer to one request. Closed accounts whose time is up are not
    // expired here: the object calls `expire_due` first and stores its
    // writes on their own, so an answer asked again (a cold read, `need`)
    // never drops them
    #[allow(clippy::too_many_arguments)]
    pub fn handle<R: RngCore + CryptoRng>(
        &mut self,
        method: &str,
        path: &str,
        query: Option<&str>,
        body: &[u8],
        now: u64,
        rng: &mut R,
    ) -> Reply {
        let Some(rest) = path.strip_prefix("/v1/") else {
            return Reply::error(404, "not found");
        };
        // blind tokens (allowance.rs): allowance and stamps
        if let Some(r) = self.tokens_route(method, rest, query, body, now, rng) {
            return r;
        }
        let post = method == "POST";
        let got = |r: Result<Reply, Failure>| r.unwrap_or_else(Reply::failure);
        match rest {
            "info" if method == "GET" => Reply::json(json!({
                "owner": hex::encode(self.owner),
                // the Worker's time: a device dates its access changes no later
                "now": now,
                "count": self.len(),
                // how many kinds of shared things this service takes
                "kinds": commonty_accounts_core::access::SERVICES,
                // whether it takes the steps of a recovery contact
                "contacts": self.contacts_open,
                "head": hex::encode(self.head),
            })),
            "log" if method == "GET" => {
                let mut from = 0;
                let mut limit = PAGE;
                for pair in query.unwrap_or("").split('&') {
                    match pair.split_once('=') {
                        Some(("from", v)) => from = v.parse().unwrap_or(0),
                        Some(("limit", v)) => limit = v.parse().unwrap_or(PAGE).min(PAGE),
                        _ => {}
                    }
                }
                Reply::json(self.page(from, limit))
            }
            "removed" if method == "GET" => self.removed_table(),
            "roots" if method == "GET" => self.roots_table(),
            "policies" if method == "GET" => self.policies_table(now),
            "batch" if post => got(self.batch(body, now)),
            "hold" if post => got(self.hold(body, now)),
            "is-this-you" if method == "GET" => self.hold_page(query, now),
            "is-this-you" if post => self.hold_removal(body, now),
            "password/register" if post => {
                let made = self.ensure_setup(rng);
                with_writes(got(self.password_register(rng, body, now)), made)
            }
            "password/login" if post => {
                let made = self.ensure_setup(rng);
                with_writes(got(self.password_login(rng, body, now)), made)
            }
            "email" if post => got(self.email(body, now)),
            "invites" if post => got(self.invites(body, now)),
            "tmdb" if post => got(self.tmdb(body, now)),
            "contacts/part" if post => got(self.contact_parts.put(&self.state, body, now)),
            "contacts/part/take" if post => got(self.contact_parts.take(&self.state, body, now)),
            "password/finish" if post => got(self.password_finish(body, now)),
            "mail-key" if post => got(self.set_mail_key(body)),
            "git/number" if post => self.git_number(body, now),
            "ordered" if post => self.order_list(body, now),
            "ordered/read" if post => self.read_list(body, now),
            "git/visibility" if post => self.git_visibility(body, now),
            "guests" if post => self.guests_step(body, now),
            "guests/read" if post => self.guests_read(body, now),
            "git/visibility/read" if post => self.git_visibility_read(body, now),
            "git/visibility/migrated" if post => self.git_visibility_migrated(body, now),
            "access" if post && crate::orgs::ROUTES => {
                if let Some(r) = self.record_needed(body) {
                    return r;
                }
                let holds = self.held();
                got(self.access.post(&self.owner, &self.state, &holds, &self.records, body, now))
            }
            "access/mine" if post && crate::orgs::ROUTES => got(self.access.mine(&self.owner, &self.state, &self.held(), body, now)),
            "access/read" if post && crate::orgs::ROUTES => {
                if let Some(r) = self.record_needed(body) {
                    return r;
                }
                match self.access.read(&self.owner, &self.state, &self.held(), body, now) {
                    Ok(reply) => self.kinds_known(reply, body, now),
                    Err(e) => got(Err(e)),
                }
            }
            _ => {
                if let Some(r) = rest.strip_prefix("content/").filter(|_| post && crate::orgs::ROUTES) {
                    if let Some(r) = self.record_needed(body) {
                        return r;
                    }
                    let holds = self.held();
                    return self.content.handle(&self.owner, &self.state, &holds, &self.access, &self.mls, self.records.len() as u64, r, body, now);
                }
                // the key ring's routes stay off until the app uses it
                if let Some(r) = rest.strip_prefix("mls/").filter(|_| crate::mls::ROUTES) {
                    if let Some(r) = self.record_needed(body) {
                        return r;
                    }
                    let holds = self.held();
                    return self.mls.handle(&self.owner, &self.state, &holds, &self.access, self.records.len() as u64, method, r, query, body, now);
                }

                if let Some(id) = rest.strip_prefix("git/number/") {
                    if method != "GET" {
                        return Reply::error(405, "method not allowed");
                    }
                    return self.git_last(id);
                }
                if let Some(account) = rest.strip_prefix("mail-key/") {
                    if method != "GET" {
                        return Reply::error(405, "method not allowed");
                    }
                    return match hex32(account).ok().and_then(|k| self.mail_key(&k)) {
                        Some(m) => Reply::json(json!(m)),
                        None => Reply::error(404, "no mail key"),
                    };
                }
                if let Some(id) = rest.strip_prefix("mailbox/") {
                    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
                        return Reply::error(400, "a mailbox name is 32 hex digits");
                    }
                    return match method {
                        "PUT" => self.mailbox_put(id, body, now),
                        "GET" => self.mailbox_get(id, now),
                        "DELETE" => self.mailbox_delete(id),
                        _ => Reply::error(405, "method not allowed"),
                    };
                }
                match Kind::from_path(rest) {
                    // one record: a batch of one
                    Some(_) if post => {
                        let one = match serde_json::from_slice::<Value>(body) {
                            Ok(v) if v["action"].as_str() == Some(rest) => {
                                json!({ "entries": [v] }).to_string()
                            }
                            _ => return Reply::error(400, "malformed: Action"),
                        };
                        let mut r = got(self.batch(one.as_bytes(), now));
                        if r.status == 200 {
                            // the record itself, as before batches
                            if let Ok(v) = serde_json::from_str::<Value>(&r.body) {
                                r.body = v["entries"][0].to_string();
                            }
                        }
                        r
                    }
                    Some(_) => Reply::error(405, "method not allowed"),
                    None => Reply::error(404, "not found"),
                }
            }
        }
    }
}

fn with_writes(mut r: Reply, w: Writes) -> Reply {
    r.writes.put.extend(w.put);
    r.writes.delete.extend(w.delete);
    r.writes.delete_prefix.extend(w.delete_prefix);
    r
}

// the request's kind from its path, for tests and the glue
pub fn kind_of(path: &str) -> Option<Kind> {
    Kind::from_path(path.strip_prefix("/v1/")?)
}

#[cfg(test)]
mod closing_tests {
    use super::*;
    use crate::closing::{Closing, Status, CLOSE_SECONDS};

    // a closed account whose expiry the rules refuse (never expected) is set
    // aside, so the alarm does not ring for it again and again
    #[test]
    fn an_expiry_the_rules_refuse_is_not_asked_again() {
        let mut s = Service::new([6; 32], vec![]);
        s.state.closing.push(Closing { account: [9; 32], revision: 1, status: Status::Closed { since: 10, index: 0 } });
        assert_eq!(s.next_expiry_at(), Some(10 + CLOSE_SECONDS));
        let w = s.expire_due(10 + CLOSE_SECONDS);
        assert!(w.put.is_empty() && w.delete.is_empty());
        assert_eq!(s.next_expiry_at(), None, "the alarm is not set for it");
        assert!(s.expire_due(20 + CLOSE_SECONDS).put.is_empty());
        assert!(s.records.is_empty());
    }
}
