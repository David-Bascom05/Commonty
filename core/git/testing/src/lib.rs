//! Tests only, never in a build for members. The app answers programs from
//! the key in its key store; the git tests and the walk have devices whose
//! keys are in files (storage's `Client::open`), and this answers for them
//! the same way, over the same socket, with the same requests and the same
//! `commonty_git::serve`: an agent always unlocked, asking no one (or
//! saying no to everything, to see a refusal)
use commonty_agent::ipc::Listener;
use commonty_agent::proto::{Request, Risk, Service};
use commonty_agent::server::{Backend, Question, Reply, Server};
use commonty_git::app::Local;
use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::client::{Access, Client};
use commonty_storage::Error;
use commonty_storage_net::arbiter::Worker;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{parse_spec, RemoteStore, Route};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

static TOLD: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

type Opened = Result<(u64, Arc<dyn PieceStore>), Error>;

// boxes on the network, as the storage command reaches them; directories
// are the client's own
fn open_box(spec: &str, access: Access, _adding: Option<&Path>) -> Option<Opened> {
    let (key, routes) = parse_spec(spec)?;
    if let Some(account) = &access.account {
        for r in &routes {
            if let Route::Relay(base) = r {
                let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
                if told.insert(base.clone()) {
                    if let Err(e) = Worker::new(base, access.signer.clone()).account(account) {
                        eprintln!("commonty: the storage Worker did not take the account: {e}");
                    }
                }
            }
        }
    }
    let store: Arc<dyn PieceStore> = Arc::new(RemoteStore::new(key, access.signer, routes));
    let store: Arc<dyn PieceStore> = match access.owner {
        Some(owner) => Arc::new(Scoped::new(store, &owner)),
        None => store,
    };
    Some(Ok((place_id(&key), store)))
}

/// A device's storage from its folder, keys in files
pub fn open(dir: &Path) -> Result<Client, String> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    commonty_storage::cli::open_connected(dir, &open_box).map_err(|e| e.to_string())
}

pub struct FileBackend {
    storage: PathBuf,
    local: Local,
    deny: AtomicBool,
    away: AtomicBool,
    // what was asked, in its own words
    pub asked: Mutex<Vec<String>>,
    // one request at a time, as the app holds its one client
    busy: Mutex<()>,
}

impl Backend for FileBackend {
    fn session(&self) -> Option<u64> {
        Some(1)
    }
    fn show_unlock(&self) {}
    fn ask(&self, q: &Question) -> bool {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).push(q.words());
        !self.deny.load(Ordering::SeqCst) && !self.away.load(Ordering::SeqCst)
    }
    fn unanswered(&self, _: &Question) -> bool {
        self.away.load(Ordering::SeqCst)
    }
    fn serve(&self, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        if req.service() != Service::Git {
            return Err("the test agent answers git only".into());
        }
        let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| -> Result<(), String> {
            let _one = self.busy.lock().unwrap_or_else(|e| e.into_inner());
            if !commonty_agent::server::request_authorized() { return Err("authorization ended".into()); }
            let mut c = open(&self.storage)?;
            f(&mut c);
            Ok(())
        };
        commonty_git::serve::handle(&with, &self.local, req, input, confirm)
    }
    fn username(&self) -> Option<String> {
        Some(self.local.username.clone())
    }
}

pub struct TestAgent {
    pub address: PathBuf,
    pub backend: Arc<FileBackend>,
    server: Arc<Server>,
}

