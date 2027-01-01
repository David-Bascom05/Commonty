//! Signing in and looking after the account's ways in, on this device
//! (docs/design/accounts.md, Signing in and Losing things). Each way in is a
//! key pair: a device's is in its key store; a security key's, a passkey's
//! or a password's is made from what that way gives back, only while it is
//! used. Each speaks for the account at the users service and opens its
//! files at the boxes; revoking one cuts it off at both.
mod add;
pub use add::Offering;
use crate::device::{now, Again, Device};
use crate::devkey::HeldKey;
use crate::signin::{self, owner_key, read_bound, write_bound, Bound, Mailbox, Speak, Users};
use commonty_accounts::codes::{invite_key, parse_invite_code};
use commonty_accounts::ways::{salt, way_secret};
use commonty_accounts::{strength, Speaker};
use commonty_accounts_core::log::{contains_key, Key};
use commonty_accounts_core::signin::{
    self as rules, Way, DEVICE, PASSKEY, PASSWORD, SECURITY_KEY,
};
use commonty_accounts_worker::service::{way_name, State};
use commonty_accounts_worker::wire::way_bytes;
use commonty_app_authn::{Authenticator, LEGACY_RP_ID, RP_ID};
use commonty_app_core::commands::{
    AccountView, Admin, Holding, Joining, Manage, Member, OpenInvite, RemovalView, SignIn, Step, WayView,
};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{
    join_with_way_at,
    Access, Client,
};
use commonty_storage::keys::{DeviceKey, FileDeviceKey, KeySigner, Keys};
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use commonty_app_core::lock::Why;
use zeroize::Zeroizing;

/// a replaced recovery key's users-service step, kept until the service takes it
// said to a sign-in that an unlock gave up
const AS_IT_WAS: &str = "This device was unlocked with its PIN meanwhile, so everything on it stays as it was. If Devices in Settings has a second entry for it, remove the new one";
const ROOT_STEP: &str = "root-step.json";

// the users log does not list this device
const HALF: &str = "this device is not in the account: sign in again";

// how long a saved users step is sent again before it is dropped
const ROOT_STEP_DAYS: u64 = 1;

// Tests stop a replacement after one of its steps, as a crash would; per
// test thread, so tests running side by side never stop each other
#[cfg(test)]
thread_local! {
    pub static CRASH_AT: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

fn checkpoint(at: &'static str) -> Result<(), String> {
    #[cfg(test)]
    if CRASH_AT.with(|c| c.get()) == Some(at) {
        return Err(format!("stopped after {at} (test)"));
    }
    let _ = at;
    Ok(())
}

/// A sign-in on its way to the disk. account.json says so first, so that a
/// device whose app is closed in the middle knows it is half signed in; one
/// that ended before it stored anything leaves the device as new
struct Half<'a>(&'a Device);

