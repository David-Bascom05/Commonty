//! This device: its key store, its storage client while unlocked, the lock
//! and the settings. The device key is only ever read here, into memory that
//! is wiped, and never crosses to the window
use commonty_app_core::commands::{self, Status, Thing, View};
use commonty_app_core::lock::{Lock, Why};
use commonty_app_core::settings::Settings;
use commonty_app_keystore::{self as keystore, KeyStore};
use commonty_storage::client::Client;
use commonty_storage::inbox;
use commonty_storage::keys::{DeviceKey, Keys};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::devkey::HeldKey;
use crate::account::Pending;
use crate::net::Net;
use crate::signin::{Config, Users};
use commonty_accounts_worker::service::State;
use commonty_app_authn::Authenticator;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A change asked while a sync has had the client longer than WRITE_WAIT
pub(crate) const BUSY: &str = "storage is busy syncing; try again in a moment";

/// The most a sync spends uploading before it lets the client go
pub(crate) const FLUSH_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);

// what the uploader last saw, for the status (which never waits)
static UPLOADS: Mutex<commonty_app_core::commands::Uploads> = Mutex::new(commonty_app_core::commands::Uploads { waiting: 0, error: None });

static UPLOADING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) struct Inner {
    pub(crate) lock: Lock,
    pub(crate) client: Option<Client>,
    settings: Settings,
    // when the client last synced, and the network it was on then
    pub(crate) synced: u64,
    network: Option<String>,
    // files attached to the message being written, as the person picked them
    pub(crate) draft: Vec<commonty_app_core::message::Attached>,
    // the sitting as last read (0: locked), shared with Device::session
    seen: Arc<std::sync::atomic::AtomicU64>,
    // the client is out for work on the network (`with_client_away`): calls
    // that need it wait for it rather than finding the app locked
    away: bool,
    // out for one call (`with_client_lent`), not a sync: a sync waits for it
    lent: bool,
    // changes waiting for the client to come back from a sync: its next
    // step waits until they have had it, so they wait one step at most
    writers: usize,
}

/// a recovery key being replaced: the current one, the new one, when it was
/// shown, and the groups of it to type back
pub(crate) type Replacing = (Keys, Keys, u64, Vec<u8>);

pub struct Device {
    pub(crate) dir: PathBuf,
    pub(crate) store: Box<dyn KeyStore>,
    pub(crate) net: Net,
    inner: Mutex<Inner>,
    pub(crate) cfg: Config,
    pub(crate) users: Mutex<Option<Arc<Users>>>,
    pub(crate) pending: Mutex<Pending>,
    // a recovery key being replaced: the current one and the new one, in
    // memory only, between showing the new key and the person saying it is saved
    // the old and new recovery keys of a replacement under way, and when it
    // began: forgotten after REPLACING_SECS
    pub(crate) replacing: Mutex<Option<Replacing>>,
    // a new recovery key for a lost one, shown and not yet typed back
    pub(crate) asking: Mutex<Option<(Keys, u64, Vec<u8>)>>,
    // the users log as last checked
    pub(crate) seen: Mutex<Option<State>>,
    pub(crate) security: Option<Box<dyn Authenticator>>,
    pub(crate) passkey: Option<Box<dyn Authenticator>>,
    /// What the status says from memory, never from files or the system on
    /// each read (it is read every few seconds and must never wait): whether
    /// passkeys work here (Windows asks a system service), the account this
    /// device is bound to, and that it is set up, once known
    pub(crate) passkey_ok: std::sync::OnceLock<bool>,
    // outer None: account.json not read yet
    pub(crate) bound_kept: Mutex<Option<Option<crate::signin::Bound>>>,
    pub(crate) set_up_seen: std::sync::atomic::AtomicBool,
    pub(crate) online: crate::online::Online,
    // A pending lock denies new client work and closes IPC immediately.
    // Backend work already in flight may finish before releasing the state.
    pub(crate) locking: std::sync::atomic::AtomicUsize,
    /// the window in front (desktop: focused); behind others, nothing reads
    /// storage on a timer
    pub(crate) in_front: std::sync::atomic::AtomicBool,
    // the sitting as last read, for when the state is held (0: locked)
    seen_session: Arc<std::sync::atomic::AtomicU64>,
    // the settings as last written, read without waiting on the state
    settings_copy: Mutex<Settings>,
    // the client is back from the network (`with_client_away`)
    back: std::sync::Condvar,
    /// the live change feed: signals from the box followed (feed.rs)
    pub(crate) feed: crate::feed::Feed,
    /// the client's read copies, what reads run on (reads.rs)
    pub(crate) views: crate::reads::Views,
    /// services whose files a sync changed, for the window (lib.rs tells it)
    pub(crate) changed: Mutex<std::collections::BTreeSet<&'static str>>,
    /// the account may save new content, as last checked (an unlock, a
    /// sync): what the inbox is taken in by when the client comes back
    content_ok: std::sync::atomic::AtomicBool,
    /// the private networks: their records, router and interfaces (privnet.rs)
    pub(crate) privnet: crate::privnet::Privnet,
    /// signing in another way to set this device up again (a forgotten PIN,
    /// a cleared TPM): the new key and storage are made beside the old ones
    /// (account.rs, sign_in_again)
    pub(crate) again: std::sync::atomic::AtomicBool,
    /// the last unlock found the device's key gone
    pub(crate) key_gone: std::sync::atomic::AtomicBool,
    /// Passwords' server on loopback (docs/design/passwords.md)
    pub(crate) passwords: commonty_passwords::Passwords,
    #[cfg(test)]
    before_client_lock: Mutex<Option<Arc<std::sync::Barrier>>>,
    /// calls that found the client out on the network and waited for it
    /// (`client_inner`): what the end-to-end tests hold Photos and Movies to
    #[cfg(test)]
    pub(crate) client_waits: std::sync::atomic::AtomicUsize,
}

impl Inner {
    fn locked(&mut self, why: Option<Why>) {
        if why.is_some() {
            // the files' keys go with the client, and what was attached;
            // and no program is served from the sitting before
            self.seen.store(0, std::sync::atomic::Ordering::SeqCst);
            self.client = None;
            self.draft.clear();
        }
    }
}

#[cfg(desktop)]
fn update_ready() -> Option<String> {
    crate::updater::ready()
}

// phones: the system's installer asks the person itself, no banner
#[cfg(not(desktop))]
fn update_ready() -> Option<String> {
    None
}

impl Device {
    pub fn open(dir: &Path) -> Device {
        Device::with_store(dir, keystore::open(dir))
    }

    pub fn with_store(dir: &Path, store: Box<dyn KeyStore>) -> Device {
        Device::with_parts(
            dir,
            store,
            Config::from_fleet(),
            commonty_app_authn::security_key(),
            commonty_app_authn::native_passkey(),
        )
    }

    pub fn with_parts(
        dir: &Path,
        store: Box<dyn KeyStore>,
        cfg: Config,
        security: Option<Box<dyn Authenticator>>,
        passkey: Option<Box<dyn Authenticator>>,
    ) -> Device {
        move_storage(dir);
        let settings = fs::read(dir.join("settings.json"))
            .map(|b| Settings::parse(&b))
            .unwrap_or_default();
        let seen: Arc<std::sync::atomic::AtomicU64> = Default::default();
        let settings_copy = settings.clone();
        Device {
            dir: dir.to_path_buf(),
            store,
            net: Net::default(),
            inner: Mutex::new(Inner {
                lock: Lock::new(settings.idle_minutes),
                client: None,
                settings,
                synced: 0,
                network: None,
                draft: Vec::new(),
                seen: seen.clone(),
                away: false,
                lent: false,
                writers: 0,
            }),
            cfg,
            users: Mutex::new(None),
            pending: Mutex::new(Pending::None),
            replacing: Mutex::new(None),
            asking: Mutex::new(None),
            seen: Mutex::new(None),
            security,
            passkey,
            passkey_ok: std::sync::OnceLock::new(),
            bound_kept: Mutex::new(None),
            set_up_seen: std::sync::atomic::AtomicBool::new(false),
            online: Default::default(),
            locking: Default::default(),
            in_front: std::sync::atomic::AtomicBool::new(true),
            seen_session: seen.clone(),
            settings_copy: Mutex::new(settings_copy),
            back: std::sync::Condvar::new(),
            feed: Default::default(),
            views: Default::default(),
            content_ok: Default::default(),
            changed: Default::default(),
            privnet: Default::default(),
            again: Default::default(),
            key_gone: Default::default(),
            passwords: commonty_passwords::Passwords::new(dir, std::sync::Arc::new(commonty_loopback::Certificate::new(dir, std::env::var_os("HOME").map(PathBuf::from)))),
            #[cfg(test)]
            before_client_lock: Mutex::new(None),
            #[cfg(test)]
            client_waits: Default::default(),
        }
    }

    pub(crate) fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        // a panic elsewhere leaves the state as it was; keep going
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn storage_dir(&self) -> PathBuf {
        self.dir.join(STORAGE)
    }

    /// where a sign-in makes its storage: beside the old one while the
    /// device is set up again (account.rs, sign_in_again)
    pub(crate) fn signin_dir(&self) -> PathBuf {
        if self.again.load(std::sync::atomic::Ordering::SeqCst) {
            return self.dir.join(AGAIN).join(STORAGE);
        }
        self.storage_dir()
    }

    /// This device belongs to an account: signed up, approved, or set up
    /// before sign-in by the storage command (an account, or a master-key
    /// file from before per-device keys)
    pub fn set_up(&self) -> bool {
        use std::sync::atomic::Ordering;
        // set up stays set up: once seen, it is not asked of the disk again
        if self.set_up_seen.load(Ordering::SeqCst) {
            return true;
        }
        let d = self.storage_dir();
        let yes = d.join("account").exists() || d.join("key").exists();
        if yes {
            self.set_up_seen.store(true, Ordering::SeqCst);
        }
        yes
    }

