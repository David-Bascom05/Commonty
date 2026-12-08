// CI check records in storage (docs/design/ci.md, Checks): see the test below.
use commonty_git::record::hex;
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

struct World {
    tmp: tempfile::TempDir,
    path: String,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut path = std::env::var("PATH").unwrap_or_default();
        if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
            path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
        }
        std::fs::create_dir_all(tmp.path().join("home")).unwrap();
        std::fs::create_dir_all(tmp.path().join("anon")).unwrap();
        World { tmp, path }
    }
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    // a device, or "anon": someone with stock git and git-lfs and no account
    fn run(&self, device: &str, cwd: &Path, args: &[&str]) -> Output {
        println!("{device}: {args:?}");
        let home = if device == "anon" { self.p("anon") } else { self.p("home") };
        let mut c = Command::new(args[0]);
        c.args(&args[1..])
            .current_dir(cwd)
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org");
        if device != "anon" {
            c.env("COMMONTY_AGENT", commonty_git_testing::agent_for(&self.p(device), "ann"));
        }
        c.output().unwrap()
    }
    fn ok(&self, device: &str, cwd: &Path, args: &[&str]) -> String {
        let o = self.run(device, cwd, args);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{args:?} failed: {err}");
        String::from_utf8_lossy(&o.stdout).into_owned() + &err
    }
}

// bytes no compressor shrinks
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

// whether any file under the boxes holds `needle`
fn boxes_hold(w: &World, needle: &[u8]) -> bool {
    let mut all = Vec::new();
    for b in ["box1", "box2"] {
        files(&w.p(b), &mut all);
    }
    all.iter().any(|f| {
        let bytes = std::fs::read(f).unwrap_or_default();
        bytes.windows(needle.len()).any(|x| x == needle)
    })
}

fn place_of(path: &Path) -> u64 {
    let p = std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned();
    u64::from_le_bytes(blake3::hash(p.as_bytes()).as_bytes()[..8].try_into().unwrap())
}

fn devices(w: &World) -> [u8; 32] {
    let (mut c, _) = Client::init(&w.p("laptop"), "laptop").unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    let owner = c.owner();
    drop(c);
    let b1 = w.p("box1");
    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&b1).unwrap());
    let rec = BoxRec {
        place: place_of(&b1),
        path: std::fs::canonicalize(&b1).unwrap().to_string_lossy().into_owned(),
        region: "r0".into(),
        home: "h0".into(),
        name: "box1".into(),
    };
    let code = request_join(&w.p("desktop"), "desktop", store.clone(), &rec).unwrap();
    Client::open(&w.p("laptop")).unwrap().approve(&code).unwrap();
    let (mut c, _) = finish_join(&w.p("desktop"), store).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    Client::open(&w.p("laptop")).unwrap().sync().unwrap();
    owner
}

// the box's address first, which its answers name, then the box
fn listen() -> (std::net::TcpListener, String) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    (l, format!("http://{addr}"))
}

fn serve(l: std::net::TcpListener, shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            axum::serve(l, commonty_git_box::http::router(shared)).await.unwrap();
        });
    });
}


fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    files(dir, out)
}

fn get(url: &str) -> (u16, Vec<u8>) {
    let r = ureq::get(url).config().http_status_as_error(false).build().call().unwrap();
    let code = r.status().as_u16();
    (code, r.into_body().read_to_vec().unwrap())
}