impl Drop for Half<'_> {
    fn drop(&mut self) {
        let d = self.0;
        let again = d.again.load(std::sync::atomic::Ordering::SeqCst);
        if !again && !d.set_up() && d.bound().is_some_and(|b| b.joining) && std::fs::remove_file(d.dir.join(signin::BOUND)).is_ok() {
            *d.bound_kept.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

/// A sign-in step under way, in memory only
pub enum Pending {
    None,
    /// a name held with the invite's key
    Hold {
        secret: Zeroizing<[u8; 16]>,
        name: String,
        until: u64,
        // the recovery key shown, and the groups of it to type back: kept until
        // the account is made with it, so an error never loses it
        root: Option<Box<(Keys, Vec<u8>)>>,
        // a guest's link, not a member's invite: its key is the link's
        guest: bool,
    },
    Joining(Box<add::Waiting>),

}

/// the users log as this device checked it, kept so a restart never takes
/// a shorter or other history (docs/design/accounts.md, Names)
pub const USERS_LOG_FILE: &str = "users-log.jsonl";

const USERS_PENDING: &str = "users-pending.json";

// asking the users service again after an unlock it did not answer: soon, then
// half as often each time (each try is a request: cloudflare-budget.md)
const ASK_AGAIN_FIRST: Duration = Duration::from_secs(2);
const ASK_AGAIN_MOST: Duration = Duration::from_secs(5 * 60);

/// How long signing in waits for the services, all its calls together: past
/// this the person is told, and tries again (accounts.md, No answer)
pub(crate) const SIGN_IN_WAIT: Duration = Duration::from_secs(15);
pub(crate) const NO_ANSWER: &str = "Commonty's servers cannot be reached. Check your connection, then try again.";

type Steps = Vec<commonty_accounts_worker::wire::Signed>;

fn read_pending_steps(dir: &Path) -> Result<Steps, String> {
    let steps = commonty_storage::kept::read_twice(&dir.join(USERS_PENDING), |b| serde_json::from_slice::<Steps>(b).ok());
    steps.map(Option::unwrap_or_default).map_err(|e| format!("what waits for the users service cannot be read: {e}"))
}

fn write_pending_steps(dir: &Path, all: &[commonty_accounts_worker::wire::Signed]) -> Result<(), String> {
    let bytes = serde_json::to_vec(all).map_err(|e| e.to_string())?;
    commonty_storage::kept::write_twice(&dir.join(USERS_PENDING), &bytes).map_err(|e| e.to_string())
}

// The users log as boxes hold it: the first box that answers, its pages read
// to the head it holds
struct BoxesLog(Vec<Arc<RemoteStore>>);

impl commonty_accounts::users::LogCopy for BoxesLog {
    fn log_after(&self, from: u64) -> Option<(Vec<commonty_accounts_worker::wire::Record>, commonty_accounts_worker::wire::SignedHead)> {
        for b in &self.0 {
            let mut out = Vec::new();
            let mut head = None;
            let ok = loop {
                let Ok(body) = b.users_log(from + out.len() as u64) else { break false };
                let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else { break false };
                let Ok(page) = serde_json::from_value::<Vec<commonty_accounts_worker::wire::Record>>(v["entries"].clone()) else { break false };
                let Ok(h) = serde_json::from_value::<commonty_accounts_worker::wire::SignedHead>(v["signed"].clone()) else { break false };
                let got = page.len();
                out.extend(page);
                let done = got == 0 || from + out.len() as u64 >= h.count;
                head = Some(h);
                if done || out.len() > 200_000 {
                    break true;
                }
            };
            if let (true, Some(h)) = (ok, head) {
                return Some((out, h));
            }
        }
        None
    }
}

fn pin(p: &Option<Zeroizing<String>>) -> Option<&str> {
    p.as_ref().map(|p| p.as_str()).filter(|p| !p.is_empty())
}

fn hex_key(s: &str) -> Result<Key, String> {
    commonty_accounts::users::hex32(s)
}

/// a box the device was told of: over the network when its name is a
/// network address, else a folder (tests, boxes in a folder)
fn reach(b: &BoxRec, access: &Access) -> Option<Arc<dyn PieceStore>> {
    reach_at(&b.path, access.signer.clone(), access.owner)
}

/// The same, for `signer` in the space of `owner` (none: the box's own)
pub(crate) fn reach_at(path: &str, signer: Arc<dyn KeySigner>, owner: Option<Key>) -> Option<Arc<dyn PieceStore>> {
    if let Some((key, routes)) = parse_spec(path) {
        let remote: Arc<dyn PieceStore> = Arc::new(RemoteStore::new(key, signer, routes));
        return Some(match owner {
            Some(owner) => Arc::new(Scoped::new(remote, &owner)),
            None => remote,
        });
    }
    DirStore::open(Path::new(path))
        .ok()
        .map(|d| Arc::new(d) as Arc<dyn PieceStore>)
}

impl Device {
    /// The time, in seconds since 1970, once the users service has just told
    /// it and this device's clock says the same (as near as a box asks of a
    /// request). None without an answer, or with a clock that is off: what may
    /// not go wrong by a wrong clock waits then. Asks over the network
    pub fn confirmed_now(&self) -> Option<u64> {
        self.told_now().filter(|t| t.1).map(|t| t.0)
    }

    /// The time as the users service, and nobody else, has just told it, and whether this device's clock says the same. With a
    /// clock that is off it dates what is made now; nothing is deleted by it. Asks over the network
    pub fn told_now(&self) -> Option<(u64, bool)> {
        let theirs = self.users().ok()?.info().ok()?["now"].as_u64()?;
        Some((theirs, commonty_storage_net::remote::clock_off().is_none() && theirs.abs_diff(now()) <= commonty_storage_net::server::SKEW))
    }

    pub fn users(&self) -> Result<Arc<Users>, String> {
        let mut slot = self.users.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(u) = slot.as_ref() {
            return Ok(u.clone());
        }
        let owner = owner_key(&self.cfg)?;
        let u = Arc::new(
            Users::new(Box::new(self.cfg.transport.clone()), owner, self.cfg.admins.clone())
                .kept_at(self.dir.join(USERS_LOG_FILE))?,
        );
        u.set_names_key(self.cfg.names_key);
        *slot = Some(u.clone());
        Ok(u)
    }

    /// Honest-client preflight, in addition to the independently fresh remote
    /// content gates. Local pre-account stores have no fleet membership policy.
    pub fn require_account_purpose(&self, purpose: commonty_accounts_core::policy::Purpose) -> Result<(), String> {
        if self.bound().is_none() { return Ok(()); }
        let account = self.account_key()?;
        if !self.fresh_state()?.access(&account, purpose, now()) {
            return Err("this account is export-only; uploads and new work are disabled".into());
        }
        Ok(())
    }

    /// Download everything is the closed account's alone (accounts.md,
    /// Closing an account): the device asked for again first, then the
    /// checked log must say closed and not yet expired
    pub fn may_export_all(&self, pin: &Option<Zeroizing<String>>) -> Result<(), String> {
        self.ask_again(pin)?;
        self.require_closed()
    }

    pub fn require_closed(&self) -> Result<(), String> {
        use commonty_accounts_worker::closing::Status;
        let account = self.account_key()?;
        match self.fresh_state()?.closed(&account) {
            Status::Closed { .. } => Ok(()),
            Status::Expired { .. } => Err("this account is erased: nothing in it can be downloaded".into()),
            Status::Open => Err("downloading everything is for a closed account".into()),
        }
    }

    /// the users log, fetched and checked, kept for what status shows
    pub fn fresh_state(&self) -> Result<State, String> {
        let st = self.users()?.state()?;
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(st.clone());
        Ok(st)
    }

    pub fn bound(&self) -> Option<Bound> {
        // account.json is written only through keep_bound: read once, then
        // from memory, its absence too (a device not yet signed in read the
        // disk on every status: 20 to 104 ms on a busy Windows runner)
        self.bound_kept.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| read_bound(&self.dir)).clone()
    }

    fn keep_bound(&self, b: &Bound) -> Result<(), String> {
        // a device set up again stays bound as it was until it is signed in
        if b.joining && self.again.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        write_bound(&self.dir, b)?;
        *self.bound_kept.lock().unwrap_or_else(|e| e.into_inner()) = Some(Some(b.clone()));
        Ok(())
    }

    /// The ways in this device offers to sign in with, besides approval
    pub fn ways(&self) -> Vec<String> {
        let mut w = vec!["recovery".to_string(), "password".to_string()];
        if self.security.as_ref().is_some_and(|a| a.available()) {
            w.push("securityKey".into());
        }
        if *self.passkey_ok.get_or_init(|| self.passkey.as_ref().is_some_and(|a| a.available())) {
            w.push("nativePasskey".into());
        }
        w
    }

    pub fn pending_view(&self) -> (Option<Holding>, Option<Joining>) {
        match &*self.pending.lock().unwrap_or_else(|e| e.into_inner()) {
            Pending::Hold { name, until, guest, .. } if *until > now() => (
                Some(Holding {
                    name: name.clone(),
                    until: *until,
                    guest: *guest,
                }),
                None,
            ),
            Pending::Joining(w) => (None, Some(w.view())),
            _ => (None, self.kept_join()),
        }
    }

    /// This device's account as the fleet's config declares it, if it is
    /// declared (accounts.md, Declared accounts): it owns no box and keeps
    /// no more than its declared storage
    pub(crate) fn declared(&self) -> Option<commonty_accounts_worker::declared::Declared> {
        let account = self.bound()?.key()?;
        let st = self.last_known()?;
        if st.declared.declared_ever(&account) && st.declared.of(&account).is_none() {
            // ended: nothing more, as a removed account
            return None;
        }
        st.declared.of(&account).cloned()
    }

    /// The users log as last checked: this run's, else the one kept on this
    /// device (offline is a normal state: a question that failed or has not
    /// been answered yet never reads as \"there is none\"). For showing;
    /// what decides something asks `fresh_state`
    fn last_known(&self) -> Option<State> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        seen.or_else(|| self.users().ok().map(|u| u.display_state().0))
    }

    /// The account as the checked log last showed it, for the window
    pub fn account_view(&self) -> Option<AccountView> {
        let b = self.bound().filter(|b| !b.joining)?;
        let account = b.key()?;
        let st = self.last_known();
        let told = st.as_ref().and_then(|st| Some((st, rules::find(&st.signin, &account)?)));
        let Some((st, i)) = told else {
            // a removed account is none; one the log here does not tell of
            // (it is damaged, or cannot be read now) is still this device's
            let removed = st.is_some_and(|st| commonty_accounts_core::log::is_removed(&st.names, &account));
            return (!removed).then(|| self.account_by_itself(b));
        };
        let me = self
            .with_client(|c| Ok(c.device_key().public()))
            .ok();
        let names = self
            .with_client(|c| {
                Ok(c.account()
                    .devices()
                    .iter()
                    .map(|m| (m.sign, m.name.clone()))
                    .collect::<Vec<_>>())
            })
            .unwrap_or_default();
        let ways = st.signin.accounts[i]
            .ways
            .iter()
            .map(|w| WayView {
                key: hex::encode(w.key),
                kind: way_name(w.kind).to_string(),
                name: names
                    .iter()
                    .find(|(k, _)| *k == w.key)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| way_name(w.kind).to_string()),
                this_device: Some(w.key) == me,
                vouched: st.signin.accounts[i].vouched.contains(&w.key),
            })
            .collect();
        let recovery_unfinished = self.recovery_unfinished(st, &account);
        Some(AccountView {
            username: st.username(&account).unwrap_or(b.username),
            recovery_unfinished,
            recovery_used_elsewhere: self.with_client(|c| Ok(c.stripped)).unwrap_or(false),
            removals: st.signin.accounts[i]
                .pending
                .iter()
                .map(|p| {
                    let name_of = |k: &Key| {
                        names.iter().find(|(n, _)| n == k).map(|(_, n)| n.clone()).or_else(|| {
                            st.signin.accounts[i].ways.iter().find(|w| w.key == *k).map(|w| way_name(w.kind).to_string())
                        })
                    };
                    RemovalView {
                        key: hex::encode(p.key),
                        name: name_of(&p.key).unwrap_or_else(|| "device".into()),
                        by: if Some(p.by) == me {
                            "this device".into()
                        } else if p.by == st.signin.accounts[i].root {
                            "recovery key".into()
                        } else if p.contestable {
                            "unapproved".into()
                        } else {
                            name_of(&p.by).unwrap_or_else(|| "device".into())
                        },
                        asker: if Some(p.by) == me {
                            "me"
                        } else if p.by == st.signin.accounts[i].root {
                            "root"
                        } else if p.contestable {
                            "unapproved"
                        } else {
                            "device"
                        }
                        .into(),
                        by_me: Some(p.by) == me,
                        until: p.since.saturating_add(p.wait),
                        contestable: p.contestable,
                        disputed: p.disputed,
                    }
                })
                .collect(),
            ways,
            reminder: rules::reminder(&st.signin, &account),
            vouched: me.is_some_and(|k| st.signin.accounts[i].vouched.contains(&k)),
            device_changes_left: self
                .with_client(|c| Ok(commonty_storage::account::DEVICE_RUN.saturating_sub(c.account().device_run()) as u64))
                .unwrap_or(commonty_storage::account::DEVICE_RUN as u64),
            checkpoint_due: self.with_client(|c| Ok(c.account().checkpoint_due())).unwrap_or(false),
            old_boxes: self.with_client(|c| Ok(c.old_boxes())).unwrap_or_default(),
            admin: st.current_admin(&account),
            kind: st.declared_kind(&account).map(String::from),
            recovery_check_due: self.recovery_check_due(now()),
            recovery_test: self.recovery_test(),
            root_ask: st.signin.accounts[i].root_ask.map(|r| commonty_app_core::commands::RootAskView {
                by: names.iter().find(|(k, _)| *k == r.by).map(|(_, n)| n.clone()).unwrap_or_else(|| "a device".into()),
                by_me: Some(r.by) == me,
                until: r.since.saturating_add(rules::WAIT),
            }),
            closed: {
                use commonty_accounts_worker::closing::Status;
                let c = st.closed(&account);
                match c {
                    Status::Open => None,
                    Status::Closed { since, .. } | Status::Expired { since, .. } => Some(commonty_app_core::commands::ClosedView {
                        since,
                        until: c.until().unwrap_or(since),
                        expired: matches!(c, Status::Expired { .. }),
                    }),
                }
            },
        })
    }

    // The account as this device and its storage know it, with no users log
    // to go by: what only the log tells is left out, and asks for nothing
    fn account_by_itself(&self, b: Bound) -> AccountView {
        let ways = self.with_client(|c| {
            let me = c.device_key().public();
            Ok(c.account()
                .devices()
                .iter()
                .map(|m| WayView { key: hex::encode(m.sign), kind: "device".into(), name: m.name.clone(), this_device: m.sign == me, vouched: false })
                .collect())
        });
        AccountView {
            username: b.username,
            ways: ways.unwrap_or_default(),
            reminder: false,
            admin: false,
            recovery_unfinished: false,
            recovery_used_elsewhere: self.with_client(|c| Ok(c.stripped)).unwrap_or(false),
            removals: Vec::new(),
            vouched: false,
            device_changes_left: self
                .with_client(|c| Ok(commonty_storage::account::DEVICE_RUN.saturating_sub(c.account().device_run()) as u64))
                .unwrap_or(commonty_storage::account::DEVICE_RUN as u64),
            checkpoint_due: false,
            old_boxes: Vec::new(),
            recovery_check_due: false,
            recovery_test: self.recovery_test(),
            root_ask: None,
            closed: None,
            kind: None,
        }
    }

    /// What an admin does for the fleet: the members as the checked log
    /// lists them, an invite mailed by the users service, a new admin
    pub fn admin(&self, a: &Admin) -> Result<serde_json::Value, String> {
        let b = self
            .bound()
            .filter(|b| !b.joining)
            .ok_or("this device is not signed in to an account")?;
        let account = b.key().ok_or("account.json is damaged")?;
        let users = self.users()?;
        let st = self.fresh_state()?;
        if !st.current_admin(&account) {
            return Err("only admins do this".into());
        }
        let me: Arc<dyn DeviceKey> = self.with_client(|c| Ok(c.device_key()))?;
        match a {
            Admin::Members => {
                // the removed keep their names in the log but are no members
                let members: Vec<Member> = st
                    .names
                    .accounts
                    .iter()
                    .filter(|m| commonty_accounts_core::log::is_member(&st.names, &m.key))
                    .map(|m| Member {
                        key: hex::encode(m.key),
                        name: String::from_utf8_lossy(m.name.bytes()).into_owned(),
                        admin: m.admin,
                        owner: m.key == st.names.owner,
                        proposed: contains_key(&st.names.proposed, &m.key),
                        me: m.key == account,
                        export_deadline: match commonty_accounts_core::policy::current(&st.policies, &m.key).status {
                            commonty_accounts_core::policy::Status::Export { deadline, .. } => Some(deadline), _ => None,
                        },
                        purged: matches!(commonty_accounts_core::policy::current(&st.policies, &m.key).status, commonty_accounts_core::policy::Status::Purged { .. }),
                        kind: st.declared_kind(&m.key).map(String::from),
                    })
                    .collect();
                Ok(serde_json::json!(members))
            }
            Admin::Invite { email } => {
                let email = email.trim();
                if email.is_empty() || email.len() > 254 || !email.contains('@') || email.chars().any(char::is_whitespace) {
                    return Err("that is not an email address".into());
                }
                let secret = commonty_accounts::codes::new_secret()?;
                let code = commonty_accounts::codes::invite_code(&secret);
                let invitee = Speaker::public(&invite_key(&secret));
                users.invite(&account, &Speak(me.as_ref()), &invitee, Some(email), Some(code.as_str()))?;
                Ok(serde_json::json!({ "ok": true }))
            }
            Admin::Invites => {
                let open = users.open_invites(&account, &Speak(me.as_ref()), now())?;
                let list: Vec<OpenInvite> = open
                    .into_iter()
                    .map(|i| OpenInvite { key: hex::encode(i.key), email: i.email, sent: i.at })
                    .collect();
                Ok(serde_json::json!(list))
            }
            Admin::CancelInvite { key } => {
                users.cancel_invite(&account, &Speak(me.as_ref()), &hex_key(key)?)?;
                Ok(serde_json::json!({ "ok": true }))
            }
            Admin::MakeMember { key } => {
                users.make_member(&account, &Speak(me.as_ref()), &hex_key(key)?)?;
                let _ = self.fresh_state();
                Ok(serde_json::json!({ "ok": true }))
            }
            Admin::RemoveDeclared { key } => {
                let target = hex_key(key)?;
                if st.declared.of(&target).is_none() {
                    return Err("only a declared account is removed this way".into());
                }
                users.remove_member(&account, &Speak(me.as_ref()), &target)?;
                let _ = self.fresh_state();
                Ok(serde_json::json!({ "ok": true }))
            }
            Admin::Remove { key } => {
                self.ban_account(&hex_key(key)?)?;
                let _ = self.fresh_state();
                Ok(serde_json::json!({ "ok": true }))
            }
            Admin::ExtendExport { key, deadline } => {
                self.with_client(|c| users.extend_export(&account, &Speak(c.device_key().as_ref()), &hex_key(key)?, *deadline))?;
                let _ = self.fresh_state(); Ok(serde_json::json!({ "ok": true }))
            }
            Admin::MakeAdmin { key } => {
                let target = hex_key(key)?;
                let now_admin = users.make_admin(&account, &Speak(me.as_ref()), &target)?;
                let _ = self.fresh_state();
                Ok(serde_json::json!({ "admin": now_admin }))
            }
        }
    }

    /// The recovery key replaced (accounts.md, Losing things): the users
    /// service first, which takes one rotation of the old root, so a second
    /// device replacing it at the same time stops there and the boxes never
    /// split between two new keys. The step is saved before it is sent, and
    /// sent at every unlock and sync until taken. Then the hand-over at the
    /// boxes, and the storage Worker told. Done only when every box, the
    /// Worker and the users service hold it; otherwise `pending` says what is
    /// left, and Finish (both keys again) completes it.
    fn hand_over_both(&self, users: &Users, account: &Key, old: &Keys, new: &Keys) -> Result<Step, String> {
        let me: Arc<dyn DeviceKey> = self.with_client(|c| Ok(c.device_key()))?;
        let st = self.fresh_state()?;
        let i = rules::find(&st.signin, account).ok_or("that account has no ways in yet")?;
        let users_root = st.signin.accounts[i].root;
        if users_root == old.owner() {
            // this device witnesses it, at the users service as at the boxes:
            // a witness both take, the boxes' chain at the old key and a box
            // reached, or nothing starts
            self.witness_ok_at_users(account, &me.public())?;
            self.with_client_mut(|c| c.hand_over_ready(old).map_err(|e| e.to_string()))?;
            let step = users.rotate_root_signed(account, &Speak(old.signer()), &Speak(new.signer()), &Speak(me.as_ref()))?;
            let saved = serde_json::to_vec(&step).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(&self.dir, ROOT_STEP, &saved, None).map_err(|e| e.to_string())?;
            checkpoint("saved")?;
            self.send_root_step().map_err(|e| {
                // a held witness ended the step: nothing is kept to send
                if e.contains("on hold") {
                    e
                } else {
                    format!("The new recovery key is saved on this device and goes to the users service at the next sync, within a day: keep it ({e}).")
                }
            })?;
            checkpoint("sent")?;
        } else if users_root != new.owner() {
            return Err("the users service holds another recovery key: another device replaced it first".into());
        }
        // the boxes: if none takes it, the users service holds the new key and
        // Finish (both keys) hands over at the boxes again. Re-sealing runs at
        // the syncs (the client marks it, so a crash resumes it)
        let mut dropped = vec![];
        if self.with_client(|c| Ok(c.account().root() == old.owner())) == Ok(true) {
            dropped = self
                .with_client_mut(|c| c.hand_over(old, new, true).map(|r| r.dropped).map_err(|e| e.to_string()))
                .map_err(|e| format!("The new key is in force for signing in, not yet on the boxes ({e}). Finish from Settings when a box can be reached."))?;
        } else if self.with_client(|c| Ok(c.account().root() == new.owner())) != Ok(true) {
            return Err("the boxes hold another recovery key".into());
        }
        checkpoint("handed")?;
        let _ = self.with_client(|c| {
            self.publish_mail_key(c);
            Ok(())
        });
        let worker = self.tell_worker();
        checkpoint("worker")?;
        let mut step = self.replacing_left(worker, Ok(()))?;
        if !dropped.is_empty() {
            // devices only a recovery key listed get nothing new: approve them again
            let note = format!("Approve again from this device: {} (added with a recovery key alone).", dropped.join(", "));
            step.pending = Some(match step.pending {
                Some(p) => format!("{p} {note}"),
                None => note,
            });
        }
        Ok(step)
    }


    /// A lost recovery key's replacement this device asked, after the wait:
    /// the users service first (its step saved and sent as a rotation's), then
    /// the hand-over at the boxes, signed by this device, which they take as
    /// their read of the users log now holds the new key
    fn finish_ask(&self, users: &Users, account: &Key, me: &dyn DeviceKey, new: &Keys) -> Result<Step, String> {
        let st = self.fresh_state()?;
        let i = rules::find(&st.signin, account).ok_or("that account has no ways in yet")?;
        if st.signin.accounts[i].root != new.owner() {
            let step = users.rotate_root_by_device(account, &Speak(me), &Speak(new.signer()))?;
            let saved = serde_json::to_vec(&step).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(&self.dir, ROOT_STEP, &saved, None).map_err(|e| e.to_string())?;
            self.send_root_step()?;
        }
        if self.with_client(|c| Ok(c.account().root() != new.owner())) == Ok(true) {
            self.with_client_mut(|c| c.hand_over_by_device(new, true).map(|_| ()).map_err(|e| e.to_string()))
                .map_err(|e| format!("The new key is in force for signing in, not yet on the boxes ({e}). Finish again when a box can be reached."))?;
        }
        let _ = self.with_client(|c| {
            self.publish_mail_key(c);
            Ok(())
        });
        self.recovery_checked();
        let worker = self.tell_worker();
        self.replacing_left(worker, Ok(()))
    }

    /// The users service takes this device as a rotation's witness: listed,
    /// and vouched for (or nothing is)
    fn witness_ok_at_users(&self, account: &Key, me: &Key) -> Result<(), String> {
        let st = self.fresh_state()?;
        let i = rules::find(&st.signin, account).ok_or("this account is not at the users service")?;
        let w = &st.signin.accounts[i];
        if !rules::listed(&w.ways, me) || !(w.vouched.is_empty() || w.vouched.contains(me)) {
            return Err("the users service does not take this device as a witness (it was added with a recovery key alone): replace the key from a device another device approved".into());
        }
        if rules::may(w, &[], me, rules::Power::Witness).is_err() {
            return Err("a removal of this device is waiting: decide it with the recovery key first (Settings, Removals waiting)".into());
        }
        Ok(())
    }

    /// What is left of a hand-over: boxes that do not hold it yet, the
    /// storage Worker, the users service. Done when nothing is
    fn replacing_left(&self, worker: Result<(), String>, told: Result<(), String>) -> Result<Step, String> {
        let boxes = self.with_client(|c| Ok(c.account_pending().len()))?;
        let mut left = vec![];
        if boxes > 0 {
            left.push(format!("{boxes} box(es) take it at their next sync"));
        }
        if let Err(e) = worker {
            left.push(format!("the storage service has not taken it yet ({e})"));
        }
        if let Err(e) = told {
            left.push(format!("the users service has not taken it yet ({e})"));
        }
        Ok(Step {
            done: left.is_empty(),
            pending: (!left.is_empty()).then(|| format!("Not finished: {}. Until then the recovery key works on none of those; your devices still do.", left.join("; "))),
            ..Step::default()
        })
    }

    /// The storage Workers told of the account as it is now, and their answer
    /// awaited; fine when this account reaches no box through one
    fn tell_worker(&self) -> Result<(), String> {
        let all = self.with_client(|c| Ok(self.net.to_tell(c, true)))?;
        self.net.tell_them(all, crate::net::TELL_WITHIN).1
    }

    /// The account's devices are others now: the Workers told before the
    /// window says so, as the relay passes on what this account's devices ask
    /// and nobody else. One that does not answer soon is told by the sender
    /// (send.rs)
    fn devices_changed(&self) {
        if let Ok(all) = self.with_client(|c| Ok(self.net.to_tell(c, true))) {
            let _ = self.net.tell_them(all, std::time::Duration::from_secs(10));
        }
    }

    /// A hand-over the boxes hold and the users service does not, with no
    /// saved step to finish it (its sequence number was taken meanwhile, or
    /// the step was lost): both keys typed again, a new step signed and sent
    fn finish_recovery(&self, users: &Users, account: &Key, old: &Keys, new: &Keys) -> Result<Step, String> {
        // whatever stopped where: the same steps, each skipped once done
        self.hand_over_both(users, account, old, new)
    }

    /// A recovery key replaced at the boxes, told to the users service: the
    /// step signed then, sent until taken, only once the account on this
    /// device has the hand-over to the step's new root. Ok when nothing
    /// waits to be sent
    pub fn send_root_step(&self) -> Result<(), String> {
        let path = self.dir.join(ROOT_STEP);
        let kept = commonty_storage::kept::read(&path).map_err(|e| format!("the replacement of the recovery key cannot be read now: {e}"))?;
        let Some(bytes) = kept else { return Ok(()) };
        // a step not taken within a day is dropped: nothing changed, and a
        // replacement the owner may have given up on never lands later
        let age = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map_or(0, |d| d.as_secs());
        if age > ROOT_STEP_DAYS * 86_400 {
            let _ = std::fs::remove_file(&path);
            return Err("the saved replacement was not taken within a day: start again".into());
        }
        let read = serde_json::from_slice::<commonty_accounts_worker::wire::Signed>(&bytes).ok();
        let read = read.and_then(|s| Some((hex_key(s.root.as_deref()?).ok()?, s)));
        let Some((new, step)) = read else {
            // the boxes have the new key already: the owner has to know
            commonty_storage::kept::set_aside(&path, &bytes).and_then(|_| std::fs::remove_file(&path)).map_err(|e| e.to_string())?;
            return Err("the replacement of your recovery key was damaged on this device before the users service had it: replace the key again".into());
        };
        // taken already (a stop after sending, before this file went)
        let account = self.bound().and_then(|b| b.key());
        if let (Some(account), Ok(st)) = (account, self.fresh_state()) {
            if let Some(i) = rules::find(&st.signin, &account) {
                if st.signin.accounts[i].root == new {
                    let _ = std::fs::remove_file(&path);
                    return Ok(());
                }
            }
        }
        match self.users().and_then(|u| u.send_signed(&step)) {
            Ok(()) => {
                let _ = std::fs::remove_file(&path);
                let _ = self.fresh_state();
                Ok(())
            }
            Err(e) => {
                // the root it hands over from is no longer the users service's
                // (another rotation took it): it never applies, so it goes; any
                // other failure is tried again at the next sync, within the day
                let by = hex_key(&step.signer).ok();
                let account = self.bound().and_then(|b| b.key());
                if let (Some(by), Some(account), Ok(st)) = (by, account, self.fresh_state()) {
                    if rules::find(&st.signin, &account).is_some_and(|i| st.signin.accounts[i].root != by) {
                        let _ = std::fs::remove_file(&path);
                    }
                }
                // the witness's own removal is on hold: nothing to retry until
                // the recovery key decides it, so the step goes
                if e.contains("Held") {
                    let _ = std::fs::remove_file(&path);
                    return Err("a removal of this device is on hold: decide it with the recovery key first (Settings, Removals waiting), then replace the key again".into());
                }
                eprintln!("the new recovery key waits for the users service: {e}");
                Err(e)
            }
        }
    }

    /// Whether this device's account and the users service disagree on the
    /// root: a replacement not finished
    pub fn recovery_unfinished(&self, st: &State, account: &Key) -> bool {
        let Some(i) = rules::find(&st.signin, account) else {
            return false;
        };
        let root = st.signin.accounts[i].root;
        // a saved step left over: a stop before any box took the new key
        // leaves the old one in force everywhere, and Finish starts it again
        self.dir.join(ROOT_STEP).exists()
            || self.with_client(|c| Ok(c.account().root() != root)).unwrap_or(false)
    }

    /// After an unlock: still one of the account's ways at the users
    /// service (a revoke there locks it too), and a sign-in recorded at most
    /// once a day. Not reaching the service is not an error
    pub fn check_standing(&self, key: &dyn KeySigner) -> Result<(), String> {
        self.judge_standing(key).map(|_| ())
    }

    /// `check_standing`, and whether this device was judged at all: false
    /// when there was no log to judge it by
    fn judge_standing(&self, key: &dyn KeySigner) -> Result<bool, String> {
        let b = self.bound().filter(|b| !b.joining);
        if b.as_ref().is_some_and(|b| b.key().is_none()) {
            return Ok(true);
        }
        let st = match self.fresh_state() {
            Ok(st) => st,
            Err(e) => {
                eprintln!("the users service: {e}");
                return Ok(false);
            }
        };
        let b = match b {
            Some(b) => Some(b),
            None => {
                // what would list this device may still wait here
                self.send_users_pending();
                let st = self.fresh_state().unwrap_or_else(|_| st.clone());
                self.finish_signing_in(&st, &key.public())?
            }
        };
        let Some(account) = b.and_then(|b| b.key()) else {
            return Ok(true);
        };
        if commonty_accounts_core::log::is_removed(&st.names, &account) {
            self.left();
            return Err("this account was removed from the fleet".into());
        }
        // removed: listed no more. A removal still waiting leaves it in, warned
        // (status.account.removals), speaking for nothing at the users service
        if let Some(i) = rules::find(&st.signin, &account) {
            if !rules::listed(&st.signin.accounts[i].ways, &key.public()) {
                self.left();
                return Err("this device was removed from the account".into());
            }
        }
        let _ = self.send_root_step();
        self.send_users_pending();
        // a removal of a vouched way the root or an unvouched way asked: this
        // device, vouched, contests it (docs/design/accounts.md, Losing things)
        self.contest_asked(&st, &account, &Speak(key));
        if let Ok(u) = self.users() {
            if let Err(e) = u.heartbeat_if_due(&account, &Speak(key), now()) {
                eprintln!("signed in today, not recorded: {e}");
            }
        }
        Ok(true)
    }

    /// A sign-in the app was closed in the middle of: its storage is here and
    /// account.json does not say whose device this is. The checked users log
    /// says it, by the storage's owner and this device's key; the chain here
    /// alone never does. None while that storage is no account's yet (a
    /// sign-up that goes on with Create)
    fn finish_signing_in(&self, st: &State, me: &Key) -> Result<Option<Bound>, String> {
        let none = || if self.bound().is_some() { Err(HALF.to_string()) } else { Ok(None) };
        let here = std::fs::read(self.storage_dir().join("account")).ok().and_then(|b| commonty_storage::account::Account::decode(&b).ok());
        let Some(here) = here.filter(|a| a.valid()) else { return none() };
        let Some(w) = st.signin.accounts.iter().find(|w| w.storage == here.owner) else { return none() };
        let named = st.names.accounts.iter().find(|a| a.key == w.account).ok_or(HALF)?;
        if !rules::listed(&w.ways, me) || here.member(me).is_none() {
            return Err(HALF.into());
        }
        // kept with the join: another account's storage is never taken for it
        if self.bound().is_some_and(|b| b.key().is_some_and(|k| k != w.account)) {
            return Err(HALF.into());
        }
        let b = Bound {
            username: String::from_utf8_lossy(named.name.bytes()).into_owned(),
            account: hex::encode(w.account),
            joining: false,
            guest: commonty_accounts_core::log::is_guest(&st.names, &w.account),
        };
        self.keep_bound(&b)?;
        Ok(Some(b))
    }

    /// How many reads the users service has answered: taken before an
    /// unlock, for `confirm_standing`
    pub fn users_answered(&self) -> u64 {
        self.users().map(|u| u.answered()).unwrap_or(0)
    }

    /// Behind an unlock: this device asked about again, after a wait that
    /// doubles, until the users service has answered since `before` or this
    /// sitting ends. Another read's answer is not one about this device: it
    /// is judged here before the asking ends. A device then found removed
    /// locks. True once it answered, when the window is to read the account
    /// again. Still unanswered after the first wait, the services are asked
    /// at once and `offline` is told what changed, apart from the loop that
    /// syncs
    pub fn confirm_standing(&self, before: u64, pause: &dyn Fn(Duration), offline: &dyn Fn(bool)) -> bool {
        let Some(sitting) = self.session() else {
            return false;
        };
        let mut wait = ASK_AGAIN_FIRST;
        loop {
            pause(wait);
            if self.session() != Some(sitting) {
                return false;
            }
            if wait == ASK_AGAIN_FIRST && self.users_answered() <= before {
                if let Some(down) = self.check_online() {
                    offline(down);
                }
            }
            if let Ok(key) = self.with_client(|c| Ok(c.device_key())) {
                let judged = match self.judge_standing(key.as_ref()) {
                    Ok(judged) => judged,
                    Err(e) => {
                        eprintln!("{e}");
                        self.lock(Why::Asked);
                        return false;
                    }
                };
                if judged && self.users_answered() > before {
                    self.content_allowed_again();
                    return true;
                }
            }
            wait = (wait * 2).min(ASK_AGAIN_MOST);
        }
    }

    /// A removal of a vouched way asked by the recovery key or an unvouched
    /// way: this device, vouched, cancels it (at every unlock and sync; the
    /// wait is `rules::WAIT`, accounts.md, Losing things)
    fn contest_asked(&self, st: &State, account: &Key, me: &dyn Speaker) {
        if let Some(i) = rules::find(&st.signin, account) {
            let w = &st.signin.accounts[i];
            if w.pending.iter().any(|p| p.contestable) && w.vouched.contains(&me.public()) {
                if let Ok(u) = self.users() {
                    match raced(|| u.contest(account, me)) {
                        Ok(()) => eprintln!("a removal of one of this account's devices was asked without one of them: cancelled"),
                        Err(e) => eprintln!("could not contest a removal: {e}"),
                    }
                }
            }
        }
    }

    /// After a sync: contest any removal asked
    pub fn contest_after_sync(&self) {
        let Some(account) = self.bound().filter(|b| !b.joining).and_then(|b| b.key()) else {
            return;
        };
        let Ok(me) = self.with_client(|c| Ok(c.device_key())) else {
            return;
        };
        if let Ok(st) = self.fresh_state() {
            self.contest_asked(&st, &account, &Speak(me.as_ref()));
        }
    }

    // asked again before every sensitive action: the PIN where the store
    // wants one, the system's own check of the person where it does not
    fn device_key(&self, p: &Option<Zeroizing<String>>) -> Result<HeldKey, String> {
        self.store
            .presence("Commonty: confirm it is you")
            .map_err(|e| format!("not confirmed: {e}"))?;
        if self.again.load(std::sync::atomic::Ordering::SeqCst) {
            return HeldKey::made(self.store.as_ref(), crate::again::key_name(&self.dir).map_err(|e| e.to_string())?, pin(p));
        }
        HeldKey::load(self.store.as_ref(), pin(p))
    }

    /// this device's public key, kept beside account.json: what a device set
    /// up again asks to remove
    pub fn keep_device_public(&self, key: &Key) {
        let path = self.dir.join(crate::device::DEVICE_PUBLIC);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(hex::encode(key).as_str()) {
            let _ = commonty_storage::boxes::atomic_write(&self.dir, crate::device::DEVICE_PUBLIC, hex::encode(key).as_bytes(), None);
        }
    }

    /// Forgot the PIN, or the TPM was cleared (accounts.md, Losing things):
    /// the same account signed in another way (a password, passkey, security
    /// key, another device's approval or the recovery key), with nothing of
    /// the old install touched until that succeeds. A new device key under
    /// the new PIN and new storage are made beside the old ones; signed in,
    /// they take the old ones' place, what was saved while locked comes
    /// along. The device's old entry stays in Devices, for the person to
    /// remove. Nothing here resets or wipes the device without a sign-in
    /// An unlock as before gives it up, and everything stays as it was
    fn sign_in_again(&self, way: &SignIn) -> Result<Step, String> {
        use std::sync::atomic::Ordering;
        let b = self.bound().ok_or("this device is already signed in")?;
        let name = match way {
            SignIn::Join { name, .. }
            | SignIn::Recovery { name, .. }
            | SignIn::SecurityKey { name, .. }
            | SignIn::NativePasskey { name, .. }
            | SignIn::Password { name, .. } => Some(name),
            SignIn::Poll { .. } | SignIn::Add { .. } | SignIn::Stop | SignIn::ScreenLock => None,
            _ => return Err("this device is already signed in".into()),
        };
        if let Some(n) = name {
            if !n.trim().eq_ignore_ascii_case(&b.username) {
                return Err(format!("this device is {}'s: sign in as {} to set it up again", b.username, b.username));
            }
        }
        let (pin_typed, poll) = match way {
            SignIn::Join { pin, .. }
            | SignIn::Recovery { pin, .. }
            | SignIn::SecurityKey { pin, .. }
            | SignIn::NativePasskey { pin, .. }
            | SignIn::Password { pin, .. } => (pin.clone(), false),
            SignIn::Add { pin, .. } => (pin.clone(), false),
            SignIn::Poll { pin } => (pin.clone(), true),
            SignIn::Stop | SignIn::ScreenLock => (None, true),
            _ => (None, false),
        };
        // stopping waits for nothing
        let up = (!matches!(way, SignIn::Stop | SignIn::ScreenLock)).then(|| self.setting_up.lock().unwrap_or_else(|e| e.into_inner()));
        {
            let mut inner = self.inner();
            if inner.lock.is_unlocked() {
                return Err("this device is unlocked: change its PIN in Settings".into());
            }
            if !poll {
                self.again.store(true, Ordering::SeqCst);
                inner.again = Again::Tried;
            } else if !self.again.load(Ordering::SeqCst) || inner.again == Again::GivenUp {
                return Err("this device is not joining".into());
            }
        }
        if !poll {
            // a new try starts clean: the storage an earlier one made is not used
            crate::again::begin(&self.dir).map_err(|e| e.to_string())?;
            HeldKey::make(self.store.as_ref(), crate::again::key_name(&self.dir).map_err(|e| e.to_string())?, pin(&pin_typed))?;
        }
        let step = match way {
            SignIn::Join { name, pin } => self.join(name, pin),
            SignIn::Add { code, pin } => self.add(code.as_deref(), None, pin),
            SignIn::Poll { pin } => self.poll(pin),
            SignIn::Stop => self.stop_joining(),
            // answered before any of this
            SignIn::ScreenLock => Ok(Step::default()),
            SignIn::Recovery { name, key, pin } => self.recover(name, key, pin),
            SignIn::SecurityKey { name, pin, key_pin } => {
                let a = self.security.as_ref().ok_or("no security key here")?;
                self.through_key(a.as_ref(), SECURITY_KEY, name, pin, key_pin.as_ref().map(|p| p.as_str()))
            }
            SignIn::NativePasskey { name, pin } => {
                let a = self.passkey.as_ref().ok_or("this system runs no passkeys for the app")?;
                self.through_key(a.as_ref(), PASSKEY, name, pin, None)
            }
            SignIn::Password { name, password, pin } => {
                let (_, secret, stretch) = self.users()?.password_login(name, password)?;
                let step = self.through_way(name, secret, pin)?;
                if stretch == commonty_accounts_worker::password::Stretch::Legacy {
                    if let Err(e) = self.renew_password(password) {
                        eprintln!("the password stays under the older settings: {e}");
                    }
                }
                Ok(step)
            }
            _ => Err("this device is already signed in".into()),
        };
        let step = match step {
            Ok(s) if s.done => s,
            other => {
                {
                    let mut inner = self.inner();
                    if up.is_some() && inner.again == Again::GivenUp {
                        // whoever unlocked it meanwhile goes on
                        self.again_ended(&mut inner);
                        return Err(other.err().unwrap_or_else(|| AS_IT_WAS.into()));
                    }
                    // approval still waited for: the new key and storage wait beside
                    if other.is_ok() {
                        return other;
                    }
                    // nothing of the old install changed; it unlocks as before (an
                    // approval waited for is asked again at the next poll)
                    if poll { inner.again = Again::Tried } else { self.again_ended(&mut inner) }
                }
                self.lock(commonty_app_core::lock::Why::Asked);
                return other;
            }
        };
        self.again_taken(&pin_typed, step, up)
    }

    /// The try to set this device up again is over
    pub(crate) fn again_ended(&self, inner: &mut crate::device::Inner) {
        inner.again = Again::No;
        self.again.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    // signed in on the new key and storage: they take the old ones' place.
    // `up`: `setting_up`, as the sign-in holds it
    pub(crate) fn again_taken(&self, p: &Option<Zeroizing<String>>, mut step: Step, up: Option<std::sync::MutexGuard<'_, ()>>) -> Result<Step, String> {
        {
            // from here on no unlock goes through until they have
            let mut inner = self.inner();
            if inner.again == Again::GivenUp {
                self.again_ended(&mut inner);
                return Err(AS_IT_WAS.into());
            }
            inner.again = Again::TakesOver;
        }
        let moved = self.take_over(p);
        self.inner().again = if self.again.load(std::sync::atomic::Ordering::SeqCst) { Again::Tried } else { Again::No };
        drop(up);
        let moved = moved?;
        self.unlock_now(pin(p), &|k| self.check_standing(k.as_ref()))?;
        // what an unlock does behind Home: the boxes reached, a sync
        self.after_unlock();
        if let Err(e) = moved {
            eprintln!("saves made while locked wait in {}: {e}", self.dir.join(crate::device::AGAIN).display());
            step.pending.get_or_insert_with(|| "Some files saved while locked are not in your storage yet. Commonty tries again when it starts.".into());
        }
        Ok(step)
    }

    // The new key and storage in the old ones' place. Inside: whether all that
    // was saved while locked came along
    fn take_over(&self, p: &Option<Zeroizing<String>>) -> Result<std::io::Result<()>, String> {
        use std::sync::atomic::Ordering;
        let name = crate::again::key_name(&self.dir).map_err(|e| e.to_string())?;
        // it opens, before anything changes
        HeldKey::made(self.store.as_ref(), name, pin(p))?;
        // the new storage's client goes; the device is opened again from
        // where it will live, under the new key
        self.lock(commonty_app_core::lock::Why::Asked);
        // from here on the next start goes on with it, wherever this stops
        let before = crate::again::taking(&self.dir, name).map_err(|e| e.to_string())?;
        if let Err(e) = crate::devkey::promote(self.store.as_ref(), &self.dir, name, pin(p)) {
            let _ = crate::again::not_taken(&self.dir, before);
            return Err(e);
        }
        self.again.store(false, Ordering::SeqCst);
        crate::again::place(&self.dir).map_err(|e| e.to_string())?;
        self.set_up_anew()?;
        // saved while locked, and the apps' saves still waiting (saves.rs):
        // sealed to the account, not the old key, so the new storage takes
        // them in at the unlock
        Ok(crate::again::carry(&self.dir))
    }

    // The new storage is in place under the new key: what the device kept as
    // the old one's goes. Done again at the next unlock when it was cut short
    fn set_up_anew(&self) -> Result<(), String> {
        self.left();
        if let Err(e) = crate::trust::begin_again(&self.dir) {
            eprintln!("what this device remembers of others was left as it is: {e}");
        }
        crate::again::taken(&self.dir).map_err(|e| e.to_string())
    }

    /// Before an unlock: a setting up again that the app's end cut short after
    /// its sign-in goes on, under the PIN it was made with
    pub(crate) fn go_on_again(&self, p: Option<&str>) -> Result<(), String> {
        let Some(name) = crate::again::taking_key(&self.dir).map_err(|e| e.to_string())? else { return Ok(()) };
        crate::devkey::promote(self.store.as_ref(), &self.dir, name, p)?;
        crate::again::place(&self.dir).map_err(|e| e.to_string())?;
        self.set_up_anew()?;
        if let Err(e) = crate::again::carry(&self.dir) {
            eprintln!("saves made while locked wait: {e}");
        }
        Ok(())
    }

    /// set up and unlocked with this client
    /// `transport`: the device's transport key, which an unlock starts the
    /// transport with; a sign-in starts it as an unlock does, so the feed
    /// and the private networks run from the first sitting
    fn signed_in(&self, client: Client, b: Bound, transport: Zeroizing<[u8; 32]>) -> Result<(), String> {
        self.keep_bound(&b)?;
        // set up again beside the old: only once the new takes its place (again_taken)
        if !self.again.load(std::sync::atomic::Ordering::SeqCst) {
            self.left();
        }
        let mut client = client;
        // the log fetched and checked now: the root this device stands on
        // before its first sync (a device's hand-over is followed only at it)
        let _ = self.fresh_state();
        client.root_anchor = self.root_anchor_seen();
        if !self.again.load(std::sync::atomic::Ordering::SeqCst) {
            self.keep_device_public(&client.device_key().public());
        }
        self.learn_boxes(&mut client);
        self.net.connect(&mut client);
        self.publish_mail_key(&client);
        let ticket = self.inner().lock.begin_unlock();
        let mut inner = self.inner();
        if inner.again == Again::GivenUp {
            return Err(AS_IT_WAS.into());
        }
        if !inner.lock.finish_unlock(ticket, now()) {
            return Err("locked again while signing in".into());
        }
        if inner.again == Again::Tried {
            inner.again = Again::TakesOver;
        }
        // a sync never holds the client long for uploads: the uploader
        // takes them (upload_loop), this only if a sync comes first
        client.flush_budget = Some(crate::device::FLUSH_BUDGET);
        client.keep_prefixes = crate::reads::KEPT.iter().map(|p| p.to_string()).collect();
        client.keep_always = crate::reads::ALWAYS.iter().map(|p| p.to_string()).collect();
        client.cached_apart = crate::plans::STORED_FIRST.iter().map(|p| p.to_string()).collect();
        self.views.changed(&client, inner.lock.epoch());
        inner.client = Some(client);
        inner.sync_ended(true);
        inner.heard = 0;
        let epoch = inner.lock.epoch();
        self.begin_sitting(epoch);
        drop(inner);
        // the sitting known at once: reads that never wait go by it
        let _ = self.session();
        // Photos' and Movies' (hooks.rs)
        crate::hooks::keep_keys(self);
        let _ = self.fresh_state();
        self.net.start_transport(&transport, &self.cfg.transport_relays, epoch);
        Ok(())
    }

    // The boxes' copy of the users log, read beside the Worker (and alone while
    // it is out of reach): what a device not in any account yet goes by, about
    // to recover or join (docs/design/accounts.md, Names: copies). Each box's
    // page is checked by Users as any copy is, up to the head the Worker signed.
    pub fn read_boxes_log(&self, signer: Arc<dyn KeySigner>) -> Result<State, String> {
        let access = Access { signer, owner: None, account: None };
        let boxes: Vec<Arc<RemoteStore>> = self
            .known_boxes_records(&access)
            .iter()
            .filter_map(|b| parse_spec(&b.path).map(|(key, routes)| Arc::new(RemoteStore::new(key, access.signer.clone(), routes))))
            .collect();
        if boxes.is_empty() {
            return Err("the users service cannot be reached, and no box is known".into());
        }
        let users = self.users()?;
        let st = commonty_accounts::budget::wait(move || users.read_copy(&BoxesLog(boxes)))
            .unwrap_or_else(|| Err("no box answered in time".into()))?;
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(st.clone());
        Ok(st)
    }

    // The join mailbox: the users Worker's, and the fleet's boxes while it is
    // out of reach, reached as `signer` (a device not in the account yet, or
    // the approving one)
    fn mailbox(&self, users: Arc<Users>, signer: Arc<dyn KeySigner>) -> crate::signin::FallbackMailbox {
        let access = Access { signer, owner: None, account: None };
        let boxes = self
            .known_boxes_records(&access)
            .iter()
            .filter_map(|b| parse_spec(&b.path).map(|(key, routes)| Arc::new(RemoteStore::new(key, access.signer.clone(), routes)) as Arc<dyn PieceStore>))
            .collect();
        crate::signin::FallbackMailbox { worker: Mailbox(users), boxes }
    }

    // The log for signing in: the Worker's, or with it out of reach the
    // boxes' copy, read as `signer` (a device not in any account yet)
    fn state_for_sign_in(&self, signer: Arc<dyn KeySigner>) -> Result<State, String> {
        match self.fresh_state() {
            Err(e) if e.contains("cannot be reached") => self.read_boxes_log(signer).map_err(|b| format!("{e}; {b}")),
            r => r,
        }
    }

    /// Users Worker steps signed while it was out of reach, sent at every
    /// unlock and sync until it takes them (or refuses them for good)
    fn queue_users_step(&self, s: commonty_accounts_worker::wire::Signed) -> Result<(), String> {
        let mut all = read_pending_steps(&self.dir)?;
        all.push(s);
        write_pending_steps(&self.dir, &all)
    }

    pub fn send_users_pending(&self) {
        let all = match read_pending_steps(&self.dir) {
            Ok(all) => all,
            Err(e) => return eprintln!("{e}"),
        };
        if all.is_empty() {
            return;
        }
        let Ok(users) = self.users() else { return };
        let left: Vec<_> = all
            .into_iter()
            .filter(|s| match users.send_signed(s) {
                Ok(()) => false,
                Err(e) if Users::unreachable(&e) => true,
                Err(e) => {
                    eprintln!("a users Worker step kept from while it was out of reach was refused: {e}");
                    false
                }
            })
            .collect();
        if let Err(e) = write_pending_steps(&self.dir, &left) {
            eprintln!("the users Worker steps still to send not kept: {e}");
        }
    }

    // the boxes a device signing in starts from, by record
    fn known_boxes_records(&self, access: &Access) -> Vec<BoxRec> {
        let mut all = self.cfg.boxes.clone();
        if let (Some(url), Some(key)) = (&self.cfg.storage_url, &self.cfg.storage_key) {
            let (url, key, signer) = (url.clone(), *key, access.signer.clone());
            // within the sign-in's limit, as every wait of it is
            let heard = commonty_accounts::budget::wait(move || crate::net::fleet_records(&url, &key, Some(signer)));
            match heard.unwrap_or_else(|| Err("no answer in time".into())) {
                Ok(fleet) => all.extend(fleet.into_iter().filter(|b| !self.cfg.boxes.iter().any(|c| c.place == b.place))),
                Err(e) => eprintln!("the fleet's boxes, not heard: {e}"),
            }
        }
        all
    }

    // the boxes a device signing in starts from: those it was built with
    // (tests) and the fleet's, as the storage Worker signed them
    fn known_boxes(&self, access: &Access) -> Vec<(BoxRec, Arc<dyn PieceStore>)> {
        let all = self.known_boxes_records(access);
        all.iter()
            .filter_map(|b| reach(b, access).map(|s| (b.clone(), s)))
            .collect()
    }

    /// The root the users log holds for this device's account, as the log
    /// was last fetched and checked (`fresh_state`); none while joining or
    /// unknown, and then a device's hand-over is not followed (client.rs,
    /// handed_over_ok)
    pub fn root_anchor_seen(&self) -> Option<Key> {
        let account = self.bound().filter(|b| !b.joining).and_then(|b| b.key())?;
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        rules::find(&seen.signin, &account).map(|i| seen.signin.accounts[i].root)
    }

    /// The fleet's boxes into this device's catalog (net.rs, Net::learn)
    pub fn learn_boxes(&self, c: &mut Client) {
        // the root the checked log holds for this account (as last read): the
        // device takes a chain from a checkpoint, or a device's hand-over, only
        // at it or its own chain's root (storage.md, Checkpoints)
        if let Some(root) = self.root_anchor_seen() {
            c.root_anchor = Some(root);
        }
        // the boxes it was built with (tests), as the fleet's would be
        for b in &self.cfg.boxes {
            if parse_spec(&b.path).is_some() {
                let _ = c.know_box(b.place, &b.path, &b.name);
            }
        }
        let n = self.net.learn(c, self.cfg.storage_url.as_deref(), self.cfg.storage_key.as_ref());
        if n > 0 {
            eprintln!("{n} of the fleet's boxes new to this device");
        }
    }

    pub fn sign_in(&self, way: &SignIn) -> Result<Step, String> {
        let total = Duration::from_millis(self.sign_in_wait.load(std::sync::atomic::Ordering::SeqCst));
        commonty_accounts::budget::within(total, total * 2 / 3, || self.sign_in_now(way)).map_err(|e| {
            if !e.contains("cannot be reached") {
                return e;
            }
            eprintln!("sign-in: {e}");
            NO_ANSWER.into()
        })
    }

    /// The tests' shorter wait for an answer
    pub fn set_sign_in_wait(&self, total: Duration) {
        self.sign_in_wait.store(total.as_millis() as u64, std::sync::atomic::Ordering::SeqCst);
    }

    fn sign_in_now(&self, way: &SignIn) -> Result<Step, String> {
        match way {
            SignIn::ScreenLock => {
                #[cfg(target_os = "android")]
                crate::android::lock_settings()?;
                return Ok(Step::default());
            }
            SignIn::Stop => {}
            // before anything is asked or spent: a code, an invite, a name
            _ => self.store.ready().map_err(|e| e.to_string())?,
        }
        // a sign-up that stopped after its keys were made goes on with Create
        if self.set_up() && !matches!(way, SignIn::Create { .. } | SignIn::Guest { .. }) {
            return self.sign_in_again(way);
        }
        match way {
            SignIn::Hold { invite, name } => self.hold(invite, name),
            SignIn::Prepare => self.prepare(),
            SignIn::Create { pin, check } => self.create(pin, check),
            SignIn::Guest { display, pin } => self.guest_create(display, pin),
            SignIn::Join { name, pin } => self.join(name, pin),
            SignIn::Add { code, pin } => self.add(code.as_deref(), None, pin),
            SignIn::Poll { pin } => self.poll(pin),
            SignIn::Stop => self.stop_joining(),
            SignIn::ScreenLock => Ok(Step::default()),
            SignIn::Recovery { name, key, pin } => self.recover(name, key, pin),
            SignIn::SecurityKey { name, pin, key_pin } => {
                let a = self.security.as_ref().ok_or("no security key here")?;
                self.through_key(a.as_ref(), SECURITY_KEY, name, pin, key_pin.as_ref().map(|p| p.as_str()))
            }
            SignIn::NativePasskey { name, pin } => {
                let a = self.passkey.as_ref().ok_or("this system runs no passkeys for the app")?;
                self.through_key(a.as_ref(), PASSKEY, name, pin, None)
            }
            SignIn::Password {
                name,
                password,
                pin,
            } => {
                let (_, secret, stretch) = self.users()?.password_login(name, password)?;
                let step = self.through_way(name, secret, pin)?;
                // registered under the older key stretching: again under the strong
                // settings, which makes it a new password way (password.rs)
                if stretch == commonty_accounts_worker::password::Stretch::Legacy {
                    if let Err(e) = self.renew_password(password) {
                        eprintln!("the password stays under the older settings: {e}");
                    }
                }
                Ok(step)
            }
        }
    }

    // sign-up, first: the invite's code and the name, held 30 minutes
    fn hold(&self, invite: &str, name: &str) -> Result<Step, String> {
        if commonty_accounts::codes::is_guest_link(invite) {
            return self.guest_hold(invite, name);
        }
        let secret = parse_invite_code(invite)?;
        let ik = invite_key(&secret);
        let users = self.users()?;
        let st = self.fresh_state()?;
        let ikp = Speaker::public(&ik);
        if !contains_key(&st.names.invited, &ikp)
            || commonty_accounts_core::log::account_of(&st.names.accounts, &ikp).is_some()
        {
            return Err("that invite is not open: it was used, or it is from another fleet".into());
        }
        let until = users.hold(&ik, name)?;
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Pending::Hold {
            secret,
            name: name.to_string(),
            until,
            root: None,
            guest: false,
        };
        Ok(Step {
            holding: Some(Holding {
                name: name.to_string(),
                until,
                guest: false,
            }),
            ..Step::default()
        })
    }

    // sign-up, then: the recovery key, made once for this hold and shown as
    // often as asked, with the groups to type back
    fn prepare(&self) -> Result<Step, String> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let Pending::Hold { until, root, guest: false, .. } = &mut *pending else {
            return Err("pick a username first: the hold ran out or was never made".into());
        };
        if *until <= now() {
            return Err("pick a username first: the hold ran out or was never made".into());
        }
        if root.is_none() {
            let keys = Keys::generate().map_err(|e| e.to_string())?;
            let groups = groups_of(&keys.recovery_key());
            *root = Some(Box::new((keys, pick_groups(groups)?)));
        }
        let (keys, check) = root.as_deref().expect("made above");
        Ok(Step {
            recovery: Some(Zeroizing::new(keys.recovery_key()).to_string()),
            check: Some(check.clone()),
            ..Step::default()
        })
    }

    // sign-up, last: the groups typed back, then the account with this device
    // and that recovery key. Nothing here drops the key: it stays in the hold
    // until the account is made and this device signed in, and a sign-up the
    // users service took already is not asked again
    fn create(&self, p: &Option<Zeroizing<String>>, typed: &str) -> Result<Step, String> {
        let (secret, name, root, check) = match &*self.pending.lock().unwrap_or_else(|e| e.into_inner()) {
            Pending::Hold {
                secret,
                name,
                until,
                root: Some(made),
                guest: false,
            } if *until > now() => (secret.clone(), name.clone(), made.0.clone(), made.1.clone()),
            Pending::Hold { root: None, .. } => return Err("show the recovery key first".into()),
            _ => return Err("pick a username first: the hold ran out or was never made".into()),
        };
        if !typed_back(&root.recovery_key(), &check, typed) {
            return Err("those groups are not the recovery key's: check the key you saved".into());
        }
        let ik = invite_key(&secret);
        let device = self.device_key(p)?;
        let transport = device.transport_secret();
        let users = self.users()?;
        let st = self.fresh_state()?;
        let account = match st.member_named(&name) {
            // made by an earlier try that stopped after the users service took it
            Some(a) if rules::find(&st.signin, &a).is_some_and(|i| st.signin.accounts[i].root == root.owner()) => a,
            _ => users.sign_up(&ik, &name, root.signer(), &Speak(&device), None)?,
        };
        checkpoint("signed-up")?;
        let dir = self.signin_dir();
        let device = Arc::new(device);
        // the keys made by an earlier try, with this root
        let earlier = if dir.join("account").exists() {
            Client::open_with(&dir, device.clone(), self.cfg.fleet()).ok().filter(|c| c.account().root() == root.owner())
        } else {
            None
        };
        let client = match earlier {
            Some(c) => c,
            None => Client::init_keys_with(&dir, &signin::device_name(), &root, device, self.cfg.fleet()).map_err(|e| e.to_string())?,
        };
        self.signed_in(
            client,
            Bound {
                username: name,
                account: hex::encode(account),
                joining: false,
                guest: false,
            },
            transport,
        )?;
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Pending::None;
        self.recovery_checked();
        Ok(Step {
            done: true,
            ..Step::default()
        })
    }

    // a guest's sign-up, first (docs/design/games.md, Guests): the link's
    // key holds the name, as a member's invite does; an account the device
    // has already takes the link with Games' Open instead
    fn guest_hold(&self, link: &str, name: &str) -> Result<Step, String> {
        let secret = commonty_accounts::codes::parse_guest_link(link)?;
        let lk = commonty_accounts::codes::guest_key(&secret);
        let lkp = Speaker::public(&lk);
        let st = self.fresh_state()?;
        let names = &st.names;
        match commonty_accounts_core::log::guest_invite_of(&names.guest_invites, &lkp) {
            None => return Err(crate::guest_words::LINK_GONE.into()),
            Some(i) if names.guest_invites[i].until <= names.now.max(now()) => return Err(crate::guest_words::LINK_OLD.into()),
            Some(_) if commonty_accounts_core::log::account_of(&names.accounts, &lkp).is_some() => return Err(crate::guest_words::LINK_GONE.into()),
            Some(_) => {}
        }
        let until = self.users()?.hold(&lk, name).map_err(crate::guest_words::plain)?;
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Pending::Hold { secret, name: name.to_string(), until, root: None, guest: true };
        Ok(Step { holding: Some(Holding { name: name.to_string(), until, guest: true }), ..Step::default() })
    }

    // a guest's sign-up, last: the name claimed with the link's key, which
    // becomes the account's, this device its one way in, under a root made
    // here and never shown (a guest has no recovery key: a lost device means
    // a new link), then the link taken for the server it names: the link
    // key's proof over the account. Nothing of the link is kept after
    fn guest_create(&self, display: &str, p: &Option<Zeroizing<String>>) -> Result<Step, String> {
        let display = display.trim();
        if !commonty_accounts_guests::valid_name(display) {
            return Err("a display name is 1 to 40 characters".into());
        }
        let (secret, name, root) = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            let Pending::Hold { secret, name, until, root, guest: true } = &mut *pending else {
                return Err("open the invite link again: the username's hold ran out".into());
            };
            if *until <= now() {
                return Err("open the invite link again: the username's hold ran out".into());
            }
            if root.is_none() {
                *root = Some(Box::new((Keys::generate().map_err(|e| e.to_string())?, vec![])));
            }
            (secret.clone(), name.clone(), root.as_ref().expect("made above").0.clone())
        };
        let lk = commonty_accounts::codes::guest_key(&secret);
        let device = self.device_key(p)?;
        let transport = device.transport_secret();
        let users = self.users()?;
        let st = self.fresh_state()?;
        let (account, again) = match st.account_named(&name) {
            Some(a) if rules::find(&st.signin, &a).is_some_and(|i| st.signin.accounts[i].root == root.owner()) => (a, true),
            _ => (users.sign_up(&lk, &name, root.signer(), &Speak(&device), None).map_err(crate::guest_words::plain)?, false),
        };
        checkpoint("signed-up")?;
        let proof = commonty_accounts_guests::prove(&commonty_accounts::codes::guest_seed(&secret), &account);
        let accept = commonty_accounts_worker::guestbook::Act::Accept {
            token: hex::encode(Speaker::public(&lk)),
            name: display.to_string(),
            proof: hex::encode(proof),
        };
        match users.guest_step(&account, &Speak(&device), &accept) {
            Ok(ledger) => {
                let _ = self.privnet_keeper();
                self.privnet.set_ledger(&ledger, false)
            }
            // taken by an earlier try whose answer was lost: the ledger comes from the box
            Err(e) if again && e.contains("NoInvite") => {}
            Err(e) => return Err(crate::guest_words::plain(e)),
        }
        let dir = self.signin_dir();
        let device = Arc::new(device);
        let earlier = if dir.join("account").exists() {
            Client::open_with(&dir, device.clone(), self.cfg.fleet()).ok().filter(|c| c.account().root() == root.owner())
        } else {
            None
        };
        let client = match earlier {
            Some(c) => c,
            None => Client::init_keys_with(&dir, &signin::device_name(), &root, device, self.cfg.fleet()).map_err(|e| e.to_string())?,
        };
        self.signed_in(client, Bound { username: name, account: hex::encode(account), joining: false, guest: true }, transport)?;
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Pending::None;
        Ok(Step { done: true, ..Step::default() })
    }

    // everything lost but the recovery key
    fn recover(&self, name: &str, key: &str, p: &Option<Zeroizing<String>>) -> Result<Step, String> {
        let root = Keys::from_recovery(key).map_err(|e| e.to_string())?;
        let users = self.users()?;
        let device = Arc::new(self.device_key(p)?);
        // the Worker's log, or the boxes' copy while it is out of reach: the
        // recovery goes through the boxes then, and the users Worker's step
        // waits on this device until it is back
        let st = self.state_for_sign_in(device.clone())?;
        let account = st.member_named(name).ok_or("there is no account by that name")?;
        let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
        // the root in force: a recovery key that was replaced is refused
        if st.signin.accounts[i].root != root.owner() {
            return Err("that recovery key is not this account's, or it was replaced".into());
        }
        let storage = st.signin.accounts[i].storage;
        let transport = device.transport_secret();
        let dir = self.signin_dir();
        self.keep_joining(name, Some(&account))?;
        let _half = Half(self);
        let mut client =
            Client::create_with_for(&dir, &signin::device_name(), root.clone(), device.clone(), storage, self.cfg.fleet())
                .map_err(|e| e.to_string())?;
        // each box kept by its own record (how it is reached), not as a
        // store in memory: the feed and the private networks follow boxes
        // by that record (net.rs, connect)
        for (b, s) in self.known_boxes(&client.access()) {
            client.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?;
            client.attach(b.place, &b.region, &b.home, &b.name, s);
        }
        self.net.connect(&mut client);
        self.net.locate(&mut client);
        // a closed or banned account only reads: the others' catalogs come in all the same
        client.set_reading_only(!st.access(&account, commonty_accounts_core::policy::Purpose::ContentWrite, now()));
        client.sync().map_err(|e| e.to_string())?;
        if client.account().member(&device.public()).is_none() {
            return Err("no box was reached: the files come back once one is".into());
        }
        let step = users.add_device_signed(&st, &account, root.signer(), &Speak(device.as_ref()));
        match users.send_signed(&step) {
            Ok(()) => {}
            Err(e) if Users::unreachable(&e) => self.queue_users_step(step)?,
            Err(e) => return Err(e),
        }
        self.recovery_checked();
        self.signed_in(
            client,
            Bound {
                username: name.to_string(),
                account: hex::encode(account),
                joining: false,
                guest: false,
            },
            transport,
        )?;
        Ok(Step {
            done: true,
            ..Step::default()
        })
    }

    // a security key, a passkey or a password on a new device: its key
    // pair opens the account and adds this device
    // a key or passkey at RP_ID; one made before the move to its own host is
    // found at LEGACY_RP_ID, signed in with once, made again at RP_ID and its
    // old way removed
    fn through_key(
        &self,
        a: &dyn Authenticator,
        kind: u8,
        name: &str,
        pin: &Option<Zeroizing<String>>,
        key_pin: Option<&str>,
    ) -> Result<Step, String> {
        let s = salt(&self.users()?.owner(), kind);
        let first = match a.unlock(&s, key_pin) {
            Ok(out) => return self.through_way(name, way_secret(kind, out.secret.as_ref()), pin),
            Err(e) => e,
        };
        let Ok(old) = a.unlock_at(LEGACY_RP_ID, &s, key_pin) else {
            return Err(first);
        };
        let secret = way_secret(kind, old.secret.as_ref());
        let old_way = FileDeviceKey::from_secret(*secret).public();
        let mut step = self.through_way(name, secret, pin)?;
        step.pending = Some(match self.remake(a, kind, &old_way, pin, key_pin) {
            Ok(()) => format!("Your key now belongs to {RP_ID}. The copy made for {LEGACY_RP_ID} stops working once its removal goes through."),
            Err(e) => format!("Signed in, but your key still belongs to {LEGACY_RP_ID}: remove it in Settings and add it again ({e})"),
        });
        Ok(step)
    }

    fn remake(
        &self,
        a: &dyn Authenticator,
        kind: u8,
        old: &Key,
        pin: &Option<Zeroizing<String>>,
        key_pin: Option<&str>,
    ) -> Result<(), String> {
        let b = self.bound().ok_or("not signed in")?;
        let account = b.key().ok_or("account.json is damaged")?;
        let users = self.users()?;
        let me: Arc<dyn DeviceKey> = self.with_client(|c| Ok(c.device_key()))?;
        self.boxes_first()?;
        let out = a.enroll(&account, &b.username, &salt(&users.owner(), kind), key_pin)?;
        self.add_way(&users, &account, me.as_ref(), kind, way_secret(kind, out.secret.as_ref()), None)?;
        self.manage(&Manage::Revoke {
            key: hex::encode(old),
            pin: pin.clone(),
        })
        .map(|_| ())
    }

    fn through_way(
        &self,
        name: &str,
        secret: Zeroizing<[u8; 32]>,
        p: &Option<Zeroizing<String>>,
    ) -> Result<Step, String> {
        let way = Arc::new(FileDeviceKey::from_secret(*secret));
        let users = self.users()?;
        let st = self.fresh_state()?;
        let account = st.member_named(name).ok_or("there is no account by that name")?;
        let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
        if !rules::listed(&st.signin.accounts[i].ways, &way.public()) {
            return Err("that is not one of this account's ways in".into());
        }
        // the account's name at the boxes: its first root, whatever root is in force
        let root = st.signin.accounts[i].storage;
        let device = Arc::new(self.device_key(p)?);
        let transport = device.transport_secret();
        let access = Access {
            signer: way.clone(),
            owner: Some(root),
            account: None,
        };
        let boxes = self.known_boxes(&access);
        let anchor = st.signin.accounts[i].root;
        self.keep_joining(name, Some(&account))?;
        let _half = Half(self);
        let client = join_with_way_at(
            &self.signin_dir(),
            &signin::device_name(),
            way.clone(),
            device.clone(),
            root,
            Some(anchor),
            boxes,
        )
        .map_err(|e| e.to_string())?;
        checkpoint("stored")?;
        users.add_way(&account, &Speak(way.as_ref()), &Speak(device.as_ref()), DEVICE, None)?;
        checkpoint("listed")?;
        self.signed_in(
            client,
            Bound {
                username: name.to_string(),
                account: hex::encode(account),
                joining: false,
                guest: false,
            },
            transport,
        )?;
        Ok(Step {
            done: true,
            ..Step::default()
        })
    }

    /// The device key again, through the key store's own check, for what
    /// asks again even while unlocked; it must be the key in use
    pub fn ask_again(&self, p: &Option<Zeroizing<String>>) -> Result<(), String> {
        // a phone's key store asks no PIN: the phone checks the person itself
        #[cfg(target_os = "android")]
        crate::android::confirm_presence("Confirm it is you")?;
        self.store.presence("Commonty: confirm it is you").map_err(|e| format!("not confirmed: {e}"))?;
        let again = HeldKey::load(self.store.as_ref(), pin(p))?;
        let me = self.with_client(|c| Ok(c.device_key().public()))?;
        if again.public() != me {
            return Err("that is not this device's key".into());
        }
        Ok(())
    }

    /// A change to the client: a sync that has it gives way to it. Reads
    /// after it see it (reads.rs: a new copy)
    #[track_caller]
    pub fn with_client_mut<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        self.client_change(true, None, f)
    }

    /// The same for the device's own background work (the uploader, an
    /// import), which waits as long as a sync takes
    #[track_caller]
    pub fn with_client_mut_bg<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        self.client_change(false, None, f)
    }

    // `by`: the app that changes something, if it said so
    #[track_caller]
    pub(crate) fn client_change<T>(&self, first: bool, by: Option<&'static str>, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        let out = {
            let mut inner = self.client_inner(first)?;
            if !inner.lock.is_unlocked() {
                return Err("locked".into());
            }
            self.lend(&mut inner).ok_or("locked")?
        };
        // the device's state not held while `f` runs: what it reads may be
        // at a box, and every screen asks the state; the other apps told by Lent
        crate::device::Lent::to(self, out, by, f)
    }

    pub fn manage(&self, m: &Manage) -> Result<Step, String> {
        let b = self
            .bound()
            .filter(|b| !b.joining)
            .ok_or("this device is not signed in to an account")?;
        let account = b.key().ok_or("account.json is damaged")?;
        let users = self.users()?;
        let me: Arc<dyn DeviceKey> = self.with_client(|c| Ok(c.device_key()))?;
        let step = match m {
            Manage::Approve { code } => self.let_in(&users, &account, &me, code, None)?,
            Manage::Offer => self.offer(&users, &account, &b.username, &me)?,
            Manage::Read { code } => self.read_code(&users, &b.username, &me, code)?,
            Manage::Watch => self.watch(&users, &me)?,
            Manage::Allow => self.allow(&users, &account, &me)?,
            Manage::Deny => self.deny(&users, &me),
            Manage::Tvs => Step { tvs: Some(self.tv_views()?), ..Step::default() },
            Manage::RemoveTv { key } => {
                self.remove_tv(&hex_key(key)?)?;
                Step { done: true, ..Step::default() }
            }
            Manage::TvPin { key, pin } => {
                self.tv_pin(&hex_key(key)?, pin.as_ref().map(|p| p.as_str()))?;
                Step { done: true, ..Step::default() }
            }
            Manage::TvPhotos { key, albums } => {
                self.tv_albums(&hex_key(key)?, albums)?;
                Step { done: true, ..Step::default() }
            }
            Manage::Revoke { key, pin } => {
                self.ask_again(pin)?;
                let key = hex_key(key)?;
                if key == me.public() {
                    return Err("a device does not revoke itself: do it from another".into());
                }
                // cut off at the users service first: from then on it is refused there
                raced(|| users.remove_way(&account, &Speak(me.as_ref()), &key))?;
                let report = self.with_client_mut(|c| {
                    let name = c
                        .account()
                        .devices()
                        .iter()
                        .find(|d| d.sign == key)
                        .map(|d| format!("{:x}", d.id));
                    match name {
                        Some(n) => c.revoke(&n).map(Some).map_err(|e| e.to_string()),
                        None => Ok(None),
                    }
                });
                // The users service dropped the mail key if that device had
                // published it, and the generation moved if the boxes took the
                // removal: published whether they did or not, or nobody could
                // write to this member until an unlock
                self.mail_key_moved();
                self.devices_changed();
                if let Some(r) = report? {
                    if !r.pending.is_empty() {
                        eprintln!("the revoke waits for {} boxes; each sync pushes it", r.pending.len());
                    }
                }
                // a device another one approved: the users service only asked; it
                // waits a day (from a device added with the recovery key alone, a
                // week), warned on every device and by email (accounts.md, Losing things)
                let asked = self.fresh_state().ok().and_then(|st| {
                    let i = rules::find(&st.signin, &account)?;
                    let w = &st.signin.accounts[i];
                    if rules::listed(&w.ways, &key) {
                        rules::pending_of(&w.pending, &key)
                    } else {
                        None
                    }
                });
                match asked {
                    Some(p) => {
                        let until = p.since.saturating_add(p.wait);
                        let hours = until.saturating_sub(now()).div_ceil(3600);
                        Step {
                            done: false,
                            pending: Some(if p.by == me.public() && p.contestable {
                                format!("Its files are cut off now. Signing in with it ends when you remove it again in {hours} hour(s), unless one of your other devices cancels it by syncing.")
                            } else if p.by == me.public() {
                                format!("Its files are cut off now. Signing in with it ends when you remove it again in {hours} hour(s), unless another device disputes it or it is put on hold; your recovery key decides it at once.")
                            } else {
                                format!("Its files are cut off now. Signing in with it ends in {hours} hour(s), unless your recovery key calls it off.")
                            }),
                            ..Step::default()
                        }
                    }
                    None => Step {
                        done: true,
                        ..Step::default()
                    },
                }
            }
            Manage::AddSecurityKey { pin, key_pin } => {
                self.ask_again(pin)?;
                self.boxes_first()?;
                let a = self.security.as_ref().ok_or("no security key here")?;
                let out = a.enroll(&account, &b.username, &salt(&users.owner(), SECURITY_KEY), key_pin.as_ref().map(|p| p.as_str()))?;
                self.add_way(&users, &account, me.as_ref(), SECURITY_KEY, way_secret(SECURITY_KEY, out.secret.as_ref()), None)?
            }
            Manage::AddPasskey { pin } => {
                self.ask_again(pin)?;
                self.boxes_first()?;
                let a = self.passkey.as_ref().ok_or("this system runs no passkeys for the app")?;
                let out = a.enroll(&account, &b.username, &salt(&users.owner(), PASSKEY), None)?;
                self.add_way(&users, &account, me.as_ref(), PASSKEY, way_secret(PASSKEY, out.secret.as_ref()), None)?
            }
            Manage::NewRecovery { key, pin } => {
                self.ask_again(pin)?;
                let old = Keys::from_recovery(key).map_err(|_| "that is not a recovery key: check it was typed as written")?;
                let st = self.fresh_state()?;
                let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
                if st.signin.accounts[i].root != old.owner() {
                    return Err("that is not this account's recovery key".into());
                }
                let new = Keys::generate().map_err(|e| e.to_string())?;
                let shown = Zeroizing::new(new.recovery_key());
                let check = pick_groups(groups_of(&shown))?;
                *self.replacing.lock().unwrap_or_else(|e| e.into_inner()) = Some((old, new, now(), check.clone()));
                Step {
                    recovery: Some(shown.to_string()),
                    check: Some(check),
                    ..Step::default()
                }
            }
            Manage::ReplaceRecovery { check } => {
                let mut slot = self.replacing.lock().unwrap_or_else(|e| e.into_inner());
                let (old, new, at, groups) = slot.clone().ok_or("start again: no new recovery key is waiting")?;
                // a replacement left waiting is forgotten
                if now().saturating_sub(at) > REPLACING_SECS {
                    *slot = None;
                    return Err("start again: the new recovery key waited too long".into());
                }
                // a wrong group leaves the new key waiting, to be checked again
                if !typed_back(&new.recovery_key(), &groups, check) {
                    return Err("those groups are not the new recovery key's: check the key you saved".into());
                }
                *slot = None;
                drop(slot);
                let step = self.hand_over_both(&users, &account, &old, &new)?;
                self.recovery_checked();
                step
            }
            Manage::AskRecovery { pin } => {
                self.ask_again(pin)?;
                let st = self.fresh_state()?;
                let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
                if !st.signin.accounts[i].vouched.contains(&me.public()) {
                    return Err("only a device another of your devices approved can ask for a new recovery key".into());
                }
                if st.signin.accounts[i].root_ask.is_some() {
                    return Err("a new recovery key is already waiting".into());
                }
                let new = Keys::generate().map_err(|e| e.to_string())?;
                let shown = Zeroizing::new(new.recovery_key());
                let check = pick_groups(groups_of(&shown))?;
                *self.asking.lock().unwrap_or_else(|e| e.into_inner()) = Some((new, now(), check.clone()));
                Step {
                    recovery: Some(shown.to_string()),
                    check: Some(check),
                    ..Step::default()
                }
            }
            Manage::ConfirmAskRecovery { check } => {
                let mut slot = self.asking.lock().unwrap_or_else(|e| e.into_inner());
                let (new, at, groups) = slot.clone().ok_or("start again: no new recovery key is waiting")?;
                if now().saturating_sub(at) > REPLACING_SECS {
                    *slot = None;
                    return Err("start again: the new recovery key waited too long".into());
                }
                if !typed_back(&new.recovery_key(), &groups, check) {
                    return Err("those groups are not the new recovery key's: check the key you saved".into());
                }
                *slot = None;
                drop(slot);
                raced(|| users.ask_root(&account, &Speak(me.as_ref()), &Speak(new.signer())))?;
                self.recovery_checked();
                let until = self.fresh_state().ok().and_then(|st| {
                    let i = rules::find(&st.signin, &account)?;
                    st.signin.accounts[i].root_ask.map(|r| r.since.saturating_add(rules::WAIT))
                });
                Step {
                    pending: Some(format!(
                        "Your new recovery key takes over in {} days, unless one of your devices calls it off. Keep it: you type it once more then.",
                        until.map_or(rules::WAIT, |u| u.saturating_sub(now())).div_ceil(86_400)
                    )),
                    ..Step::default()
                }
            }
            Manage::FinishAskRecovery { key, pin } => {
                self.ask_again(pin)?;
                let new = Keys::from_recovery(key).map_err(|_| "that is not a recovery key: check it was typed as written")?;
                self.finish_ask(&users, &account, me.as_ref(), &new)?
            }
            Manage::CancelAskRecovery { pin } => {
                self.ask_again(pin)?;
                raced(|| users.cancel_root(&account, &Speak(me.as_ref())))?;
                Step {
                    done: true,
                    ..Step::default()
                }
            }
            Manage::CheckRecovery { key } => {
                let typed = Keys::from_recovery(key).map_err(|_| "that is not a recovery key: check it was typed as written")?;
                let st = self.fresh_state()?;
                let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
                if st.signin.accounts[i].root != typed.owner() {
                    return Err("that is not your current recovery key: if yours is lost, replace it".into());
                }
                self.recovery_checked();
                Step {
                    done: true,
                    ..Step::default()
                }
            }
            Manage::TestRecovery { key } => {
                self.test_recovery(key)?;
                Step { done: true, ..Step::default() }
            }
            Manage::DecideRemoval { key, recovery, remove, pin } => {
                self.ask_again(pin)?;
                let key = hex_key(key)?;
                let root = Keys::from_recovery(recovery).map_err(|_| "that is not a recovery key: check it was typed as written")?;
                let st = self.fresh_state()?;
                let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
                if st.signin.accounts[i].root != root.owner() {
                    return Err("that is not this account's recovery key".into());
                }
                if *remove {
                    // only a removal still waiting is decided: otherwise this would ask anew
                    if rules::pending_of(&st.signin.accounts[i].pending, &key).is_none() {
                        return Err("no removal of that way waits any more".into());
                    }
                    raced(|| users.remove_way(&account, &Speak(root.signer()), &key))?;
                    self.mail_key_moved();
                } else {
                    raced(|| users.cancel_removal(&account, &Speak(root.signer()), &key))?;
                }
                Step {
                    done: true,
                    ..Step::default()
                }
            }
            Manage::RenewWithRecovery { recovery, pin } => {
                self.ask_again(pin)?;
                let root = Keys::from_recovery(recovery).map_err(|_| "that is not a recovery key: check it was typed as written")?;
                self.with_client_mut(|c| c.renew_with_root(&root).map_err(|e| e.to_string()))?;
                Step {
                    done: true,
                    ..Step::default()
                }
            }
            Manage::CloseAccount { recovery, pin } => {
                self.ask_again(pin)?;
                let root = Keys::from_recovery(recovery).map_err(|_| "that is not a recovery key: check it was typed as written")?;
                let st = self.fresh_state()?;
                let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
                if st.signin.accounts[i].root != root.owner() {
                    return Err("that is not this account's recovery key".into());
                }
                raced(|| users.close_account(&account, &Speak(root.signer())))?;
                self.fresh_state()?;
                Step {
                    done: true,
                    ..Step::default()
                }
            }
            Manage::ExportAll { .. } => return Err("pick where to save everything in the app's dialog".into()),
            Manage::RestoreAccount { pin } => {
                self.ask_again(pin)?;
                raced(|| users.restore_account(&account, &Speak(me.as_ref())))?;
                self.fresh_state()?;
                Step {
                    done: true,
                    ..Step::default()
                }
            }
            Manage::DisputeRemoval { key, pin } => {
                self.ask_again(pin)?;
                let key = hex_key(key)?;
                raced(|| users.dispute_removal(&account, &Speak(me.as_ref()), &key))?;
                Step {
                    done: true,
                    ..Step::default()
                }
            }
            Manage::FinishRecovery { old, new, pin } => {
                self.ask_again(pin)?;
                let old = Keys::from_recovery(old).map_err(|_| "the old recovery key is not typed as written")?;
                let new = Keys::from_recovery(new).map_err(|_| "the new recovery key is not typed as written")?;
                self.finish_recovery(&users, &account, &old, &new)?
            }
            Manage::SetPassword { password, pin } => {
                self.ask_again(pin)?;
                self.boxes_first()?;
                strength::check(password, &[&b.username]).map_err(|w| w.say().to_string())?;
                self.replace_password(&users, &account, me.as_ref(), password)?
            }
        };
        let _ = self.fresh_state();
        Ok(step)
    }

    // One password at a time: the new one added, then the old ones go (the
    // users service keeps the newest password file while a password way is left)
    fn replace_password(&self, users: &Users, account: &Key, me: &dyn DeviceKey, password: &str) -> Result<Step, String> {
        let (upload, cid, secret) = users.password_register(account, &Speak(me), password)?;
        let new = FileDeviceKey::from_secret(*secret).public();
        let step = self.add_way(users, account, me, PASSWORD, secret, Some((&upload, cid.as_str())))?;
        let st = self.fresh_state()?;
        if let Some(i) = rules::find(&st.signin, account) {
            for w in st.signin.accounts[i].ways.iter().filter(|w| w.kind == PASSWORD && w.key != new) {
                raced(|| users.remove_way(account, &Speak(me), &w.key))?;
                self.with_client_mut(|c| {
                    let id = c.account().devices().iter().find(|d| d.sign == w.key).map(|d| format!("{:x}", d.id));
                    match id {
                        Some(id) => c.revoke(&id).map(|_| ()).map_err(|e| e.to_string()),
                        None => Ok(()),
                    }
                })?;
            }
        }
        self.devices_changed();
        Ok(step)
    }

    // the password just signed in with, registered again under the strong key
    // stretching, from this device now signed in
    fn renew_password(&self, password: &str) -> Result<(), String> {
        let account = self.account_key()?;
        let users = self.users()?;
        let me: Arc<dyn DeviceKey> = self.with_client(|c| Ok(c.device_key()))?;
        self.replace_password(&users, &account, me.as_ref(), password).map(|_| ())
    }

    // a way in is a member at the boxes: none known, refused before a passkey,
    // security key or password is made for it
    fn boxes_first(&self) -> Result<(), String> {
        if self.with_client(|c| Ok(c.knows_boxes()))? {
            Ok(())
        } else {
            Err("this device knows no boxes to keep the new way in: none of the fleet's boxes stores this account yet".into())
        }
    }

    // a way that is not a device: a member at the boxes, then a way at the users service
    fn add_way(
        &self,
        users: &Users,
        account: &Key,
        me: &dyn DeviceKey,
        kind: u8,
        secret: Zeroizing<[u8; 32]>,
        upload: Option<(&[u8], &str)>,
    ) -> Result<Step, String> {
        let way = FileDeviceKey::from_secret(*secret);
        self.with_client_mut(|c| {
            c.add_member(way_name(kind), way.public(), way.seal_public())
                .map(|_| ())
                .map_err(|e| e.to_string())
        })?;
        users.add_way(account, &Speak(me), &Speak(&way), kind, upload)?;
        Ok(Step {
            done: true,
            ..Step::default()
        })
    }
}

