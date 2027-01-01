//! The NAS's side: what it keeps, whom it answers, and what.
use crate::folders::{read, Folders};
use crate::join::{Hello, Joining, Relays};
use crate::pass::{Pass, Ticket, Word};
use crate::proto::{line, Ask, Call, Order, State, LINE};
use crate::{code, now, Key};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use commonty_storage::account::{newer, Account};
use commonty_transport::{Conn, Kind, NodeKey, Peer, Stream, Transport, Trust};
use ed25519_dalek::SigningKey;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Notify, Semaphore};
use zeroize::Zeroize;

const KEPT: &str = "nas.json";
const CANDIDATE: &str = "joining.json";
const CHUNK: usize = 256 << 10;
// an ask is a line, and what takes the answer takes it
const SLOW: Duration = Duration::from_secs(30);
const AT_ONCE: usize = 32;

/// All a NAS keeps, in one file only it can read
#[derive(Clone, Default, Serialize, Deserialize)]
struct Kept {
    /// its key's secret, hex; empty once it was taken away
    seed: String,
    /// the text that let it in, by its joining key: never good twice
    joined_by: String,
    /// the account's newest chain, base64
    chain: String,
    /// each device's word on this NAS's key
    words: Vec<Word>,
    relays: Relays,
    order: Order,
}

impl Kept {
    fn load(dir: &Path, name: &str) -> Result<Option<Kept>, String> {
        match std::fs::read(dir.join(name)) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("{name} cannot be read: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{name}: {e}")),
        }
    }

    // whole or not at all, and on the disk when it returns
    fn save(&self, dir: &Path, name: &str) -> Result<(), String> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let write = || -> std::io::Result<()> {
            let new = dir.join(format!("{name}.new"));
            let _ = std::fs::remove_file(&new);
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
            f.write_all(&serde_json::to_vec(self)?)?;
            f.sync_all()?;
            std::fs::rename(&new, dir.join(name))?;
            std::fs::File::open(dir)?.sync_all()
        };
        write().map_err(|e| format!("{name} not kept: {e}"))
    }

    fn key(&self) -> Option<SigningKey> {
        crate::key_of(&self.seed).map(|s| SigningKey::from_bytes(&s))
    }

    fn account(&self) -> Option<Account> {
        account(&self.chain)
    }

    // the newest chain, with a word that holds by a device still in it
    fn token(&self) -> Option<String> {
        let (a, me) = (self.account()?, self.key()?.verifying_key().to_bytes());
        let word = self.words.iter().filter(|w| speaks(&a, w, &me)).max_by_key(|w| w.until)?;
        Some(Pass { chain: a.encode(), word: word.clone() }.token())
    }

    // what a device brought, taken where it is newer; Err when the device
    // is not the account's
    fn take(&mut self, by: &Key, call: &Call) -> Result<(), String> {
        let theirs = account(&call.chain).ok_or("This is no account")?;
        let a = match self.account() {
            Some(mine) if mine.owner != theirs.owner => return Err("This NAS is another account's".into()),
            Some(mine) if !newer(&mine, &theirs) => mine,
            _ => theirs,
        };
        if a.member(by).is_none() {
            return Err("This device is not the account's any more".into());
        }
        self.chain = STANDARD.encode(a.encode());
        let me = self.key().ok_or("This NAS was taken away")?.verifying_key().to_bytes();
        let mut words = vec![];
        for w in self.words.drain(..).chain([call.word.clone()]).filter(|w| speaks(&a, w, &me)) {
            words.retain(|x: &Word| x.device != w.device || x.until > w.until);
            if !words.iter().any(|x| x.device == w.device) {
                words.push(w);
            }
        }
        self.words = words;
        if !call.relays.urls.is_empty() || !call.relays.pinned.is_empty() {
            self.relays = call.relays.clone();
        }
        if call.order.number > self.order.number {
            self.order = call.order.clone();
        }
        Ok(())
    }
}