    /// Never waits on a program's request under way
    pub fn settings(&self) -> Settings {
        self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn status(&self) -> Status {
        let (unlocked, settings) = {
            let mut inner = self.inner();
            let why = inner.lock.tick(now());
            self.locked_now(&mut inner, why);
            (inner.lock.is_unlocked(), inner.settings.clone())
        };
        let (holding, joining) = self.pending_view();
        let guest = self.bound().is_some_and(|b| b.guest);
        let crash_waiting = crate::crash::waiting(&settings);
        Status {
            set_up: self.set_up(),
            unlocked,
            needs_pin: self.store.needs_pin(),
            key_gone: self.key_gone.load(std::sync::atomic::Ordering::SeqCst),
            key_store: self.store.kind().to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            sign_in: self.ways(),
            settings,
            account: if unlocked { self.account_view() } else { None },
            holding,
            joining,
            username: self.bound().filter(|b| !b.joining).map(|b| b.username),
            mail_domain: self.cfg.domain.clone(),
            update_ready: update_ready(),
            offline: unlocked && self.online.offline(),
            can_scan: cfg!(target_os = "android"),
            git_read_only: cfg!(target_os = "android"),
            organisations: crate::org::ORGANISATIONS,
            developer: cfg!(desktop),
            apps: if guest { vec!["games".into()] } else { commonty_app_core::apps::BUILT.iter().map(|a| a.to_string()).collect() },
            guest,
            uploads: if unlocked { UPLOADS.lock().unwrap_or_else(|e| e.into_inner()).clone() } else { Default::default() },
            lock_previews: cfg!(target_os = "android"),
            users_forked: self.users_forked(),
            shared_protection: if unlocked { self.shared_protection_status() } else { None },
            crash_waiting,
        }
    }

    /// Why the users log is no longer trusted, from this device's own check
    /// or its boxes' copy (the feed brings their heads)
    fn users_forked(&self) -> Option<String> {
        let mine = self.users.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|u| u.forked());
        mine.or_else(|| self.privnet.held().and_then(|k| k.forked()))
    }

    /// The services this device talks to, by where they are
    fn services(&self) -> Vec<(&'static str, String)> {
        use crate::online::{MAIL, STORAGE, USERS};
        let storage = self
            .with_client(|c| Ok(crate::net::relay(c)))
            .ok()
            .flatten()
            .or_else(|| self.cfg.storage_url.clone());
        [(USERS, self.cfg.users_url.clone()), (STORAGE, storage), (MAIL, self.cfg.mail_url.clone())]
            .into_iter()
            .filter_map(|(name, url)| Some((name, url?)))
            .collect()
    }

    /// Whether the services answer, asked now while unlocked (locked,
    /// nothing is asked and nothing is down). Some(offline) when that changed
    pub fn check_online(&self) -> Option<bool> {
        if !self.inner().lock.is_unlocked() {
            return self.online.clear().then_some(false);
        }
        let changed = self.online.check(&self.services(), now(), crate::online::answers);
        changed.then(|| self.online.offline())
    }

    /// "Try now": asked again, and once back a sync at once. Whether still
    /// offline, and whether that changed
    pub fn try_now(&self) -> (bool, bool) {
        let changed = self.check_online().is_some();
        let offline = self.online.offline();
        if !offline {
            self.inner().synced = 0;
            self.sync_if_due(crate::net::network_now());
        }
        (offline, changed)
    }

    /// Unlock and do everything an unlock does, the network included, before
    /// answering: the tests, which look at what the sync brought
    #[cfg(test)]
    pub fn unlock(&self, pin: Option<&str>) -> Result<(), String> {
        self.unlock_now(pin, &|k| self.check_standing(k.as_ref()))?;
        self.after_unlock();
        Ok(())
    }

    /// What an unlock waits for, and nothing on the boxes: the device key
    /// opened with the key store's own check (a TPM unseal, about 0.75 s on
    /// the admin's laptop), the files opened from this device, and
    /// `standing`: whether this device is still the account's, so a device
    /// removed never shows Home. Home draws from what the device holds; the
    /// boxes are reached behind it (`after_unlock`)
    pub fn unlock_now(&self, pin: Option<&str>, standing: &dyn Fn(Arc<dyn DeviceKey>) -> Result<(), String>) -> Result<(), String> {
        if !self.set_up() {
            return Err("this device is not set up".into());
        }
        let pin = pin.filter(|p| !p.is_empty());
        // unlocking as before gives up setting the device up again
        self.again.store(false, std::sync::atomic::Ordering::SeqCst);
        let began = std::time::Instant::now();
        // a lock that comes during the slow work below wins over this unlock
        let ticket = self.inner().lock.begin_unlock();
        let key = HeldKey::load(self.store.as_ref(), pin).inspect_err(|e| {
            self.key_gone.store(e == crate::devkey::KEY_GONE, std::sync::atomic::Ordering::SeqCst);
        })?;
        self.key_gone.store(false, std::sync::atomic::Ordering::SeqCst);
        let transport_secret = key.transport_secret();
        let unsealed = began.elapsed().as_millis();
        let mut client = Client::open_with(&self.storage_dir(), Arc::new(key)).map_err(|e| e.to_string())?;
        let opened = began.elapsed().as_millis();
        standing(client.device_key())?;
        // `standing` fetched and checked the log: the root to stand on before
        // the first sync (none if it could not: a device's hand-over waits)
        client.root_anchor = self.root_anchor_seen();
        self.keep_device_public(&client.device_key().public());
        let checked = began.elapsed().as_millis();
        let mut inner = self.inner();
        if !inner.lock.finish_unlock(ticket, now()) {
            // the client and its keys are dropped here
            return Err("locked again while unlocking".into());
        }
        let mut client = client;
        // a sync never holds the client long for uploads: the uploader
        // takes them (upload_loop), this only if a sync comes first
        client.flush_budget = Some(FLUSH_BUDGET);
        client.keep_prefixes = crate::reads::KEPT.iter().map(|p| p.to_string()).collect();
        inner.client = Some(client);
        // a sync is due at once, behind Home
        inner.synced = 0;
        let epoch = inner.lock.epoch();
        if let Some(c) = &inner.client {
            self.views.changed(c, epoch);
            crate::photos::keep_keys(&self.dir, c, epoch);
            crate::plans::at_unlock(&self.dir, c, epoch);
            crate::movies::keep_keys(&self.dir, c, epoch);
            crate::computers::keep_key(&self.dir, c, epoch);
        }
        drop(inner);
        // the sitting known at once: reads that never wait go by it
        let _ = self.session();
        // a lock from now on wins: its epoch is later than this one
        self.net.start_transport(&transport_secret, &self.cfg.transport_relays, epoch);
        drop(transport_secret);
        self.passwords.unlocked();
        eprintln!("unlock: key opened {unsealed} ms, files {opened} ms, standing {checked} ms");
        Ok(())
    }

    /// Behind Home, after an unlock: the boxes tried side by side, then with
    /// the client out of the state (the window's calls wait for it, its
    /// status never does) the boxes learnt and reached, what was saved while
    /// locked taken in, a sync, the mail key. A device the boxes say was
    /// dropped from the account locks, as at any sync
    pub fn after_unlock(&self) {
        let began = std::time::Instant::now();
        self.net.probe();
        let probed = began.elapsed().as_millis();
        let network = crate::net::network_now();
        let content = self.require_account_purpose(commonty_accounts_core::policy::Purpose::ContentWrite).is_ok();
        self.content_ok.store(content, std::sync::atomic::Ordering::SeqCst);
        // in steps, the client back between them: a change the window asks
        // for waits for one step at most, never the whole of it (reads
        // never wait at all: reads.rs)
        let limit = self.declared().map(|d| d.storage);
        let reached = self.with_client_away(|client| {
            client.limit = limit;
            self.learn_boxes(client);
            self.net.connect(client);
            self.net.locate(client);
            // the boxes reached: Photos and Movies read with no client from here
            crate::plans::renew(self, client);
            if content {
                if let Err(e) = client.take_inbox() {
                    eprintln!("saved while locked, not taken in yet: {e}");
                }
            }
        });
        if reached.is_none() {
            return;
        }
        let done = self.sync_steps();
        if done.as_ref().is_some_and(|r| r.is_ok()) {
            self.with_client_away(|client| self.publish_mail_key(client));
        }
        match done {
            None => return,
            Some(Err(e)) => {
                eprintln!("{e}");
                self.lock(Why::Asked);
                return;
            }
            Some(Ok(())) => {}
        }
        {
            let mut inner = self.inner();
            inner.synced = now();
            inner.network = network;
        }
        eprintln!("unlock, behind Home: boxes tried {probed} ms, synced {} ms", began.elapsed().as_millis());
        // a replaced recovery key still to tell the users service
        let _ = self.send_root_step();
        self.send_users_pending();
        // who owns a check's runner: the controller says, signed, when asked
        // (branch protection's "a machine the author doesn't own")
        self.ask_runner_owners();
        // the order of git repositories' records, at the users service
        self.order_git();
        // the fleet owner's app takes the pinned boxes nobody owns yet
        match self.claim_pinned() {
            Ok(claimed) if !claimed.is_empty() => eprintln!("claimed {} pinned boxes", claimed.len()),
            Ok(_) => {}
            Err(e) => eprintln!("pinned boxes not claimed yet: {e}"),
        }
        // boxes installed from this device's sticks, waiting for it
        match self.complete_claims() {
            Ok(added) if !added.is_empty() => eprintln!("added {} boxes from install sticks", added.len()),
            Ok(_) => {}
            Err(e) => eprintln!("boxes from install sticks not added yet: {e}"),
        }
        // boxes that joined before they got their own copy of whose they are
        match self.seal_to_old_boxes() {
            Ok(sealed) if !sealed.is_empty() => eprintln!("sealed their owner's copy to {} boxes", sealed.len()),
            Ok(_) => {}
            Err(e) => eprintln!("old boxes not sealed to yet: {e}"),
        }
        if crate::org::ORGANISATIONS {
            if let Err(error) = self.shared_maintenance() { eprintln!("shared sync: {error}"); }
        }
        // Photos' weekly freeing pass, with storage just taken (photos.rs)
        self.photos_weekly();
        // Photos: new files in the watched folders go up (photos_backup.rs)
        self.photos_backup_pass(now() as i64);
        // Photos: dates and pictures an earlier version left out (photos_mend.rs)
        self.photos_mend();
    }

    /// Work on the network with the client, without holding the state while
    /// it goes on: the client is taken out, the window's calls that need it
    /// wait for it, and it goes back unless the app locked meanwhile (then
    /// it is dropped, with its keys). None when there was no client to take
    pub(crate) fn with_client_away<T>(&self, f: impl FnOnce(&mut Client) -> T) -> Option<T> {
        let mut client = {
            let mut inner = self.inner();
            // a call that borrowed it gives it back soon, and changes waiting
            // since the last step go first; a sync under way is this sync
            // already
            while inner.lent || (inner.writers > 0 && !inner.away) {
                inner = self.back.wait(inner).unwrap_or_else(|e| e.into_inner());
            }
            if inner.away || !inner.lock.is_unlocked() {
                return None;
            }
            let c = inner.client.take()?;
            // reads go on from this copy meanwhile (reads.rs)
            self.views.changed(&c, inner.lock.epoch());
            inner.away = true;
            c
        };
        let out = f(&mut client);
        let mut inner = self.inner();
        inner.away = false;
        if inner.lock.is_unlocked() {
            self.came_back(&mut client, inner.lock.epoch());
            inner.client = Some(client);
        }
        drop(inner);
        self.back.notify_all();
        Some(out)
    }