// what the end-to-end tests of the device and its services ask of it
#[cfg(all(any(test, feature = "testing"), unix))]
impl Device {
    /// sign-up's last two steps as the window takes them: the key shown, its
    /// groups typed back
    pub fn test_sign_up(&self, pin: Option<Zeroizing<String>>) -> Result<Step, String> {
        let shown = self.sign_in(&SignIn::Prepare)?;
        let key = shown.recovery.clone().ok_or("no recovery key shown")?;
        let groups = groups_of(&key);
        let typed = shown.check.clone().unwrap_or_default().iter().map(|g| groups[*g as usize - 1].clone()).collect::<Vec<_>>().join(" ");
        let mut done = self.sign_in(&SignIn::Create { pin, check: Zeroizing::new(typed) })?;
        done.recovery = Some(key);
        Ok(done)
    }
}


// what the end-to-end tests of the device and its services ask of it
#[cfg(all(any(test, feature = "testing"), unix))]
impl Device {
    pub fn test_add_box(&self, path: &Path) -> Result<(), String> {
        // Exercise actual authority RPC, rather than claiming an ordinary
        // writable directory is an isolated retention service. Binding before
        // spawning makes fixture readiness deterministic.
        let authority=Arc::new(commonty_storage::boxes::DirStore::create_local(path).map_err(|e|e.to_string())?);
        let socket=path.with_extension("retention.sock");
        let listener=std::os::unix::net::UnixListener::bind(&socket).map_err(|e|e.to_string())?;
        std::thread::spawn(move||commonty_storage::retention_rpc::serve_listener(listener,
            vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority,0)))]).unwrap());
        self.with_client_mut(|c| {
            let place=c.add_box(path, "r", "h", "box").map_err(|e| e.to_string())?;
            c.attach(place,"r","h","box",Arc::new(commonty_storage::boxes::DirStore::remote(path,&socket,0)));
            c.save().map_err(|e| e.to_string())?;
            c.sync().map(|_| ()).map_err(|e| e.to_string())
        })
    }

    /// as if the last sync that took everything in was at `at`
    pub fn test_view_from(&self, at: u64) {
        self.inner().heard = at;
    }

    /// the Workers told that are due, and any that failed
    pub fn test_tell(&self) {
        self.devices_changed();
    }

    /// a box of this account's at the network address `spec`
    pub fn test_add_box_at(&self, spec: &str) -> Result<(), String> {
        let (key, _) = parse_spec(spec).ok_or("not an address")?;
        self.with_client_mut(|c| {
            c.know_box(commonty_storage_net::config::place_id(&key), spec, "box").map_err(|e| e.to_string())?;
            self.net.connect(c);
            c.sync().map(|_| ()).map_err(|e| e.to_string())
        })
    }

    pub fn test_boxes(&self) -> Vec<BoxRec> {
        self.with_client(|c| Ok(c.cat.boxes.clone())).unwrap_or_default()
    }

    /// the account's mail key and generation, and its storage owner
    pub fn test_mail_key(&self) -> ([u8; 32], u64, String) {
        self.with_client(|c| {
            let (g, k) = c.ring().current();
            Ok((k.mail_public(), g, hex::encode(c.owner())))
        })
        .unwrap()
    }

    /// an invite from this device's account (an admin's), and its code
    pub fn test_invite(&self, email: Option<&str>) -> String {
        let account = self.bound().and_then(|b| b.key()).unwrap();
        let me = self.with_client(|c| Ok(c.device_key())).unwrap();
        let secret = commonty_accounts::codes::new_secret().unwrap();
        let code = commonty_accounts::codes::invite_code(&secret);
        let invitee = Speaker::public(&invite_key(&secret));
        self.users()
            .unwrap()
            .invite(&account, &Speak(me.as_ref()), &invitee, email, email.map(|_| code.as_str()))
            .unwrap();
        code
    }

    /// a mail key published as this device would after the generation moved
    pub fn test_publish_mail_key(&self, gen: u64, key: [u8; 32]) {
        let account = self.bound().and_then(|b| b.key()).unwrap();
        let me = self.with_client(|c| Ok(c.device_key())).unwrap();
        self.users().unwrap().publish_mail_key(&account, &Speak(me.as_ref()), gen, &key).unwrap();
    }

    /// the root in force in the account this device holds
    pub fn test_storage_root(&self) -> Key {
        self.with_client(|c| Ok(c.account().root())).unwrap()
    }

    pub fn test_device_key(&self) -> String {
        self.with_client(|c| Ok(hex::encode(c.device_key().public())))
            .unwrap_or_default()
    }
}