fn account(chain: &str) -> Option<Account> {
    Account::decode(&STANDARD.decode(chain).ok()?).ok().filter(|a| !a.is_empty() && a.valid())
}

fn speaks(a: &Account, w: &Word, nas: &Key) -> bool {
    w.holds(&a.owner, nas, now()) && w.by().is_some_and(|d| a.member(&d).is_some())
}

/// The owner's devices, by the newest chain seen, and no one else; before a
/// NAS is let in, the one device that made its text
pub struct Owners(Mutex<Vec<Key>>);

impl Owners {
    fn one(k: Key) -> Arc<Owners> {
        Arc::new(Owners(Mutex::new(vec![k])))
    }

    pub fn of(a: &Account) -> Arc<Owners> {
        Arc::new(Owners(Mutex::new(a.devices().iter().map(|m| m.sign).collect())))
    }

    fn set(&self, a: &Account) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = a.devices().iter().map(|m| m.sign).collect();
    }

    fn has(&self, k: &Key) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).contains(k)
    }
}

impl Trust for Owners {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        let p = self.has(&key.0).then(|| Peer { kind: Kind::Device, name: String::new(), owner: String::new() });
        Box::pin(async move { p })
    }
}

/// What the NAS is after now
pub enum Next {
    /// let in: serve
    Serve(Arc<Nas>),
    /// a text that still holds, not used: wait to be let in
    Join(Box<Candidate>),
    /// nothing to do until it is given a new text
    Wait(&'static str),
}

pub fn start(dir: &Path, folders: Folders, text: Option<&str>) -> Result<Next, String> {
    let kept = Kept::load(dir, KEPT)?.unwrap_or_default();
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    if let Some(j) = text.and_then(Joining::decode) {
        if let Some(c) = Candidate::new(dir, &kept, j)? {
            return Ok(Next::Join(Box::new(c)));
        }
    } else if text.is_some() && kept.seed.is_empty() {
        return Ok(Next::Wait("The text was not pasted whole."));
    }
    match kept.account() {
        Some(a) if kept.key().is_some() => Ok(Next::Serve(Arc::new(Nas {
            dir: dir.into(),
            folders,
            owners: Owners::of(&a),
            kept: Mutex::new(kept),
            changed: Notify::new(),
            asks: Semaphore::new(AT_ONCE),
        }))),
        _ => Ok(Next::Wait("The text has run out or was used. Make a new one in Commonty.")),
    }
}

/// A NAS that waits to be let in
pub struct Candidate {
    dir: PathBuf,
    joining: Joining,
    ticket: Ticket,
    by: SigningKey,
    kept: Kept,
    // the key it had for this account, let go once it is let in
    had: Option<SigningKey>,
    pub owners: Arc<Owners>,
}

impl Candidate {
    // None when the text was used or has run out
    fn new(dir: &Path, had: &Kept, joining: Joining) -> Result<Option<Candidate>, String> {
        let Some(by) = joining.key() else { return Ok(None) };
        let me = by.verifying_key().to_bytes();
        let Some((ticket, maker)) = joining.ticket().and_then(|t| t.by(&me).map(|d| (t, d))) else { return Ok(None) };
        if had.joined_by == hex::encode(me) {
            return Ok(None);
        }
        // always a new key, the same after a restart: the one it had may have
        // been copied, and a NAS that was off when it was removed was never told
        let kept = match Kept::load(dir, CANDIDATE).ok().flatten() {
            Some(c) if c.joined_by == hex::encode(me) => c,
            _ => {
                let mut seed = [0; 32];
                getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
                let k = Kept { seed: hex::encode(seed), joined_by: hex::encode(me), ..Kept::default() };
                seed.zeroize();
                k.save(dir, CANDIDATE)?;
                k
            }
        };
        // another account is not told what it was before
        let had = had.account().filter(|h| h.owner == ticket.owner).and_then(|_| had.key());
        Ok(Some(Candidate { dir: dir.into(), owners: Owners::one(maker), joining, ticket, by, kept, had }))
    }