    // The client back from the network, the state held: what was saved into
    // the inbox meanwhile taken in, and its copy for reads from now on
    fn came_back(&self, client: &mut Client, epoch: u64) {
        if self.views.any_written() && self.content_ok.load(std::sync::atomic::Ordering::SeqCst) {
            match client.take_inbox() {
                Ok(_) => self.views.taken_in(),
                Err(e) => eprintln!("saved while syncing, not taken in yet: {e}"),
            }
        }
        self.views.changed(client, epoch);
    }

    /// Unlocked now, without waiting for the client while it is out on
    /// the network
    pub(crate) fn unlocked_now(&self) -> Result<(), String> {
        use std::sync::atomic::Ordering;
        if self.locking.load(Ordering::SeqCst) > 0 {
            return Err("locked".into());
        }
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if !inner.lock.is_unlocked() || !commonty_agent::server::request_authorized() {
            return Err("locked".into());
        }
        Ok(())
    }

    /// The client lent out for `f`, waited for if it is out already, and the
    /// device's state not held while `f` runs (it may wait on the boxes); a
    /// lock meanwhile keeps it from coming back
    pub(crate) fn with_client_lent<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
        let began = std::time::Instant::now();
        let client = {
            let mut inner = self.client_inner(Some(crate::reads::WRITE_WAIT))?;
            if !inner.lock.is_unlocked() {
                return Err("locked".into());
            }
            let c = inner.client.take().ok_or("locked")?;
            self.views.changed(&c, inner.lock.epoch());
            inner.away = true;
            inner.lent = true;
            c
        };
        let waited = began.elapsed().as_millis();
        if waited >= 50 {
            eprintln!("the client waited for {waited} ms");
        }
        // back on every way out, a panic included
        struct Lent<'a> {
            device: &'a Device,
            client: Option<Client>,
        }
        impl Drop for Lent<'_> {
            fn drop(&mut self) {
                let mut inner = self.device.inner();
                inner.away = false;
                inner.lent = false;
                if inner.lock.is_unlocked() {
                    if let Some(mut c) = self.client.take() {
                        self.device.came_back(&mut c, inner.lock.epoch());
                        inner.client = Some(c);
                    }
                }
                drop(inner);
                self.device.back.notify_all();
            }
        }
        let mut lent = Lent { device: self, client: Some(client) };
        f(lent.client.as_mut().ok_or("locked")?)
    }

    /// A sync, with the boxes tried side by side first: offline is not an
    /// error, being dropped from the account is
    /// in three steps, the client back between them (`with_client_away`):
    /// the catalogs taken in, then saved and told, then the rest; None when
    /// there was no client to take
    fn sync_steps(&self) -> Option<Result<(), String>> {
        let before = self.read_copy().ok();
        let out = self.sync_steps_inner();
        if let (Some(before), Ok(after)) = (before, self.read_copy()) {
            self.refreshed(&before, after);
        }
        out
    }

    // After a sync, behind the window: the services whose files changed
    // noted for it (it reads them again), and the small files screens draw
    // from that are not on the device yet read now, on the read copy, so
    // they are kept (storage's `keep_prefixes`) and the next screen reads
    // them from here
    fn refreshed(&self, before: &Client, after: Arc<Client>) {
        let old: std::collections::HashMap<String, _> =
            before.list().into_iter().map(|l| (l.name, l.version)).collect();
        let mut services = std::collections::BTreeSet::new();
        let new = after.list();
        let gone = old.len() + new.iter().filter(|l| !old.contains_key(&l.name)).count() != new.len();
        for l in new.iter().filter(|l| old.get(&l.name) != Some(&l.version)) {
            services.extend(crate::reads::services_of(&l.name));
        }
        if gone {
            services.extend(["files", "home"]);
        }
        if !services.is_empty() {
            self.changed.lock().unwrap_or_else(|e| e.into_inner()).extend(services);
        }
        std::thread::spawn(move || {
            keep_missing(&after);
        });
    }

    fn sync_steps_inner(&self) -> Option<Result<(), String>> {
        self.net.probe();
        let reading_only = self.bound().is_some() && self.require_account_purpose(commonty_accounts_core::policy::Purpose::ContentWrite).is_err();
        self.content_ok.store(!reading_only, std::sync::atomic::Ordering::SeqCst);
        let took = self.with_client_away(|client| {
            if self.bound().is_some() {
                client.set_reading_only(reading_only);
            }
            client.sync_take()
        })?;
        match took {
            Ok(t) => {
                if let Some(Err(e)) = self.with_client_away(|client| client.sync_finish(t)) {
                    eprintln!("sync: {e}");
                }
            }
            Err(e) => eprintln!("sync: {e}"),
        }
        self.with_client_away(|client| self.after_sync(client))
    }

    // what a sync does once the catalogs are in, with the client
    fn after_sync(&self, client: &mut Client) -> Result<(), String> {
        // apps turned on or off on another device, and this one's to keep
        self.sync_apps(client);
        // the account the boxes hold dropped this device: it was revoked
        let me = client.device_key().public();
        let by_recovery = client.access().signer.public() == client.account().root();
        if client.account().member(&me).is_none() && !by_recovery {
            // its notify key and every preview key go with it
            #[cfg(target_os = "android")]
            crate::notify::forget();
            return Err("this device was removed from the account".into());
        }
        // boxes another device added, the fleet's new ones, and this
        // device's own key once listed
        self.learn_boxes(client);
        self.net.connect(client);
        crate::plans::renew(self, client);
        // following the boxes as connected now: signals from here on
        // the fallback socket goes only to the configured storage Worker,
        // never to an address the catalog names
        let storage = self.cfg.storage_url.clone();
        #[cfg(target_os = "android")]
        {
            // the notify-only key for this device key, its previews' keys as
            // followed now, and the handle the storage Worker seals both in
            let settings = self.settings();
            let notify = crate::notify::refresh(&me, &|s| settings.preview_on(s), &self.feed.readers());
            if let Some(handle) = crate::feed::push_handle(&self.dir, storage.as_deref(), client.device_key(), notify.as_deref()) {
                self.feed.set_push(handle);
            }
        }
        self.feed.follow(self.net.feed_transport(), self.net.feed_boxes(), storage, client);
        self.privnet_turn(client);
        // boxes taken off the account: this owner's pieces move off them
        crate::boxes::settle(client);
        if client.account().member(&me).is_some() {
            let left = leftover_keys(&self.storage_dir());
            if !left.is_empty() {
                eprintln!(
                    "no longer used, remove them (app/NOTES.md): {}",
                    left.join(", ")
                );
            }
        }
        Ok(())
    }

    /// The keeper of the private networks' records, made once with the
    /// fleet's signers
    pub(crate) fn privnet_keeper(&self) -> Option<Arc<commonty_network::kept::Keeper>> {
        let fleet = crate::privnet::control_key();
        let signers = crate::privnet::signers(self.cfg.owner, &self.cfg.admins, self.cfg.names_key, fleet.as_deref());
        self.privnet.keeper(&self.dir, signers)
    }

    /// The private networks after each sync: the keeper made with the
    /// fleet's signers, the guests ledger read when due, what this device
    /// reads offered to its box, and the router on the transport following
    fn privnet_turn(&self, client: &Client) {
        let Some(keeper) = self.privnet_keeper() else { return };
        self.feed.set_keeper(Some(keeper.clone()));
        if let Ok(users) = self.users() {
            // the boxes' copy of the users log, read beside the Worker and
            // alone while it cannot be reached
            users.set_copy(keeper.clone());
            // a guest's ledger comes with its steps and from its box: the
            // users Worker reads it to members' devices only
            if self.privnet.ledger_due() && !self.bound().is_some_and(|b| b.guest) {
                let device = client.device_key();
                match self.account_key().and_then(|a| users.guests_ledger(&a, &crate::signin::Speak(device.as_ref()))) {
                    Ok(v) => self.privnet.set_ledger(&v, true),
                    Err(_) => self.privnet.ledger_tried(),
                }
            }
            self.feed.offer(self.privnet.offered(&users.records(), users.signed_head(), &users.access_held()));
        }
        self.privnet.run(self.net.router());
    }

    /// While unlocked, a sync every few minutes and at once on a new
    /// network (core::sync); a device dropped from the account locks. True
    /// when it synced
    pub fn sync_if_due(&self, network: Option<String>) -> bool {
        let changed = {
            let inner = self.inner();
            if inner.client.is_none() || !inner.lock.is_unlocked() {
                return false;
            }
            let changed = inner.network != network;
            // a different wait after each sync, so devices do not sync together
            let jitter = inner.synced.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
            let in_front = self.in_front.load(std::sync::atomic::Ordering::SeqCst);
            let following = self.feed.following().is_some();
            let quiet = commonty_storage_net::relay_budget::quiet_now();
            if !commonty_app_core::sync::turn(inner.synced, now(), true, in_front, changed, jitter, following, quiet).sync {
                return false;
            }
            changed
        };
        if changed {
            self.net.reset();
        }
        // tried before the client is held: the window waits on no away box
        self.net.probe();
        // the client out while it syncs: the window's status never waits on it
        // background work: through the Cloudflare relay only within its
        // budget, and not at all while the fleet is quiet (relay_budget.rs)
        let Some(result) = commonty_storage_net::relay_budget::background(|| self.sync_steps()) else {
            return false;
        };
        {
            let mut inner = self.inner();
            inner.synced = now();
            inner.network = network;
        }
        if let Err(e) = result {
            eprintln!("{e}");
            self.lock(Why::Asked);
        }
        // Passwords' open index reads its records again (passwords.md, Push)
        self.passwords.synced();
        // a replaced recovery key still to tell the users service
        let _ = self.send_root_step();
        self.send_users_pending();
        // a removal of a vouched device asked without one: cancelled
        self.contest_after_sync();
        if crate::org::ORGANISATIONS {
            if let Err(error) = self.shared_maintenance() { eprintln!("shared sync: {error}"); }
        }
        true
    }

    /// A signal from the box followed (feed.rs): what changed synced at
    /// once, mail taken in, the window told. Only while unlocked; a sync
    /// already under way is waited for, and covers it. True when it synced.
    /// `taken`: called once what changed is taken in and readable, before it
    /// is saved and told to the boxes (`Client::sync_take`), so the window
    /// draws it without waiting for the disk
    pub fn sync_on_signal(&self, p: &crate::feed::Pending, taken: &dyn Fn()) -> bool {
        if !p.any() || !self.is_unlocked_now() {
            return false;
        }
        // a signal of shared spaces only leaves this account's own alone
        let own = p.gap || p.topics.iter().any(|t| *t != commonty_feed::Topic::Shared as u8) || p.shared.is_empty();
        if own {
            let Some(took) = commonty_storage_net::relay_budget::background(|| self.with_client_away(|client| client.sync_take())) else {
                return false;
            };
            match took {
                Ok(t) => {
                    taken();
                    // what changed read by plans from here on (plans.rs)
                    let finished = self.with_client_away(|client| {
                        let r = client.sync_finish(t);
                        crate::plans::renew(self, client);
                        r
                    });
                    if let Some(Err(e)) = finished {
                        eprintln!("sync on a signal: {e}");
                    }
                }
                Err(e) => eprintln!("sync on a signal: {e}"),
            }
        }
        // an album read again into Photos' cache; a shared library or
        // repository is read when its screen looks again
        for prefix in &p.shared {
            let Some(ns) = crate::feed::shared_namespace(prefix).filter(|n| n.service == "photos") else { continue };
            if let Err(e) = self.shared_album_changed(&ns) {
                eprintln!("shared album on a signal: {e}");
            }
        }
        // Passwords' open index reads its records again (passwords.md, Push)
        if own {
            self.passwords.synced();
        }
        // the account moved: everything a full sync does; a device the
        // account dropped locks at once
        if p.has(commonty_feed::Topic::Account) {
            if let Some(Err(e)) = self.sync_steps() {
                eprintln!("{e}");
                self.lock(Why::Asked);
            }
        }
        true
    }

    fn is_unlocked_now(&self) -> bool {
        let inner = self.inner();
        inner.client.is_some() && inner.lock.is_unlocked()
    }

    /// Settings, This device: the device key kept under a new PIN, while
    /// unlocked; the key and everything it opens stay as they are
    pub fn change_pin(&self, now: &str, new: &str) -> Result<(), String> {
        let me = self.with_client(|c| Ok(c.device_key().public()))?;
        crate::devkey::change_pin(self.store.as_ref(), now, new, &me)
    }

    /// An idle lock found by a tick: what `lock` does, under the state's
    /// lock already held, the transport (and its copy of the key) closed
    fn locked_now(&self, inner: &mut Inner, why: Option<Why>) {
        let locked = why.is_some();
        inner.locked(why);
        if locked {
            self.views.forget();
            self.passwords.locked();
            crate::photos::forget_keys(&self.dir);
            crate::movies::forget_keys(&self.dir);
            crate::computers::forget_key(&self.dir);
            crate::plans::forget(&self.dir);
            self.feed.stop();
            self.privnet.stop();
            self.net.stop_transport(inner.lock.epoch());
        }
    }

    /// Locked: programs are cut off at once (`session` says locked from
    /// now on), and the key goes as soon as a request under way lets go
    pub fn lock(&self, why: Why) {
        use std::sync::atomic::Ordering;
        self.locking.fetch_add(1, Ordering::SeqCst);
        self.seen_session.store(0, Ordering::SeqCst);
        let mut inner = self.inner();
        let why = inner.lock.lock(why);
        inner.locked(why);
        self.views.forget();
        // where Photos' and Movies' files are, with their keys: gone with the lock
        crate::plans::forget(&self.dir);
        crate::computers::forget_key(&self.dir);
        self.passwords.locked();
        let epoch = inner.lock.epoch();
        self.seen_session.store(0, Ordering::SeqCst);
        drop(inner);
        self.feed.stop();
        self.privnet.stop();
        self.net.stop_transport(epoch);
        crate::photos::forget(self);
        crate::movies::forget(self);
        // the users service's way for git held this device's key
        commonty_git::order::clear();
        self.locking.fetch_sub(1, Ordering::SeqCst);
    }

    /// Unlocked now, without locking for idleness first (the idle tick does)
    #[cfg(target_os = "android")]
    pub fn is_unlocked(&self) -> bool {
        self.inner().lock.is_unlocked()
    }

    pub fn activity(&self) {
        // a page's own timers keep calling while the phone shows something
        // else: only the person, in front, keeps the app unlocked
        #[cfg(target_os = "android")]
        if !crate::android::in_front() {
            return;
        }
        let mut inner = self.inner();
        let why = inner.lock.activity(now());
        self.locked_now(&mut inner, why);
    }

    /// Lock if idle too long; true when this locked it
    pub fn tick(&self) -> bool {
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        why.is_some()
    }

    /// Both read and write requests recheck after waiting for the state. A
    /// lock request must take precedence over work queued behind another call;
    /// crossing the idle deadline while queued also drops the client first.
    /// `wait`: the most to wait for the client while it is out on a sync
    /// (None: as long as it takes, for the device's own background work)
    pub(crate) fn client_inner(&self, wait: Option<std::time::Duration>) -> Result<std::sync::MutexGuard<'_, Inner>, String> {
        use std::sync::atomic::Ordering;
        if self.locking.load(Ordering::SeqCst) > 0 {
            return Err("locked".into());
        }
        #[cfg(test)]
        {
            let pause = self.before_client_lock.lock().unwrap().clone();
            if let Some(pause) = pause {
                pause.wait();
                pause.wait();
            }
        }
        let mut inner = self.inner();
        // the client out on the network: wait for it, not for a lock, and
        // on the window's path not past `wait`
        let began = std::time::Instant::now();
        if inner.away {
            inner.writers += 1;
        }
        let counted = inner.away;
        #[cfg(test)]
        if counted {
            self.client_waits.fetch_add(1, Ordering::SeqCst);
        }
        while inner.away && self.locking.load(Ordering::SeqCst) == 0 {
            match wait {
                None => inner = self.back.wait(inner).unwrap_or_else(|e| e.into_inner()),
                Some(most) => {
                    let left = most.saturating_sub(began.elapsed());
                    if left.is_zero() {
                        inner.writers -= 1;
                        drop(inner);
                        self.back.notify_all();
                        return Err(BUSY.into());
                    }
                    inner = self.back.wait_timeout(inner, left).unwrap_or_else(|e| e.into_inner()).0;
                }
            }
        }
        if counted {
            inner.writers -= 1;
            // the sync's next step may be waiting on the last of us
            self.back.notify_all();
        }
        if self.locking.load(Ordering::SeqCst) > 0 {
            return Err("locked".into());
        }
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if !commonty_agent::server::request_authorized() {
            return Err("the program's authorization ended".into());
        }
        Ok(inner)
    }

    /// Unlocked now, without waiting for the client (out on a sync, or a
    /// save writing to disk): what reads from this device's own copies ask
    /// first. The sitting as `session` reads it, never held up
    pub(crate) fn unlocked_here(&self) -> Result<(), String> {
        if self.session().is_none() {
            return Err("locked".into());
        }
        if !commonty_agent::server::request_authorized() {
            return Err("the program's authorization ended".into());
        }
        Ok(())
    }

    /// Whether the uploader runs
    pub fn uploading() -> bool {
        UPLOADING.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Sealed bundles up to the boxes one at a time, the client held only
    /// between the steps (storage's upload.rs), so reads and saves never
    /// wait on an upload; a sync leaves them to this. One runs at a time,
    /// while unlocked; a box away is tried again later, longer each time
    pub fn upload_loop(&self) {
        use std::sync::atomic::Ordering;
        if UPLOADING.swap(true, Ordering::SeqCst) {
            return;
        }
        struct Off;
        impl Drop for Off {
            fn drop(&mut self) {
                UPLOADING.store(false, Ordering::SeqCst);
            }
        }
        let _off = Off;
        let mut wait = 0u64;
        // the bundle that last failed: the next try is the one after it
        let mut failed: Option<[u8; 32]> = None;
        // cached bundles found not whole on the boxes, and when: asked again later
        let mut unsure: std::collections::HashMap<[u8; 32], std::time::Instant> = Default::default();
        loop {
            if crate::testexit::stopping() {
                return;
            }
            let Ok((job, waiting)) = self.with_client_mut_bg(|c| {
                c.upload_elsewhere = true;
                Ok((c.take_upload_after(failed.as_ref()), c.waiting_uploads()))
            }) else {
                return;
            };
            UPLOADS.lock().unwrap_or_else(|e| e.into_inner()).waiting = waiting;
            let Some(job) = job else {
                self.reclaim_cache(&mut unsure);
                std::thread::sleep(std::time::Duration::from_secs(5));
                continue;
            };
            let bundle = job.bundle();
            let step = || -> Result<(), String> {
                let p = job.prepare().map_err(|e| e.to_string())?;
                if !self.with_client_mut_bg(|c| c.start_upload(&p).map_err(|e| e.to_string()))? {
                    return Ok(());
                }
                p.send().map_err(|e| e.to_string())?;
                for w in self.with_client_mut_bg(|c| c.finish_upload(p).map_err(|e| e.to_string()))? {
                    eprintln!("upload: {w}");
                }
                Ok(())
            };
            match step() {
                Ok(()) => {
                    wait = 0;
                    failed = None;
                    self.reclaim_cache(&mut unsure);
                    UPLOADS.lock().unwrap_or_else(|e| e.into_inner()).error = None;
                }
                Err(e) => {
                    eprintln!("upload: {e}");
                    self.upload_log(&e);
                    UPLOADS.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e.clone());
                    failed = Some(bundle);
                    wait = commonty_app_core::sync::next_wait(wait);
                    std::thread::sleep(std::time::Duration::from_secs(wait));
                }
            }
        }
    }

    // Bundles Stored on the boxes leave this device's cache once every piece
    // is checked there (storage's direct.rs, `Cached`): the client held only
    // to list them and to let each go, never while a box is asked. Never
    // one that is not Stored. A few at a time, so uploads go on
    fn reclaim_cache(&self, unsure: &mut std::collections::HashMap<[u8; 32], std::time::Instant>) {
        const AGAIN: std::time::Duration = std::time::Duration::from_secs(3600);
        let Ok(cached) = self.with_client(|c| Ok(c.cached_stored())) else { return };
        // dropped by the client itself: a copy may be older than it
        unsure.retain(|_, at| at.elapsed() < AGAIN);
        let todo: Vec<_> = cached.into_iter().filter(|c| !unsure.contains_key(&c.bundle)).take(32).collect();
        for c in todo {
            if crate::testexit::stopping() || self.session().is_none() { return; }
            if !c.stored_safely() {
                unsure.insert(c.bundle, std::time::Instant::now());
                continue;
            }
            let _ = self.with_client_home(|cl| Ok(cl.drop_cached(&c)));
        }
    }

    // the uploader's errors, kept beside the device's files (the app's own
    // output goes nowhere when it is started from the desktop): the newest
    // last, the file started again past 256 KB
    fn upload_log(&self, e: &str) {
        use std::io::Write;
        let path = self.dir.join("upload.log");
        let fresh = std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 << 10);
        let f = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&path);
        if let Ok(mut f) = f {
            let _ = writeln!(f, "{} {e}", now());
        }
    }

    /// A read: `f` on the client's newest read copy (reads.rs), never
    /// waiting for the client, a sync, an upload or a save, and never
    /// holding the device's state. A copy writes nothing beside the catalog;
    /// what must change the client goes through `with_client_mut` or
    /// `with_client_home`
    pub(crate) fn with_client<T>(&self, f: impl FnOnce(&Client) -> Result<T, String>) -> Result<T, String> {
        let c = self.read_copy()?;
        f(&c)
    }

    /// The read copy of this sitting, at once; locked when there is none
    pub(crate) fn read_copy(&self) -> Result<Arc<Client>, String> {
        let epoch = self.session().ok_or("locked")?;
        if !commonty_agent::server::request_authorized() {
            return Err("the program's authorization ended".into());
        }
        self.views.take(epoch).ok_or_else(|| "locked".into())
    }

    /// A file's bytes for a screen: one saved while the client was out from
    /// memory, else from the read copy (kept small files from the device,
    /// others from the nearest box), waited for at most READ_DEADLINE
    pub(crate) fn get_file(&self, name: &str) -> Result<Vec<u8>, String> {
        let c = self.read_copy()?;
        if let Some(b) = self.views.written(name) {
            return Ok(b.as_ref().clone());
        }
        // on this device: read here, no thread and no deadline to wait out
        if c.is_here(name) {
            return c.get(name).map_err(|e| e.to_string());
        }
        let name = name.to_string();
        crate::reads::within(crate::reads::READ_DEADLINE, move || c.get(&name).map_err(|e| e.to_string()))
    }

    /// Whether `name` is a file now, as `get_file` would read it (None: not found)
    pub(crate) fn file_exists(&self, name: &str) -> Result<bool, String> {
        let c = self.read_copy()?;
        if self.views.written(name).is_some() {
            return Ok(true);
        }
        match c.resolve(name) {
            Ok(_) => Ok(true),
            Err(commonty_storage::Error::NotFound(_)) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }

    /// A small file saved for a screen, never waiting on a sync: with the
    /// client home, at once; with it out, into the inbox, sealed to the
    /// account (it survives the app quitting, and the next unlock takes it
    /// in), read back from memory and taken in when the client is back
    pub(crate) fn save_file(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        use std::sync::atomic::Ordering;
        if self.locking.load(Ordering::SeqCst) > 0 {
            return Err("locked".into());
        }
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if !inner.lock.is_unlocked() || !commonty_agent::server::request_authorized() {
            return Err("locked".into());
        }
        let epoch = inner.lock.epoch();
        if let Some(c) = inner.client.as_mut() {
            c.put(name, bytes).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())?;
            self.views.changed(c, epoch);
            return Ok(());
        }
        if !inner.away {
            return Err("locked".into());
        }
        // only plain screen state waits in the inbox: anything else (keys,
        // counters, grants, records of who may do what) goes straight into
        // the client, waited for one step at most
        if !crate::reads::deferrable(name) {
            drop(inner);
            return self.with_client_mut(|c| {
                c.put(name, bytes).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            });
        }
        inbox::save_locked(&self.storage_dir(), name, bytes, now()).map_err(|e| e.to_string())?;
        self.views.wrote(name, bytes.to_vec());
        Ok(())
    }

    /// The client itself, for what writes beside the catalog through `&Client`
    /// (boxes' records, the cache): waited for at most WRITE_WAIT while a
    /// sync has it
    pub(crate) fn with_client_home<T>(&self, f: impl FnOnce(&Client) -> Result<T, String>) -> Result<T, String> {
        let inner = self.client_inner(Some(crate::reads::WRITE_WAIT))?;
        match &inner.client {
            Some(c) if inner.lock.is_unlocked() => f(c),
            _ => Err("locked".into()),
        }
    }

    pub fn things(&self) -> Result<Vec<Thing>, String> {
        if let Some(record) = self.settings().space {
            return self.shared_things(&record);
        }
        self.personal_things()
    }

    pub(crate) fn personal_things(&self) -> Result<Vec<Thing>, String> {
        self.with_client(|c| {
            Ok(c.list()
                .into_iter()
                // the inbox's own files show in the inbox, the app's own
                // settings nowhere
                .filter(|l| !l.name.starts_with("mail/") && !l.name.starts_with(commonty_app_core::apps::FOLDER))
                .map(|l| Thing {
                    namespace: None,
                    name: l.name,
                    size: l.size,
                    time: l.time,
                })
                .collect())
        })
    }

    /// Everything in the account, downloaded into a new folder in `dir`
    /// (accounts.md, Closing an account): every file as it is now, its mail
    /// and photos included, each under its own path. Only while closed
    /// (require_closed): reading is all it does. Returns the folder and how many files.
    // Android has no folder picker for it yet (commands.rs)
    #[cfg(not(target_os = "android"))]
    pub fn export_to(&self, dir: &std::path::Path) -> Result<(std::path::PathBuf, usize), String> {
        self.require_closed()?;
        let username = self.bound().map(|b| b.username).unwrap_or_else(|| "account".into());
        let mut to = dir.join(format!("commonty-{username}"));
        let mut n = 1;
        while to.exists() {
            n += 1;
            to = dir.join(format!("commonty-{username}-{n}"));
        }
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        let count = self.with_client(|c| {
            let mut count = 0;
            for l in c.list() {
                // a name is a path of plain parts: nothing climbs out of the folder
                let parts: Vec<&str> = l.name.split('/').collect();
                if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains('\\') || p.contains(':')) {
                    continue;
                }
                let bytes = c.get(&l.name).map_err(|e| format!("{}: {e}", l.name))?;
                let file = parts.iter().fold(to.clone(), |p, part| p.join(part));
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
                count += 1;
            }
            Ok(count)
        })?;
        Ok((to, count))
    }

    pub fn view(&self, name: &str) -> Result<View, String> {
        if self.settings().space.is_some() {
            return self.shared_view(name, None);
        }
        let bytes = self.get_file(name)?;
        Ok(commands::view(name, &bytes))
    }

    /// Saving while locked (docs/design/app.md, Using it): a new file is
    /// sealed to the account's public key for the current generation, which
    /// needs no secret, and nothing is read until unlocked (storage's
    /// inbox.rs); unlocked, it is saved at once. For synced folders and
    /// photo backup; never a window command
    #[allow(dead_code)]
    pub fn save_locked(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        if let Some(record) = self.settings().space {
            // This API is used by local capture/sync while locked, not by an
            // untrusted window upload command. A sealed intent grants nothing;
            // current device/account/ACL/MLS policy is checked on replay.
            if self.session().is_none() { return self.queue_shared_file(&record, path, bytes); }
            return self.shared_save_file(&record, path, bytes);
        }
        // Local encrypted capture is always possible, even offline or banned.
        // Only fresh permitted content may leave the device; otherwise it stays
        // in the sealed inbox and unlock will recheck before replaying it.
        let unlocked = self.inner().lock.is_unlocked();
        let upload = unlocked && self.require_account_purpose(commonty_accounts_core::policy::Purpose::ContentWrite).is_ok();
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        if upload && self.locking.load(std::sync::atomic::Ordering::SeqCst) == 0 && inner.lock.is_unlocked() {
            let epoch = inner.lock.epoch();
            if let Some(c) = inner.client.as_mut() {
                c.put(path, bytes).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())?;
                self.views.changed(c, epoch);
                return Ok(());
            }
        }
        inbox::save_locked(&self.storage_dir(), path, bytes, now())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// The sitting while unlocked (the lock's epoch), None while locked: a
    /// program is served only within the sitting it was allowed in
    /// Never waits on a request under way: then it answers as last read,
    /// and locked once a lock is asked for
    pub fn session(&self) -> Option<u64> {
        use std::sync::atomic::Ordering;
        if self.locking.load(Ordering::SeqCst) > 0 {
            return None;
        }
        let mut inner = match self.inner.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                return self.seen_session.load(Ordering::SeqCst).checked_sub(1);
            }
        };
        let why = inner.lock.tick(now());
        self.locked_now(&mut inner, why);
        // the client out on the network (after an unlock, a sync) is still
        // this sitting's: a program's call waits for it, it is not locked out
        let s = (inner.lock.is_unlocked() && (inner.client.is_some() || inner.away)).then(|| inner.lock.epoch());
        if self.locking.load(Ordering::SeqCst) > 0 {
            return None;
        }
        // stored while the state is held: a lock that comes after resets it
        self.seen_session.store(s.map_or(0, |e| e + 1), Ordering::SeqCst);
        drop(inner);
        s
    }

    /// Developer settings on or off, kept; only agent.rs, after the PIN
    pub(crate) fn set_developer(&self, on: bool) -> Result<(), String> {
        self.change_settings(|s| s.developer = on)
    }

    /// Developer settings' service switches (cli.md), kept; only agent.rs
    pub(crate) fn set_services(&self, on: Option<Vec<String>>) -> Result<(), String> {
        self.change_settings(|s| s.services = on)
    }

    pub(crate) fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut inner = self.inner();
        let mut next = inner.settings.clone();
        change(&mut next);
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        fs::write(self.dir.join("settings.json"), bytes).map_err(|e| e.to_string())?;
        inner.settings = next.clone();
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    /// Settings, Passwords (docs/design/passwords.md): what this device's
    /// Bitwarden server is doing, and setting it up, trusting its
    /// authority, turning it on and off, removing it
    pub fn passwords(&self, action: &serde_json::Value) -> Result<serde_json::Value, String> {
        let p = &self.passwords;
        let minutes = self.settings().passwords_minutes;
        let view = |p: &commonty_passwords::Passwords, on: bool| -> Result<serde_json::Value, String> {
            let mut v = serde_json::to_value(p.status()).map_err(|e| e.to_string())?;
            v["on"] = serde_json::json!(on);
            v["minutes"] = serde_json::json!(minutes);
            v["icons"] = serde_json::json!(self.settings().passwords_icons);
            Ok(v)
        };
        let follow = |p: &commonty_passwords::Passwords| if self.session().is_some() { p.unlocked() } else { p.locked() };
        match action["do"].as_str() {
            Some("status") => view(p, self.settings().passwords),
            Some("turn") => {
                let on = action["on"].as_bool().ok_or("on or off")?;
                if on && !commonty_passwords::SUPPORTED {
                    return Err("Passwords is not on this system yet".into());
                }
                self.change_settings(|s| s.passwords = on)?;
                if on {
                    p.start_if_set_up();
                } else {
                    p.stop();
                }
                follow(p);
                view(p, on)
            }
            Some("setUp" | "trust" | "remove" | "approve" | "authorityFile" | "unlock") if !self.settings().passwords => Err("turn Passwords on first".into()),
            Some("setUp") => {
                p.set_up()?;
                follow(p);
                view(p, true)
            }
            Some("trust") => {
                p.trust()?;
                view(p, true)
            }
            // the Passwords screen: its unlock, then its reads and writes
            Some("unlock") => {
                self.passwords_unlock(action["pin"].as_str())?;
                view(p, true)
            }
            Some("items" | "save" | "trash" | "purge" | "folder" | "deleteFolder") => {
                p.api().ok_or("the app is still starting")?.screen(action)
            }
            // the PIN step for a Bitwarden app's sign-in, asked in the window
            Some("approve") => {
                let id = action["id"].as_str().ok_or("which sign-in")?;
                self.passwords_approve(id, action["pin"].as_str())?;
                view(p, true)
            }
            Some("refuse") => {
                let api = p.api().ok_or("the app is still starting")?;
                api.refuse(action["id"].as_str().ok_or("which sign-in")?);
                view(p, true)
            }
            Some("signOut") => {
                let api = p.api().ok_or("the app is still starting")?;
                api.sign_out(action["session"].as_str().ok_or("which app")?);
                view(p, true)
            }
            Some("close") => {
                p.close();
                view(p, true)
            }
            // the authority as a file, for the command line client
            // (NODE_EXTRA_CA_CERTS): where it was saved
            Some("authorityFile") => {
                let pem = p.authority_pem().ok_or("Passwords is not set up on this device")?;
                let file = self.dir.join("loopback").join("authority.pem");
                fs::write(&file, pem).map_err(|e| e.to_string())?;
                let mut v = view(p, true)?;
                v["file"] = file.display().to_string().into();
                Ok(v)
            }
            Some("remove") => {
                p.remove()?;
                view(p, true)
            }
            _ => Err("no such Passwords action".into()),
        }
    }

    /// The account's apps, this device's copy (apps.rs); only apps.rs
    pub(crate) fn keep_apps(&self, apps: commonty_app_core::apps::Choices) -> Result<(), String> {
        let mut inner = self.inner();
        if inner.settings.apps == apps {
            return Ok(());
        }
        let mut next = inner.settings.clone();
        next.apps = apps;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        fs::write(self.dir.join("settings.json"), bytes).map_err(|e| e.to_string())?;
        inner.settings = next.clone();
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    /// Home's order, this device's copy (apps.rs); only apps.rs
    pub(crate) fn keep_order(&self, order: commonty_app_core::apps::Order) -> Result<(), String> {
        let mut inner = self.inner();
        if inner.settings.home_order == order {
            return Ok(());
        }
        let mut next = inner.settings.clone();
        next.home_order = order;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        fs::write(self.dir.join("settings.json"), bytes).map_err(|e| e.to_string())?;
        inner.settings = next.clone();
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    pub fn set_setting(&self, name: &str, value: &serde_json::Value) -> Result<Settings, String> {
        let mut inner = self.inner();
        let mut next = inner.settings.clone();
        next.set(name, value)?;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        fs::write(self.dir.join("settings.json"), bytes).map_err(|e| e.to_string())?;
        inner.lock.set_idle_minutes(next.idle_minutes);
        inner.settings = next.clone();
        *self.settings_copy.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
        drop(inner);
        // a service's previews turned on or off: its keys in or out of the store
        #[cfg(target_os = "android")]
        if name == "previews" {
            crate::notify::again(&|s| next.preview_on(s), &self.feed.readers());
        }
        Ok(next)
    }
}

/// The app's storage folder, inside its data folder. Not `storage`: on
/// Linux that is where WebKitGTK keeps the window's own storage
pub const STORAGE: &str = "commonty";
/// where a device set up again makes its storage, until it is signed in
pub const AGAIN: &str = "again";
/// this device's public key, hex, as it last opened (account.rs, sign_in_again)
pub const DEVICE_PUBLIC: &str = "device-public";

/// What storage keeps in its folder, by name (storage's client.rs, inbox.rs)
const STORAGE_FILES: &[&str] = &[
    "catalog", "log", "account", "inbox-key", "local-key", "inbox", "cache", "where",
    "worker-key", "resync", "bindings.json", "joining", "join-key", "key",
    "recovery-pending", "device-key", "ring",
];

/// An earlier build kept storage's files in `storage`, beside WebKitGTK's:
/// each of them is moved (renamed, never copied or deleted) into the app's
/// own folder, once, and only when that folder has no catalog yet
pub fn move_storage(dir: &Path) {
    let (old, new) = (dir.join("storage"), dir.join(STORAGE));
    if !old.join("catalog").exists() || new.join("catalog").exists() {
        return;
    }
    if let Err(e) = fs::create_dir_all(&new) {
        eprintln!("the storage folder could not be made: {e}");
        return;
    }
    for f in STORAGE_FILES {
        let (from, to) = (old.join(f), new.join(f));
        if from.exists() && !to.exists() {
            if let Err(e) = fs::rename(&from, &to) {
                eprintln!("{} not moved: {e}", from.display());
            }
        }
    }
}

/// Key files of earlier builds and of the time before per-device keys,
/// which nothing reads once the account lists this device's own key
pub fn leftover_keys(storage: &Path) -> Vec<String> {
    ["key", "recovery-pending", "device-key", "ring"]
        .into_iter()
        .filter(|f| storage.join(f).exists())
        .map(|f| storage.join(f).display().to_string())
        .collect()
}

/// The small files screens draw from that are not on the device yet, read
/// (so kept) on a read copy; stops at once when the device locks (the
/// copy's sitting is revoked). How many were read
fn keep_missing(after: &Client) -> usize {
    let mut read = 0;
    for name in after.kept_missing() {
        if after.is_revoked() {
            break;
        }
        match after.get(&name) {
            Ok(_) => read += 1,
            Err(e) => eprintln!("{name} not kept on this device yet: {e}"),
        }
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_keystore::FileStore;
    use commonty_storage::keys::Keys;

    // an app folder as a device from before per-device keys left it
    fn old_device(dir: &Path) -> Keys {
        old_device_with(dir, None)
    }

    // the same, with a box: a folder here, as the storage command adds one
    fn old_device_with(dir: &Path, box_dir: Option<&Path>) -> Keys {
        let storage = dir.join("storage");
        let keys = Keys::generate().unwrap();
        let mut c = Client::create(&storage, "phone", keys.clone()).unwrap();
        if let Some(b) = box_dir {
            c.add_box(b, "r", "h", "box").unwrap();
        }
        c.put("notes.txt", b"kept").unwrap();
        c.save().unwrap();
        drop(c);
        for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
            let _ = fs::remove_file(storage.join(f));
        }
        fs::write(storage.join("key"), keys.master()).unwrap();
        keys
    }

    // the live storage Worker is never asked: its signed box list would add
    // the fleet's real boxes to the device under test. The PIN file's Argon2
    // is cheap here (the key store's own tests hold the real cost): at the
    // real 128 MiB, the unlocks of the tests side by side took 4 to 6 s on a
    // macos-15-intel runner, and the unlock timings measured that, not boxes
    fn device(dir: &Path) -> Device {
        let mut cfg = Config::from_fleet();
        cfg.storage_url = None;
        cfg.storage_key = None;
        Device::with_parts(
            dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            cfg,
            commonty_app_authn::security_key(),
            commonty_app_authn::native_passkey(),
        )
    }

    #[test]
    fn pending_lock_refuses_queued_reads_and_writes() {
        use std::sync::atomic::Ordering;
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        // a read queues behind nothing: with a lock pending it is refused at once
        d.locking.fetch_add(1, Ordering::SeqCst);
        {
            let _held = d.inner();
            let began = std::time::Instant::now();
            assert_eq!(d.with_client(|_| Ok("ran")), Err("locked".into()));
            assert!(began.elapsed() < std::time::Duration::from_millis(50));
        }
        d.locking.fetch_sub(1, Ordering::SeqCst);
        // what does queue on the state: a change, and a call that needs the
        // client itself
        for home in [false, true] {
            let pause = Arc::new(std::sync::Barrier::new(2));
            *d.before_client_lock.lock().unwrap() = Some(pause.clone());
            // Another request holds the state while this call passes its
            // initial check. Lock's pending flag is set before it can acquire
            // the mutex, exactly the window while lock() waits for that state.
            let held = d.inner();
            let queued = d.clone();
            let waiter = std::thread::spawn(move || {
                if home {
                    queued.with_client_home(|_| Ok("ran"))
                } else {
                    queued.with_client_mut(|_| Ok("ran"))
                }
            });
            pause.wait();
            d.locking.fetch_add(1, Ordering::SeqCst);
            pause.wait();
            drop(held);
            assert_eq!(waiter.join().unwrap(), Err("locked".into()));
            d.locking.fetch_sub(1, Ordering::SeqCst);
            *d.before_client_lock.lock().unwrap() = None;
        }
        assert_eq!(d.with_client(|_| Ok("ran")), Ok("ran"));
        assert_eq!(d.with_client_mut(|_| Ok("ran")), Ok("ran"));
    }

    // Git's reads that need only the device (its home page's list) answer
    // while another call has the client out waiting on the boxes; a lock
    // meanwhile keeps the client from coming back
    #[test]
    fn a_lent_client_holds_nothing_else_up() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let (out, back) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (o, b, lender) = (out.clone(), back.clone(), d.clone());
        let slow = std::thread::spawn(move || lender.with_client_lent(|_| {
            o.wait();
            b.wait();
            Ok("synced")
        }));
        out.wait();
        let began = std::time::Instant::now();
        assert_eq!(d.unlocked_now(), Ok(()));
        assert!(d.inner().client.is_none(), "the client is out");
        assert!(began.elapsed() < std::time::Duration::from_millis(100), "answered at once");
        back.wait();
        assert_eq!(slow.join().unwrap(), Ok("synced"));
        assert_eq!(d.with_client(|_| Ok("ran")), Ok("ran"));
        // locked while lent: refused at once, and the client stays gone
        let (out, back) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (o, b, lender) = (out.clone(), back.clone(), d.clone());
        let slow = std::thread::spawn(move || lender.with_client_lent(|_| {
            o.wait();
            b.wait();
            Ok(())
        }));
        out.wait();
        d.lock(Why::Asked);
        assert_eq!(d.unlocked_now(), Err("locked".into()));
        back.wait();
        slow.join().unwrap().unwrap();
        assert!(d.inner().client.is_none());
    }

    // The status, read every few seconds, comes from memory: under a disk
    // kept busy by another thread and a sync behind Home, each read is
    // quick on any machine (2026-12-09: 144 ms on a Windows runner)
    #[test]
    fn the_status_is_read_from_memory_under_load() {
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let _ = d.status();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let busy = {
            let (stop, dir) = (stop.clone(), tmp.path().join("busy"));
            std::thread::spawn(move || {
                std::fs::create_dir_all(&dir).unwrap();
                let block = vec![7u8; 1 << 20];
                let mut i = 0u32;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    let f = dir.join(format!("{}", i % 64));
                    std::fs::write(&f, &block).unwrap();
                    let _ = std::fs::File::open(&f).and_then(|f| f.sync_all());
                    i += 1;
                }
            })
        };
        let behind = {
            let d = d.clone();
            std::thread::spawn(move || d.after_unlock())
        };
        let mut slowest = Duration::ZERO;
        for _ in 0..50 {
            let t = Instant::now();
            assert!(d.status().unlocked);
            slowest = slowest.max(t.elapsed());
            std::thread::sleep(Duration::from_millis(5));
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        busy.join().unwrap();
        behind.join().unwrap();
        assert!(slowest < Duration::from_millis(20), "the slowest status took {slowest:?}");
    }

    #[test]
    fn idle_expiry_refuses_queued_reads_and_writes() {
        // a read queues behind nothing (reads.rs): once the state holder has
        // crossed the idle deadline and let go, the read is refused and the
        // client is gone
        {
            let tmp = tempfile::tempdir().unwrap();
            old_device(tmp.path());
            let d = Arc::new(device(tmp.path()));
            d.unlock(Some("654321")).unwrap();
            assert_eq!(d.with_client(|_| Ok("ran")), Ok("ran"));
            let mut held = d.inner();
            held.lock.set_idle_minutes(1);
            let ticket = held.lock.begin_unlock();
            assert!(held.lock.finish_unlock(ticket, now() - 61));
            drop(held);
            assert_eq!(d.with_client(|_| Ok("ran")), Err("locked".into()));
            assert_eq!(d.get_file("notes.txt"), Err("locked".into()));
            assert!(d.inner().client.is_none());
        }
        for write in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            old_device(tmp.path());
            let d = Arc::new(device(tmp.path()));
            d.unlock(Some("654321")).unwrap();
            let pause = Arc::new(std::sync::Barrier::new(2));
            *d.before_client_lock.lock().unwrap() = Some(pause.clone());
            let mut held = d.inner();
            let queued = d.clone();
            let waiter = std::thread::spawn(move || {
                if write {
                    queued.with_client_mut(|_| Ok("ran"))
                } else {
                    queued.with_client_home(|_| Ok("ran"))
                }
            });
            pause.wait();
            // The holder has crossed the idle deadline before the queued
            // operation acquires the mutex; no background tick runs first.
            held.lock.set_idle_minutes(1);
            let ticket = held.lock.begin_unlock();
            assert!(held.lock.finish_unlock(ticket, now() - 61));
            pause.wait();
            drop(held);
            assert_eq!(waiter.join().unwrap(), Err("locked".into()));
            assert!(d.inner().client.is_none());
        }
    }

    #[test]
    fn unlocks_with_the_key_store_and_saves_while_locked() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        assert!(d.set_up());
        assert!(d.things().is_err());
        assert!(d.unlock(None).is_err(), "the file store wants its PIN");
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
        d.lock(Why::Asked);
        assert!(d.things().is_err());

        // locked: sealed to the account's key, opened at the next unlock
        d.save_locked("photos/a.txt", b"taken while locked").unwrap();
        assert!(d.view("photos/a.txt").is_err());
        assert!(d.unlock(Some("000000")).is_err(), "a wrong PIN opens nothing");
        d.unlock(Some("654321")).unwrap();
        assert_eq!(
            d.view("photos/a.txt").unwrap().text.as_deref(),
            Some("taken while locked")
        );
        // unlocked, it is saved at once
        d.save_locked("photos/b.txt", b"b").unwrap();
        assert_eq!(d.view("photos/b.txt").unwrap().text.as_deref(), Some("b"));

        let storage = tmp.path().join(STORAGE);
        for f in ["device-key", "ring", "recovery-pending"] {
            assert!(!storage.join(f).exists(), "{f} written");
        }
    }

    #[test]
    fn the_pin_changes_while_unlocked_and_the_files_open_with_the_new_one() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        assert_eq!(d.change_pin("654321", "135790").unwrap_err(), "locked");
        d.unlock(Some("654321")).unwrap();
        assert!(d.change_pin("000000", "135790").is_err(), "the current PIN is asked for");
        d.change_pin("654321", "135790").unwrap();
        d.lock(Why::Asked);
        assert!(d.unlock(Some("654321")).is_err(), "the old PIN no longer opens it");
        d.unlock(Some("135790")).unwrap();
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
    }

    #[test]
    fn a_box_is_added_only_unlocked_and_through_the_storage_service() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        assert_eq!(d.add_box("box-7f3a").unwrap_err(), "locked");
        d.unlock(Some("654321")).unwrap();
        // no box reached through the relay: the service is not known yet
        assert!(d.add_box("box-7f3a").unwrap_err().contains("storage service is not known"));
    }

    #[test]
    fn a_revoked_device_no_longer_unlocks() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = device(tmp.path());
        // reaching the box adds this device's own key to the account
        d.unlock(Some("654321")).unwrap();
        assert!(!leftover_keys(&tmp.path().join(STORAGE)).is_empty());
        d.lock(Why::Asked);
        // the recovery key alone revokes it (an old key's holder may): this
        // device, vouched for, does not follow that chain, so it stays able
        // to replace the key, and says the key was used elsewhere
        let mut other = Client::create(&tmp.path().join("other"), "laptop", keys).unwrap();
        other.add_box(&box_dir, "r", "h", "box").unwrap();
        other.sync().unwrap();
        other.revoke("phone").unwrap();
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.with_client(|c| Ok(c.stripped)), Ok(true));
    }

    #[test]
    fn storage_moves_out_of_webkits_folder_and_no_names_stay_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        old_device_with(tmp.path(), Some(&box_dir));
        // WebKitGTK's own, beside it
        fs::write(tmp.path().join("storage/salt"), b"webkit").unwrap();
        fs::create_dir_all(tmp.path().join("storage/origin-folder")).unwrap();
        let d = device(tmp.path());
        let new = tmp.path().join(STORAGE);
        assert!(new.join("catalog").exists() && new.join("key").exists());
        assert!(!tmp.path().join("storage/catalog").exists());
        assert!(tmp.path().join("storage/salt").exists());
        assert!(tmp.path().join("storage/origin-folder").exists());
        assert!(!new.join("salt").exists());

        d.unlock(Some("654321")).unwrap();
        d.save_locked("diary/secret-entry.txt", b"today").unwrap();
        d.lock(Why::Asked);
        d.save_locked("diary/locked-entry.txt", b"tonight").unwrap();
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.view("diary/locked-entry.txt").unwrap().text.as_deref(), Some("tonight"));
        d.lock(Why::Asked);
        let mut files = vec![];
        walk(&new, &mut files);
        for (f, b) in files {
            for n in [&b"notes.txt"[..], b"secret-entry", b"locked-entry", b"diary"] {
                assert!(!b.windows(n.len()).any(|w| w == n), "{f}");
            }
        }
        // a second start moves nothing back or over
        drop(d);
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
    }

    fn walk(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push((p.display().to_string(), fs::read(&p).unwrap()));
            }
        }
    }

    #[test]
    fn syncs_while_unlocked_when_due_and_boxes_away_do_not_stack() {
        use commonty_storage::catalog::BoxRec;
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        // boxes that never answer
        {
            // as an earlier build left it, in the old folder
            let d = tmp.path().join("storage");
            let mut c = Client::open(&d).unwrap();
            for i in 1..=4u8 {
                let key = [i; 32];
                let spec = commonty_storage_net::remote::spec(
                    &key,
                    &[commonty_storage_net::remote::Route::Direct(format!(
                        "http://10.255.255.{i}:9"
                    ))],
                );
                c.cat.boxes.push(BoxRec {
                    place: commonty_storage_net::config::place_id(&key),
                    path: spec,
                    region: "r".into(),
                    home: "h".into(),
                    name: format!("away{i}"),
                });
            }
            c.save().unwrap();
        }
        let d = device(tmp.path());
        let started = std::time::Instant::now();
        d.unlock(Some("654321")).unwrap();
        // one connect timeout (3 s) side by side, not one per box and call
        assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
        assert!(!d.sync_if_due(crate::net::network_now()), "just synced");
        // a new network: at once, and still quick
        let started = std::time::Instant::now();
        assert!(d.sync_if_due(Some("another network".into())));
        assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
        d.lock(Why::Asked);
        assert!(!d.sync_if_due(Some("a third".into())), "locked: nothing");
    }

    // David found unlocking slow (2026-12-07): an unlock waited on every box.
    // Now it waits on the key store and the device's own files; the boxes are
    // tried behind Home, the status answers at once meanwhile, and a read of
    // the files waits for the client rather than finding the app locked
    #[test]
    fn an_unlock_waits_on_no_box() {
        use commonty_storage::catalog::BoxRec;
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        {
            let d = tmp.path().join("storage");
            let mut c = Client::open(&d).unwrap();
            // boxes that never answer: each costs a connect timeout (3 s)
            for i in 1..=4u8 {
                let key = [i; 32];
                let spec = commonty_storage_net::remote::spec(
                    &key,
                    &[commonty_storage_net::remote::Route::Direct(format!("http://10.255.255.{i}:9"))],
                );
                c.cat.boxes.push(BoxRec {
                    place: commonty_storage_net::config::place_id(&key),
                    path: spec,
                    region: "r".into(),
                    home: "h".into(),
                    name: format!("away{i}"),
                });
            }
            c.save().unwrap();
        }
        let d = Arc::new(device(tmp.path()));
        // made once: the first unlock makes the device key
        d.unlock(Some("654321")).unwrap();
        d.lock(Why::Asked);
        let started = Instant::now();
        d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        let opened = started.elapsed();
        assert!(opened < Duration::from_millis(1500), "the unlock took {opened:?}");
        assert!(d.status().unlocked);
        // the boxes behind Home
        let behind = {
            let d = d.clone();
            std::thread::spawn(move || d.after_unlock())
        };
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        assert!(d.status().unlocked);
        assert!(t.elapsed() < Duration::from_millis(100), "the status waited {:?}", t.elapsed());
        // and the sitting is current: a program's call (Developer settings)
        // goes on, waiting for the client, never told the app is locked
        assert!(d.session().is_some(), "a sitting with its client away was taken as locked");
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
        behind.join().unwrap();
        assert!(d.status().unlocked);
        assert!(!d.sync_if_due(crate::net::network_now()), "synced behind Home");
    }

    #[test]
    fn a_device_never_set_up_does_not_unlock() {
        let tmp = tempfile::tempdir().unwrap();
        let d = device(tmp.path());
        assert!(!d.set_up());
        assert!(d.unlock(Some("1")).is_err());
        assert!(d.save_locked("a", b"b").is_err());
    }

    // the client out on a sync until `back` is passed (the sync's thread)
    fn away_until(d: &Arc<Device>) -> (std::thread::JoinHandle<()>, Arc<std::sync::Barrier>) {
        let (out, back) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (o, b, syncing) = (out.clone(), back.clone(), d.clone());
        let t = std::thread::spawn(move || {
            syncing.with_client_away(|_| {
                o.wait();
                b.wait();
            });
        });
        out.wait();
        (t, back)
    }

    // storage.md, Reading on the device: reads never wait on a sync. With
    // the client out on a sync that does not come back, every read answers
    // from the read copy within 50 ms (the model's `read_finishes`,
    // `no_wait_on_sync`)
    #[test]
    fn reads_stay_instant_during_a_sync() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        d.save_file(".commonty/agent/x", b"3").unwrap();
        // each file read once first: what a sync holds up, not the disk's
        // first open (2026-12-21: 208 ms on a Windows runner for four cold
        // reads, its file scanner on the first open)
        type Read<'a> = (&'a str, &'a dyn Fn(&Device));
        let reads: [Read; 4] = [
            ("things", &|d| assert!(d.things().unwrap().iter().any(|t| t.name == "notes.txt"))),
            ("notes.txt", &|d| assert_eq!(d.get_file("notes.txt").unwrap(), b"kept")),
            ("agent/x", &|d| assert_eq!(d.get_file(".commonty/agent/x").unwrap(), b"3")),
            ("view", &|d| assert_eq!(d.view("notes.txt").map(|_| ()), Ok(()))),
        ];
        for (_, read) in &reads {
            read(&d);
        }
        let (sync, back) = away_until(&d);
        assert!(d.inner().client.is_none(), "the client is out");
        for _ in 0..50 {
            for (what, read) in &reads {
                let began = std::time::Instant::now();
                read(&d);
                let took = began.elapsed();
                assert!(took < std::time::Duration::from_millis(50), "reading {what} took {took:?} during a sync");
            }
        }
        back.wait();
        sync.join().unwrap();
    }

    // The same while the uploader holds the client between its steps and an
    // import writes: reads go on the copy, never behind a change in progress
    #[test]
    fn reads_stay_instant_during_an_upload() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        // read once first, as above: the disk's first open is not the upload's
        assert_eq!(d.get_file("notes.txt").unwrap(), b"kept");
        let (held, release) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let (h, r, up) = (held.clone(), release.clone(), d.clone());
        let writer = std::thread::spawn(move || {
            up.with_client_mut_bg(|c| {
                c.put("big.bin", &vec![7u8; 8 << 20]).map_err(|e| e.to_string())?;
                h.wait();
                r.wait();
                Ok(())
            })
        });
        held.wait();
        for _ in 0..20 {
            let began = std::time::Instant::now();
            assert_eq!(d.get_file("notes.txt").unwrap(), b"kept");
            assert!(began.elapsed() < std::time::Duration::from_millis(50));
        }
        release.wait();
        writer.join().unwrap().unwrap();
        assert_eq!(d.get_file("big.bin").unwrap().len(), 8 << 20, "seen once finished");
    }

    // A save while the client is out goes into the inbox: saved at once,
    // read back at once, taken in when the client is back; never a rollback
    // (the model's `read_not_older`, `inboxWrite`, `back`)
    #[test]
    fn reads_and_saves_during_a_sync() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        d.content_ok.store(true, std::sync::atomic::Ordering::SeqCst);
        let (sync, back) = away_until(&d);
        let began = std::time::Instant::now();
        d.save_file(".commonty/apps", b"photos").unwrap();
        assert!(began.elapsed() < std::time::Duration::from_millis(500), "saved without waiting");
        assert_eq!(d.get_file(".commonty/apps").unwrap(), b"photos", "read back at once");
        assert!(d.file_exists(".commonty/apps").unwrap());
        assert_eq!(inbox::items(&d.storage_dir()).unwrap().len(), 1, "sealed on the disk");
        back.wait();
        sync.join().unwrap();
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty(), "taken in");
        assert!(!d.views.any_written());
        assert_eq!(d.with_client_home(|c| c.get(".commonty/apps").map_err(|e| e.to_string())).unwrap(), b"photos");
        assert_eq!(d.get_file(".commonty/apps").unwrap(), b"photos", "never older after");
    }

    // A save into the inbox survives the app quitting before the client
    // comes back: the next unlock takes it in
    #[test]
    fn a_save_during_a_sync_survives_a_quit() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        {
            let d = Arc::new(device(tmp.path()));
            d.unlock(Some("654321")).unwrap();
            let (sync, back) = away_until(&d);
            d.save_file(".commonty/home-order", b"mail,photos").unwrap();
            // the app ends: locked, the client dropped while still out
            d.lock(Why::Asked);
            back.wait();
            sync.join().unwrap();
            assert!(d.inner().client.is_none());
        }
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        assert_eq!(d.get_file(".commonty/home-order").unwrap(), b"mail,photos");
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty());
    }

    // A change asked during a sync waits for the sync's step, not the whole
    // sync (the sync's next step waits for it), and never past WRITE_WAIT
    #[test]
    fn a_change_waits_one_sync_step_at_most() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let (sync, back) = away_until(&d);
        let syncing = d.clone();
        let next_step = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            back.wait();
            // the step back, then the sync's next step at once: the change
            // waiting goes first
            sync.join().unwrap();
            assert!(syncing.with_client_away(|_| std::thread::sleep(std::time::Duration::from_secs(2))).is_some());
        });
        let began = std::time::Instant::now();
        d.with_client_mut(|c| c.put("between.txt", b"x").map(|_| ()).map_err(|e| e.to_string())).unwrap();
        assert!(began.elapsed() < crate::reads::WRITE_WAIT, "waited {:?}", began.elapsed());
        // now out for 2 s: a change gives up with a clear error, reads go on
        let out = std::time::Instant::now();
        while d.inner().client.is_some() {
            assert!(out.elapsed() < std::time::Duration::from_secs(10), "the next step never took the client");
            std::thread::yield_now();
        }
        assert_eq!(d.client_inner(Some(std::time::Duration::from_millis(100))).map(|_| ()), Err(BUSY.into()));
        assert_eq!(d.get_file("between.txt").unwrap(), b"x");
        next_step.join().unwrap();
    }

    // Locked: the read copy goes with the client, and with it every read
    #[test]
    fn lock_drops_the_read_copy() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        assert!(d.views.has_view());
        let (sync, back) = away_until(&d);
        d.save_file(".commonty/apps", b"x").unwrap();
        d.lock(Why::Asked);
        assert!(!d.views.has_view());
        assert!(!d.views.any_written());
        assert_eq!(d.get_file("notes.txt"), Err("locked".into()));
        assert_eq!(d.with_client(|_| Ok(())), Err("locked".into()));
        back.wait();
        sync.join().unwrap();
        assert!(!d.views.has_view(), "a client coming back after the lock leaves no copy");
    }

    // Reads only move forward: each change is in every read after it, while
    // home and across the client going out and coming back (the model's
    // `read_mono_reach`)
    #[test]
    fn no_rollback_across_syncs() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        for i in 0..5u8 {
            d.with_client_mut(|c| c.put("n", &[i]).map(|_| ()).map_err(|e| e.to_string())).unwrap();
            assert_eq!(d.get_file("n").unwrap(), [i]);
            let (sync, back) = away_until(&d);
            assert_eq!(d.get_file("n").unwrap(), [i], "the copy the client left");
            back.wait();
            sync.join().unwrap();
            assert_eq!(d.get_file("n").unwrap(), [i]);
        }
    }

    // Security review 2026-12-20: a security counter (the kept Allows'
    // generation, agent.rs `raise`), a key or a grant never waits in the
    // inbox during a sync, where a crash could roll it back: it goes into
    // the catalog on the disk, or the save is refused and nothing after it
    // (the key's rotation) happens
    #[test]
    fn a_security_counter_never_waits_in_the_inbox() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let counter = ".commonty/agent/0123456789abcdef0123456789abcdef";
        assert!(!crate::reads::deferrable(counter));
        let (sync, back) = away_until(&d);
        let began = std::time::Instant::now();
        assert_eq!(d.save_file(counter, b"2"), Err(BUSY.into()), "refused, not deferred");
        assert!(began.elapsed() >= crate::reads::WRITE_WAIT);
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty(), "nothing in the inbox");
        assert!(d.views.written(counter).is_none());
        // once the sync's step is over it goes straight into the catalog, saved
        let syncing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            back.wait();
        });
        d.save_file(counter, b"2").unwrap();
        syncing.join().unwrap();
        sync.join().unwrap();
        assert!(inbox::items(&d.storage_dir()).unwrap().is_empty());
        let reopened = Client::open_with(&d.storage_dir(), d.with_client(|c| Ok(c.device_key())).unwrap()).unwrap();
        assert_eq!(reopened.get(counter).unwrap(), b"2", "on the disk before the save returned");
    }

    // Security review 2026-12-21: a read copy still held when the device
    // locks (a read under way, the refresh after a sync) is revoked with the
    // sitting: it decrypts nothing more, even a file on this device, and the
    // refresh stops before its next file
    #[test]
    fn lock_stops_reads_and_the_refresh_under_way() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = Arc::new(device(tmp.path()));
        d.unlock(Some("654321")).unwrap();
        let held = d.read_copy().unwrap();
        assert_eq!(held.get("notes.txt").unwrap(), b"kept");
        d.lock(Why::Asked);
        assert!(held.is_revoked());
        assert!(held.get("notes.txt").is_err(), "a held copy opens nothing after the lock");
        assert_eq!(keep_missing(&held), 0);
        // and no accessor yields a key from it
        assert!(held.ring().gens.is_empty());
        assert!(held.device_key().unseal(b"sealed").is_err());
        assert_eq!(held.device_key().sign(b"m"), [0u8; 64]);
        assert!(held.stores().is_empty());
        // the next sitting has its own copies, not revoked
        d.unlock(Some("654321")).unwrap();
        let fresh = d.read_copy().unwrap();
        assert!(!fresh.is_revoked());
        assert_eq!(fresh.get("notes.txt").unwrap(), b"kept");
        assert!(held.is_revoked(), "the old sitting's copy stays revoked");
    }
}