impl TestAgent {
    /// An agent for the device whose storage is `storage`, signed in as
    /// `username`, answering at `address`; its copies of repositories in
    /// `storage/agent-git`. The names key it checks issues' and pull
    /// requests' numbers with, as the app has the fleet's, is the one in
    /// `storage/names-key`, in hex, when a test wrote it
    pub fn start(storage: &Path, username: &str, address: &Path) -> Result<TestAgent, String> {
        if let Some(d) = address.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        // the commands as cargo built them count as installed: they are in
        // the target folder, some levels above the test's own binary
        if let Ok(exe) = std::env::current_exe() {
            let above: Vec<PathBuf> = exe.ancestors().skip(1).take(6).map(Path::to_path_buf).collect();
            let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
            // and the tools on PATH, which a build sandbox's own store (that
            // its build user can write) would otherwise make the user's
            let names = ["git-remote-commonty", "git-lfs-commonty", "commonty-cli", "git", "git-lfs", "sh", "bash"];
            let built: Vec<PathBuf> = names
                .iter()
                .flat_map(|n| above.iter().chain(path.iter()).map(move |d| d.join(n)))
                .filter(|p| p.is_file())
                .collect();
            let exec = std::process::Command::new("git")
                .arg("--exec-path")
                .output()
                .ok()
                .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
                .into_iter()
                .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()));
            commonty_agent::peer::init_known(commonty_agent::peer::Known::system().with(built.into_iter().chain(exec)));
        }
        let mut local = Local::new(&storage.join("agent-git"), username);
        local.names_key = std::fs::read_to_string(storage.join("names-key")).ok().and_then(|k| commonty_git::record::unhex32(k.trim()));
        let backend = Arc::new(FileBackend {
            storage: storage.to_path_buf(),
            local,
            deny: AtomicBool::new(false), away: AtomicBool::new(false),
            asked: Mutex::new(Vec::new()),
            busy: Mutex::new(()),
        });
        let listener = Listener::bind(address).map_err(|e| format!("{}: {e}", address.display()))?;
        let server = Server::start(backend.clone(), listener, &storage.join("agent-tmp"));
        Ok(TestAgent { address: address.to_path_buf(), backend, server })
    }

    /// Every question answered No from now on
    pub fn deny(&self, no: bool) {
        self.backend.deny.store(no, Ordering::SeqCst);
    }

    /// Nobody there to answer from now on
    pub fn away(&self, away: bool) {
        self.backend.away.store(away, Ordering::SeqCst);
    }

    /// What was asked so far
    pub fn asked(&self) -> Vec<String> {
        self.backend.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for TestAgent {
    fn drop(&mut self) {
        self.server.stop();
    }
}

static AGENTS: Mutex<std::collections::BTreeMap<PathBuf, TestAgent>> = Mutex::new(std::collections::BTreeMap::new());

/// The agent for a device's storage folder, started the first time and
/// kept for the test process; its address, for `COMMONTY_AGENT`
pub fn agent_for(storage: &Path, username: &str) -> PathBuf {
    let mut agents = AGENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = agents.get(storage) {
        return a.address.clone();
    }
    let name = storage.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let address = storage.with_file_name(format!("agent-{name}")).join("agent.sock");
    let a = TestAgent::start(storage, username, &address).unwrap_or_else(|e| panic!("the test agent: {e}"));
    agents.insert(storage.to_path_buf(), a);
    address
}

/// What `commonty git <args>` asks, for the device's storage folder:
/// `list`, `public <repo>`, `private <repo> [--lose-missing]`,
/// `describe <repo> [--description d] [--topics a,b]`
pub fn command(storage: &Path, username: &str, args: &[&str]) -> Result<serde_json::Value, String> {
    let repo = || args.get(1).map(|r| r.to_string()).ok_or("which repository?".to_string());
    let flag = |f: &str| args.iter().position(|a| *a == f).and_then(|i| args.get(i + 1)).map(|v| v.to_string());
    let req = match args.first().copied() {
        Some("list") => Request::GitRepos,
        Some("public") => Request::GitPublic { repo: repo()? },
        Some("private") => Request::GitPrivate { repo: repo()?, lose_missing: args.contains(&"--lose-missing") },
        Some("describe") => Request::GitDescribe {
            repo: repo()?,
            description: flag("--description"),
            topics: flag("--topics").map(|t| t.split(',').map(str::to_string).collect()),
            default_branch: flag("--default-branch"),
        },
        _ => return Err(format!("not a command: {args:?}")),
    };
    let address = agent_for(storage, username);
    let (mut a, _) = commonty_agent::client::Client::connect_at(&address, Service::Git, false)?;
    a.call(&req)
}

/// The users Worker's order of repository records, in memory, for every
/// device of a test at once (commonty_git::order; the Worker's own code,
/// signatures included, is tested in core/accounts/worker): the chain only
/// goes forward, and a read answers what is current now
#[derive(Default)]
pub struct MemoryOrder {
    heads: Mutex<std::collections::BTreeMap<[u8; 32], commonty_git::order::Head>>,
    migrated: AtomicBool,
    // the boxes the controller places public Git on, by name; None: it cannot say
    pub placed: Mutex<Option<Vec<String>>>,
    // the Worker away: every request fails
    pub away: AtomicBool,
    // what was ordered so far, each: public or not. Going public is ordered
    // before anything of it is written
    pub ordered: Mutex<Vec<bool>>,
}

impl commonty_git::order::Order for MemoryOrder {
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<commonty_git::order::Head>, bool), String> {
        if self.away.load(Ordering::SeqCst) {
            return Err("away".into());
        }
        let h = self.heads.lock().unwrap_or_else(|e| e.into_inner()).get(repo).copied();
        Ok((h, self.migrated.load(Ordering::SeqCst)))
    }
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<commonty_git::order::Head, String> {
        if self.away.load(Ordering::SeqCst) {
            return Err("away".into());
        }
        let mut heads = self.heads.lock().unwrap_or_else(|e| e.into_inner());
        let next = commonty_git::order::rule::next(heads.get(repo), seq, meta, public, &[0; 32]).map_err(|r| format!("{r:?}"))?;
        heads.insert(*repo, next);
        self.ordered.lock().unwrap_or_else(|e| e.into_inner()).push(public);
        Ok(next)
    }
    fn migrated(&self) -> Result<(), String> {
        self.migrated.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn placed(&self) -> Option<Vec<String>> {
        self.placed.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