// The recovery key's groups of five, as it is shown (CRK1 and the dashes aside)
fn groups_of(key: &str) -> Vec<String> {
    key.split('-').skip(1).map(str::to_string).collect()
}

// the recovery key is asked for again this long after it was last typed or
// shown on a device (accounts.md, Losing things)
pub const RECOVERY_CHECK_DAYS: u64 = 90;
const RECOVERY_CHECKED: &str = "recovery-checked";

impl Device {
    /// the recovery key typed or shown here now: the next check in RECOVERY_CHECK_DAYS
    pub fn recovery_checked(&self) {
        let _ = commonty_storage::boxes::atomic_write(&self.dir, RECOVERY_CHECKED, now().to_string().as_bytes(), None);
    }

    /// whether to ask for the recovery key now; a device that never had it
    /// counts from when it was first asked
    pub fn recovery_check_due(&self, at: u64) -> bool {
        let last = std::fs::read_to_string(self.dir.join(RECOVERY_CHECKED)).ok().and_then(|t| t.trim().parse::<u64>().ok());
        match last {
            Some(t) => at >= t.saturating_add(RECOVERY_CHECK_DAYS * 86_400),
            None => {
                self.recovery_checked();
                false
            }
        }
    }
}

// how many groups sign-up asks to be typed back
const CHECK_GROUPS: usize = 2;

