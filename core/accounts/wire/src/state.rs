// The users Worker's logic, without Cloudflare (docs/design/accounts.md,
// Names and Signing in). `handle` answers one request and says what the
// Durable Object must store: the object stores it before answering, and
// drops its state if storing fails, so storage and memory never part.
//
// What it keeps: the log (names and sign-in records, signed, hash-chained,
// append-only), and beside it, never in the log: name holds (30 minutes),
// password files and guess counts, the join mailbox new devices use, each
// account's outside email address (private) and the outbox of emails to send.

use commonty_accounts_core::policy::{self, Purpose};
use crate::wire::{
    chain, signed_bytes, to_entry, verify, Act, Kind, Malformed,
    Record,
};
use commonty_accounts_core::hold::HoldRefused;
use commonty_accounts_core::log::{self, holder, new_names, Action, Key, Names, Refused};
use commonty_accounts_core::signin::{self, new_sign_in, SignIn, SignInRefused};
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
                signin::apply(&mut self.signin, &self.names, st).map_err(Failure::SignIn)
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
        if e.change == Change::Expire {
            if !removed {
                self.names.removed.push(e.account);
            }
            signin::drop_ways(&mut self.signin, &e.account);
        }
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
            Act::SignIn(st) => {
                signin::apply_at(&mut self.signin, &self.names, st, index).map_err(Failure::SignIn)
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

pub fn way_name(kind: u8) -> &'static str {
    match kind {
        signin::DEVICE => "device",
        signin::SECURITY_KEY => "security key",
        signin::PASSKEY => "passkey",
        _ => "password",
    }
}
