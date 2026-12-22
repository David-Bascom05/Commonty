// Accounts the fleet's config declares (docs/design/accounts.md, Declared
// accounts): `fleet/accounts.json`, signed like a release with a release key
// (SSH namespace `commonty-declared-accounts`), names accounts that join
// without an invite. The signed file goes into the users log as one record
// (`declare`), the file's text and its signature exactly as committed, so
// every reader of the log checks it as the Worker did. A declared account is
// marked with its kind in the log, may not invite, rename, found an
// organisation, become an admin or own a box, and ends when a later file
// leaves it out (or when an admin removes it, as anyone).
use commonty_accounts_core::log::{self, Key};
use commonty_accounts_core::username::Name;
use serde::Deserialize;

pub const NAMESPACE: &str = "commonty-declared-accounts";
// the most accounts one file declares
pub const MOST: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    // an account agents test the app with: removable at any time
    Test,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "test" => Some(Kind::Test),
            _ => None,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Kind::Test => "test",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Declared {
    pub kind: Kind,
    pub name: Name,
    // the account's key: the key an invite code makes (codes::invite_key), the
    // code kept by whoever signs the account up
    pub key: Key,
    // what the account may keep, in bytes of files
    pub storage: u64,
}

// one signed file, as the log holds it
#[derive(Clone, Debug)]
pub struct File {
    pub fleet: Key,
    pub serial: u64,
    pub accounts: Vec<Declared>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileJson {
    fleet: String,
    serial: u64,
    accounts: Vec<EntryJson>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryJson {
    kind: String,
    name: String,
    // the account's key, hex
    account: String,
    storage: u64,
}

fn key(s: &str) -> Result<Key, String> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s, &mut k).map_err(|_| "a key is 64 hex digits")?;
    if hex::encode(k) != s {
        return Err("a key is 64 lower-case hex digits".into());
    }
    Ok(k)
}

impl File {
    pub fn parse(text: &str) -> Result<File, String> {
        let j: FileJson = serde_json::from_str(text).map_err(|e| format!("accounts.json: {e}"))?;
        if j.accounts.len() > MOST {
            return Err(format!("at most {MOST} declared accounts"));
        }
        let mut accounts: Vec<Declared> = Vec::new();
        for e in j.accounts {
            let kind = Kind::parse(&e.kind).ok_or_else(|| format!("no kind of account is called {}", e.kind))?;
            // a name that stands; a new declaration is held to today's rule
            // where it is taken in (`File::fresh`), so the log replays as
            // the rule grows
            let name = Name::stored(e.name.as_bytes()).ok_or_else(|| format!("{} is not a name an account may take", e.name))?;
            let k = key(&e.account)?;
            if accounts.iter().any(|a| a.key == k || a.name.bytes() == name.bytes()) {
                return Err("a key or name is declared twice".into());
            }
            accounts.push(Declared { kind, name, key: k, storage: e.storage });
        }
        Ok(File { fleet: key(&j.fleet)?, serial: j.serial, accounts })
    }
}

impl File {
    // every name meets today's rule (username::valid), as a new claim's must
    pub fn fresh(&self) -> bool {
        self.accounts.iter().all(|a| Name::new(a.name.bytes()).is_some())
    }
}

// What the declarations so far leave: the newest file's accounts, and every
// key and name ever declared, each bound for good to the other
#[derive(Clone, Debug, Default)]
pub struct Book {
    pub serial: u64,
    pub current: Vec<Declared>,
    pub ever: Vec<Declared>,
    // declared once and left out of a later file: never declared again
    pub ended: Vec<Key>,
}

impl Book {
    pub fn of(&self, k: &Key) -> Option<&Declared> {
        self.current.iter().find(|d| &d.key == k)
    }
    // the kind of a declared account, also once it ended (the log still shows it)
    pub fn kind_of(&self, k: &Key) -> Option<Kind> {
        self.ever.iter().find(|d| &d.key == k).map(|d| d.kind)
    }
    pub fn declared_ever(&self, k: &Key) -> bool {
        self.ever.iter().any(|d| &d.key == k)
    }
    pub fn take(&mut self, f: &File, change: &Change) {
        self.serial = f.serial;
        self.current = f.accounts.clone();
        for d in &f.accounts {
            if !self.declared_ever(&d.key) {
                self.ever.push(d.clone());
            }
        }
        self.ended.extend(change.ended.iter().copied());
    }
    // the key a name was declared for, if any
    pub fn name_for(&self, n: &[u8]) -> Option<Key> {
        self.ever.iter().find(|d| d.name.bytes() == n).map(|d| d.key)
    }
}

// a file over the log's state: refused whole, or what changes
pub struct Change {
    pub added: Vec<Key>,
    pub ended: Vec<Key>,
}

pub fn plan(book: &Book, names: &log::Names, owner: &Key, f: &File, taken: impl Fn(&Key) -> bool) -> Result<Change, String> {
    if f.fleet != *owner {
        return Err("DeclaredOtherFleet".into());
    }
    if f.serial <= book.serial {
        return Err("DeclaredReplayed".into());
    }
    // a declared account never owns the fleet: the fleet needs its owner first
    if names.accounts.is_empty() {
        return Err("DeclaredBeforeOwner".into());
    }
    let mut added = Vec::new();
    for d in &f.accounts {
        if d.key == *owner {
            return Err("DeclaredFleetKey".into());
        }
        if book.ended.contains(&d.key) {
            return Err("DeclaredAgain".into());
        }
        // a key and a name, once declared together, stay together
        if let Some(e) = book.ever.iter().find(|e| e.key == d.key) {
            if e.name.bytes() != d.name.bytes() || e.kind != d.kind {
                return Err("DeclaredRenamed".into());
            }
        } else {
            if book.name_for(d.name.bytes()).is_some() {
                return Err("DeclaredNameTaken".into());
            }
            // a key the log already knows is someone's: never declared
            if log::account_of(&names.accounts, &d.key).is_some() || log::contains_key(&names.invited, &d.key) || taken(&d.key) {
                return Err("DeclaredKeyInUse".into());
            }
            if log::holder(&names.accounts, d.name.bytes()).is_some() {
                return Err("DeclaredNameTaken".into());
            }
        }
        if book.of(&d.key).is_none() {
            added.push(d.key);
        }
    }
    let ended = book.current.iter().filter(|c| !f.accounts.iter().any(|d| d.key == c.key)).map(|c| c.key).collect();
    Ok(Change { added, ended })
}