// two groups at random, in order, counted from 1; never a short last one
fn pick_groups(groups: Vec<String>) -> Result<Vec<u8>, String> {
    let whole = groups.iter().filter(|g| g.len() == 5).count();
    let mut picked: Vec<u8> = Vec::new();
    while picked.len() < CHECK_GROUPS.min(whole) {
        let mut b = [0u8; 1];
        getrandom::getrandom(&mut b).map_err(|e| format!("no randomness: {e}"))?;
        let g = (b[0] as usize % whole) as u8 + 1;
        if !picked.contains(&g) {
            picked.push(g);
        }
    }
    picked.sort();
    Ok(picked)
}

// the groups typed back, in order and in any spacing, read as the key is
// (case, and O, I and L for 0 and 1)
fn typed_back(key: &str, check: &[u8], typed: &str) -> bool {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            })
            .collect()
    };
    let groups = groups_of(key);
    let want: String = check.iter().filter_map(|g| groups.get(*g as usize - 1)).map(|g| norm(g)).collect();
    !check.is_empty() && want.len() == 5 * check.len() && norm(typed) == want
}

// how long a new recovery key, shown and not yet confirmed saved, is kept
const REPLACING_SECS: u64 = 15 * 60;

// A sign-in step numbered after the last: another device's step landing
// first (a stolen one racing, say) makes it Replayed; signed again with the
// next number, a few times
fn raced(mut send: impl FnMut() -> Result<(), String>) -> Result<(), String> {
    let mut tries = 0;
    loop {
        match send() {
            Err(e) if e.contains("Replayed") && tries < 3 => tries += 1,
            r => return r,
        }
    }
}

#[cfg(test)]
mod recovery_check {
    use super::*;

    #[test]
    fn two_whole_groups_are_asked_and_read_as_the_key_is() {
        let keys = Keys::generate().unwrap();
        let key = keys.recovery_key();
        let groups = groups_of(&key);
        assert_eq!(groups.len(), 11);
        for _ in 0..50 {
            let c = pick_groups(groups.clone()).unwrap();
            assert_eq!(c.len(), 2);
            assert!(c[0] < c[1] && c[1] as usize <= groups.len(), "{c:?}");
        }
        let typed = format!("{} {}", groups[2].to_lowercase(), groups[6]);
        assert!(typed_back(&key, &[3, 7], &typed));
        assert!(typed_back(&key, &[3, 7], &format!("{}-{}", groups[2], groups[6]).replace('0', "o")));
        assert!(!typed_back(&key, &[3, 7], &format!("{} {}", groups[6], groups[2])));
        assert!(!typed_back(&key, &[3, 7], &groups[2]));
        assert!(!typed_back(&key, &[], ""));
    }
}