// A box's check on a commit, for a run the owner's device assigned to it:
// kept beside the repository, read back as branch protection reads it; a
// check for a run nobody of the owner's assigned, or changed after the box
// signed it, is refused.
#[test]
fn check_records_from_assigned_runs() {
    use commonty_ci_workflow::checks::{Assignment, Check, Conclusion};
    use commonty_git::checks;
    let w = World::new();
    let _owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main"]);
    let commit = w.ok("laptop", &a, &["git", "rev-parse", "HEAD"]).lines().next().unwrap().to_string();

    let home1 = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    let stranger = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let device = c.device_key();
    let assign = |runner: &ed25519_dalek::SigningKey, run_id: u64| Assignment {
        repository: "ann/tool".into(),
        commit: commit.clone(),
        workflow: ".commonty/workflows/ci.yml".into(),
        name: "test".into(),
        run_id,
        attempt: 1,
        runner: hex(runner.verifying_key().as_bytes()),
        issued: 1,
        assigner: String::new(),
        sig: String::new(),
    };
    let by_device = assign(&home1, 1).sign_with(device.public(), &|m| device.sign(m)).unwrap();
    let check = |a: Assignment, runner: &ed25519_dalek::SigningKey, conclusion| {
        Check { assignment: a, event: "push".into(), conclusion, started: 1, finished: 2, sig: String::new() }.sign(runner).unwrap()
    };
    let good = check(by_device.clone(), &home1, Conclusion::Success);
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    checks::store(&mut c, "tool", &good, &fresh).unwrap();
    // assigned by someone who is not the owner: refused
    let foreign = check(assign(&stranger, 2).sign(&stranger).unwrap(), &stranger, Conclusion::Success);
    assert!(checks::store(&mut c, "tool", &foreign, &fresh).is_err());
    // changed after the box signed it: refused
    let mut changed = check(by_device, &home1, Conclusion::Failure);
    changed.conclusion = Conclusion::Success;
    assert!(checks::store(&mut c, "tool", &changed, &fresh).is_err());
    assert_eq!(checks::list(&mut c, "tool").unwrap(), vec![good.clone()]);
    // who owns a runner is the controller's signed statement, asked by the
    // device and kept beside the checks; ann (the owner) owns home1, sam not
    let controller = ed25519_dalek::SigningKey::from_bytes(&[77; 32]);
    let (ann, sam) = (hex(&[1; 32]), hex(&[2; 32]));
    checks::pin_controller(&hex(controller.verifying_key().as_bytes()), "fleet");
    let signer = controller.clone();
    let ann_c = ann.clone();
    checks::set_asker(Box::new(move |runner: &str, author: &str| {
        use ed25519_dalek::Signer;
        let mut o = commonty_ci_workflow::checks::Ownership {
            fleet: "fleet".into(), runner: runner.into(), author: author.into(),
            owned: author == ann_c, at: 10, signature: String::new(),
        };
        o.signature = hex(&signer.sign(&o.bytes()).to_bytes());
        Ok(o)
    }));
    // before anything was asked: the rule is not met (fails closed)
    let unknown = checks::required(&mut c, "tool", "ann/tool", &commit, &sam, true).unwrap();
    assert!(!unknown[0].passed && unknown[0].authors_machine);
    assert_eq!(checks::ask_owners(&mut c, "tool", &commit, &sam).unwrap(), 1);
    assert_eq!(checks::ask_owners(&mut c, "tool", &commit, &sam).unwrap(), 0, "kept, not asked again");
    checks::ask_owners(&mut c, "tool", &commit, &ann).unwrap();
    let read = checks::required(&mut c, "tool", "ann/tool", &commit, &sam, true).unwrap();
    assert_eq!(read.len(), 1);
    assert!(read[0].passed && !read[0].authors_machine && read[0].name == "test");
    // when the rule wants checks off the author's machines, the author's own box does not count
    let own = checks::required(&mut c, "tool", "ann/tool", &commit, &ann, true).unwrap();
    assert!(!own[0].passed);
    // what branch protection's required checks read, on the device and on a
    // box alike: the held check of the commit, passed; outside a pull
    // request no author, so the runner counts as the author's
    let signers = c.signers();
    let held = checks::Held::from_area(commonty_git::repo::area(&mut c, "tool", false).as_mut(), &signers, "ann/tool".into());
    assert_eq!(held.checks, vec![good]);
    let runs = held.runs(&commit, None);
    assert_eq!(runs.len(), 1);
    assert!(runs[0].passed && runs[0].authors_machine && runs[0].name == b"test" && runs[0].workflow == b".commonty/workflows/ci.yml");
    // for sam's pull request, the kept statement says home1 is not his
    assert!(!held.runs(&commit, Some(&sam))[0].authors_machine);
    assert!(held.runs(&commit, Some(&ann))[0].authors_machine);
    assert!(held.runs(&"0".repeat(40), None).is_empty());
}