    pub fn secret(&self) -> Key {
        self.by.to_bytes()
    }

    pub fn token(&self) -> String {
        self.joining.ticket.clone()
    }

    pub fn relays(&self) -> &Relays {
        &self.joining.relays
    }

    pub fn until(&self) -> u64 {
        self.ticket.word.until
    }

    /// The first letters of its key, which the app shows too
    pub fn code(&self) -> String {
        self.kept.key().map(|k| code(&k.verifying_key().to_bytes())).unwrap_or_default()
    }

    /// Answers until it is let in
    pub async fn serve(&mut self, t: &dyn Transport, folders: &Folders, name: &str) -> Result<(), String> {
        while let Some(conn) = t.accept().await {
            loop {
                let next = tokio::time::timeout(Duration::from_secs(600), conn.accept()).await;
                let Ok(Ok(mut s)) = next else { break };
                let done = match hear(&mut s).await {
                    Ok(Ask::Hello) => self.hello(folders, name).map(|v| (v, false)),
                    Ok(Ask::Allow(call)) => self.allow(&conn.key().0, &call).map(|v| (v, true)),
                    Ok(_) => Err("This NAS is not let in yet".into()),
                    Err(e) => Err(e),
                };
                let (said, over) = match done {
                    Ok((v, over)) => (json!({ "ok": v }), over),
                    Err(e) => (json!({ "error": e }), false),
                };
                let _ = tell(&mut s, &said).await;
                let _ = s.send.shutdown().await;
                if over {
                    // the answer read before the key is closed
                    let _ = tokio::time::timeout(Duration::from_secs(10), conn.closed()).await;
                    return Ok(());
                }
            }
        }
        Err("The network ended".into())
    }

    fn hello(&self, folders: &Folders, name: &str) -> Result<Value, String> {
        let key = self.kept.key().ok_or("This NAS has no key")?;
        serde_json::to_value(Hello::of(&self.by.verifying_key().to_bytes(), &key, self.had.as_ref(), name, folders.names()?)).map_err(|e| e.to_string())
    }

    fn allow(&mut self, by: &Key, call: &Call) -> Result<Value, String> {
        if account(&call.chain).map(|a| a.owner) != Some(self.ticket.owner) {
            return Err("This NAS waits for another account".into());
        }
        let mut k = self.kept.clone();
        k.take(by, call)?;
        if k.token().is_none() {
            return Err("The pass does not hold".into());
        }
        k.save(&self.dir, KEPT)?;
        let _ = std::fs::remove_file(self.dir.join(CANDIDATE));
        self.kept = k;
        Ok(Value::Null)
    }
}

/// A NAS that was let in
pub struct Nas {
    dir: PathBuf,
    folders: Folders,
    pub owners: Arc<Owners>,
    kept: Mutex<Kept>,
    /// its pass or relays changed, or it was taken away
    pub changed: Notify,
    asks: Semaphore,
}

impl Nas {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// None once it was taken away
    pub fn secret(&self) -> Option<Key> {
        self.kept().key().map(|k| k.to_bytes())
    }

    pub fn token(&self) -> Option<String> {
        self.kept().token()
    }

    pub fn relays(&self) -> Relays {
        self.kept().relays.clone()
    }

    pub async fn serve(self: &Arc<Self>, t: &dyn Transport) {
        while let Some(conn) = t.accept().await {
            tokio::spawn(self.clone().peer(conn));
        }
    }

    async fn peer(self: Arc<Self>, conn: Conn) {
        while let Ok(mut s) = conn.accept().await {
            // asked at each ask: a device removed since is closed
            if !self.owners.has(&conn.key().0) || self.secret().is_none() {
                return conn.close("not in the account");
            }
            let (me, by) = (self.clone(), conn.key().0);
            tokio::spawn(async move {
                let Ok(_one) = me.asks.acquire().await else { return };
                if let Err(e) = me.answer(&by, &mut s).await {
                    let _ = tell(&mut s, &json!({ "error": e })).await;
                }
                let _ = s.send.shutdown().await;
            });
        }
    }

