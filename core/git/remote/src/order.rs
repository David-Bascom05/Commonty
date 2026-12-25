// The order of a repository's records (git.md, Public and private): the
// users Worker orders every record of the owner's repositories, and a device
// writes in the clear only when the record the Worker says is current, asked
// for with a fresh nonce, says public and is the newest the device holds
// (commonty_git_core::visibility). The app sets the way to the Worker once
// unlocked (`set`), and the boxes the controller places public Git on.

pub use commonty_git_core::visibility::{self as rule, Head};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub trait Order: Send + Sync {
    // the repository's current ordered record, and whether every
    // repository of the account is ordered; asked with a fresh nonce
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<Head>, bool), String>;
    // a record ordered as the repository's next: the new head
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<Head, String>;
    // every repository of the account is ordered now
    fn migrated(&self) -> Result<(), String>;
    // the names of the boxes the controller places public Git on now; None
    // when it cannot say
    fn placed(&self) -> Option<Vec<String>> {
        None
    }
}

// by the storage owner whose repositories it orders: one process may hold
// devices of several owners (the app's tests do), and none takes another's.
// Each with the number of the app's sitting it is for
type Ways = BTreeMap<[u8; 32], (u64, Arc<dyn Order>)>;
static ORDER: Mutex<Ways> = Mutex::new(BTreeMap::new());
// whether this process is the app, which has a way to the Worker while
// unlocked: without one it writes nothing in the clear
static EXPECTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn ways() -> std::sync::MutexGuard<'static, Ways> {
    ORDER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Said once by the app as it starts
pub fn expect() {
    EXPECTED.store(true, std::sync::atomic::Ordering::SeqCst);
}

pub fn set(owner: &[u8; 32], o: Option<Arc<dyn Order>>) {
    match o {
        Some(o) => {
            ways().insert(*owner, (0, o));
        }
        None => {
            ways().remove(owner);
        }
    }
}

// The same for one sitting of the app, `still` giving its number while it
// stands, asked with the ways held: none is put in after its lock
pub fn set_for(owner: &[u8; 32], o: Arc<dyn Order>, still: impl Fn() -> Option<u64>) {
    let mut m = ways();
    if let Some(sitting) = still() {
        m.insert(*owner, (sitting, o));
    }
}

// the app locked, ending the sitting `ended`: its ways are taken away, and
// none of a later sitting's, however late this comes
pub fn forget(ended: u64) {
    ways().retain(|_, (sitting, _)| *sitting > ended);
}

// whether the owner's way is there
pub fn is_set(owner: &[u8; 32]) -> bool {
    ways().contains_key(owner)
}

type Answer = Result<(Option<Head>, bool), String>;
static AHEAD: Mutex<BTreeMap<[u8; 32], (std::time::Instant, Answer)>> = Mutex::new(BTreeMap::new());
const AHEAD_FOR: std::time::Duration = std::time::Duration::from_secs(10);

/// The repository's current record asked for a change about to begin, before
/// it has the client: a Worker that says nothing is waited for by this
/// change alone. Its answer, or its silence, is the change's first
pub fn ask_ahead(owner: &[u8; 32], repo: &[u8; 32]) {
    let Some(o) = get(owner) else { return };
    let said = o.current(repo);
    if matches!(&said, Ok((Some(h), _)) if h.public) {
        // kept by the way itself
        o.placed();
    }
    let mut m = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
    m.retain(|_, (at, _)| at.elapsed() < AHEAD_FOR);
    m.insert(*repo, (std::time::Instant::now(), said));
}

/// What `ask_ahead` heard, once
pub fn asked(repo: &[u8; 32]) -> Option<Answer> {
    let (at, said) = AHEAD.lock().unwrap_or_else(|e| e.into_inner()).remove(repo)?;
    (at.elapsed() < AHEAD_FOR).then_some(said)
}

// The owner's way. In the app, when there is none, one that refuses: what
// was decided before records were ordered (`Fresh`) is for a repository the
// Worker says has no ordered record, never for a missing answer
pub fn get(owner: &[u8; 32]) -> Option<Arc<dyn Order>> {
    let way = ways().get(owner).map(|(_, o)| o.clone());
    way.or_else(|| EXPECTED.load(std::sync::atomic::Ordering::SeqCst).then(|| Arc::new(NotThere) as Arc<dyn Order>))
}

struct NotThere;

pub const NOT_THERE: &str = "Git is not ready to publish yet: try again in a moment, or lock Commonty and unlock it";

impl Order for NotThere {
    fn current(&self, _: &[u8; 32]) -> Result<(Option<Head>, bool), String> {
        Err(NOT_THERE.into())
    }
    fn order(&self, _: &[u8; 32], _: u64, _: &[u8; 32], _: bool) -> Result<Head, String> {
        Err(NOT_THERE.into())
    }
    fn migrated(&self) -> Result<(), String> {
        Err(NOT_THERE.into())
    }
}

pub const REPO_CONTEXT: &[u8] = b"commonty git repository v1\0";

// what the Worker knows a repository by: a hash of its owner and its name
// (in one case), nothing it can read
pub fn repo_hash(owner: &[u8; 32], repo: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(REPO_CONTEXT);
    h.update(owner);
    h.update(commonty_git_core::name::repo_key(repo).as_bytes());
    h.finalize().into()
}

// The boxes public Git is placed on, as the controller says now
pub fn placed(owner: &[u8; 32]) -> Option<Vec<String>> {
    get(owner)?.placed()
}