    // Err: nothing was said yet
    async fn answer(self: &Arc<Self>, by: &Key, s: &mut Stream) -> Result<(), String> {
        let ok = |v: Value| json!({ "ok": v });
        let out = match hear(s).await? {
            Ask::Call(call) => self.call(by, &call)?,
            Ask::Forget => self.forget()?,
            Ask::List { folder, path, after } => {
                self.opened(&folder)?;
                let me = self.clone();
                let l = work(move || me.folders.list(&folder, &path, &after)).await?;
                serde_json::to_value(l).map_err(|e| e.to_string())?
            }
            Ask::Read { folder, path, from, len } => {
                self.opened(&folder)?;
                let me = self.clone();
                let (f, part) = work(move || me.folders.open(&folder, &path, from, len)).await?;
                let _ = tell(s, &ok(serde_json::to_value(&part).map_err(|e| e.to_string())?)).await;
                let _ = send(s, f, from, part.len).await;
                return Ok(());
            }
            Ask::Hello | Ask::Allow(_) => return Err("This NAS is let in already".into()),
        };
        let _ = tell(s, &ok(out)).await;
        Ok(())
    }

    fn opened(&self, folder: &str) -> Result<(), String> {
        match self.kept().order.open.contains_key(folder) {
            true => Ok(()),
            false => Err("This folder is not open".into()),
        }
    }

    fn call(&self, by: &Key, call: &Call) -> Result<Value, String> {
        let mut now = self.kept();
        let mut k = now.clone();
        k.take(by, call)?;
        let (had, order) = ((now.token(), now.relays.clone()), k.order.clone());
        if serde_json::to_vec(&k).ok() != serde_json::to_vec(&*now).ok() {
            k.save(&self.dir, KEPT)?;
            if let Some(a) = k.account() {
                self.owners.set(&a);
            }
            *now = k;
            if had != (now.token(), now.relays.clone()) {
                self.changed.notify_one();
            }
        }
        drop(now);
        serde_json::to_value(State { order, folders: self.folders.names()?, version: env!("CARGO_PKG_VERSION").into() })
            .map_err(|e| e.to_string())
    }

    fn forget(&self) -> Result<Value, String> {
        let mut now = self.kept();
        let k = Kept { joined_by: now.joined_by.clone(), ..Kept::default() };
        k.save(&self.dir, KEPT)?;
        *now = k;
        drop(now);
        self.changed.notify_one();
        Ok(Value::Null)
    }
}

async fn work<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|_| "The NAS could not do this".to_string())?
}

async fn hear(s: &mut Stream) -> Result<Ask, String> {
    let l = tokio::time::timeout(SLOW, line(&mut s.recv, LINE)).await.map_err(|_| "Too slow")?.map_err(|e| e.to_string())?;
    serde_json::from_slice(&l).map_err(|_| "This NAS's Commonty does not know this: it may be older than the app".into())
}

async fn tell(s: &mut Stream, v: &Value) -> std::io::Result<()> {
    let mut b = serde_json::to_vec(v)?;
    b.push(b'\n');
    tokio::time::timeout(SLOW, s.send.write_all(&b)).await?
}

// exactly `len` bytes, or the stream ends early and the asker sees it
async fn send(s: &mut Stream, f: std::fs::File, mut at: u64, mut len: u64) -> std::io::Result<()> {
    let f = Arc::new(f);
    while len > 0 {
        let (g, most) = (f.clone(), len.min(CHUNK as u64) as usize);
        let b = tokio::task::spawn_blocking(move || read(&g, at, most)).await??;
        if b.is_empty() {
            break;
        }
        tokio::time::timeout(SLOW, s.send.write_all(&b)).await??;
        at += b.len() as u64;
        len -= b.len() as u64;
    }
    Ok(())
}
