// CI logs and artifacts in storage (docs/design/ci.md): see the test below.
use commonty_git::{record::hex, starts};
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

fn runs(site: &str) -> serde_json::Value {
    let (code, b) = get(&format!("{site}/api/v1/repos/ann/logs/runs"));
    assert_eq!(code, 200);
    serde_json::from_slice(&b).unwrap()
}

fn run(id: &str) -> commonty_git::ci::Run {
    commonty_git::ci::Run {
        run: id.into(),
        commit: String::new(),
        workflow: ".commonty/workflows/ci.yml".into(),
        job: "build".into(),
        conclusion: "success".into(),
        started: 100,
        finished: 160,
    }
}

// A CI run's log and artifact kept where the repository is (docs/design/ci.md,
// Logs; Artifacts): public, the log masked before it leaves the device, both
// on every box and served by the box; deleted, gone from the boxes; private,
// encrypted in storage with nothing in the clear, and following the
// repository when it goes private or is renamed.
#[test]
fn ci_logs_and_artifacts_in_storage() {
    use commonty_git::ci;
    use commonty_git::record::OutputKind;
    let w = World::new();
    let owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Logs\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/logs", "main"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "logs"]).unwrap();

    let secret = "hunter2-very-secret";
    let log = w.p("build.log");
    std::fs::write(&log, format!("step 1\nusing token {secret}\ndone\n")).unwrap();
    let art = w.p("dist.bin");
    let artifact = noise(70_000, 3);
    std::fs::write(&art, &artifact).unwrap();
    let files = |log: &Path| {
        vec![
            ci::File { name: "log".into(), kind: OutputKind::Log, path: log.to_path_buf() },
            ci::File { name: "dist/app.bin".into(), kind: OutputKind::Artifact, path: art.clone() },
        ]
    };
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    let rec = ci::store(&mut c, "logs", run("r1"), &files(&log), &[secret.into()], &fresh).unwrap();
    assert_eq!(rec.outputs.len(), 2);
    // the secret never reached a box; the artifact is on both, in the clear
    assert!(!boxes_hold(&w, secret.as_bytes()));
    assert!(boxes_hold(&w, &artifact[1000..1064]));
    // the device reads the masked log back
    let back = w.p("back.log");
    ci::read(&mut c, "logs", "r1", "log", &back).unwrap();
    assert_eq!(std::fs::read_to_string(&back).unwrap(), "step 1\nusing token ***\ndone\n");
    drop(c);

    // a box serves the run and its outputs to anyone
    let names = w.p("names");
    std::fs::write(&names, format!("ann {}\n", hex(&owner))).unwrap();
    let (l, site) = listen();
    let shared = Arc::new(Shared::new(&w.p("state"), &site));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    serve(l, shared.clone());
    let v = runs(&site);
    assert_eq!(v["runs"][0]["run"], "r1", "{v}");
    let outs = v["runs"][0]["outputs"].as_array().unwrap().clone();
    let url = |name: &str| outs.iter().find(|o| o["name"] == name).unwrap()["url"].as_str().unwrap().to_string();
    assert_eq!(get(&url("log")).1, b"step 1\nusing token ***\ndone\n".to_vec());
    assert_eq!(get(&url("dist/app.bin")).1, artifact);

    // a record a box made up, or one for another repository, counts for nothing
    let d = w.p("box1").join("git/pub/logs/ci");
    let junk = b"CGR1 not a record";
    std::fs::write(d.join(hex(blake3::hash(junk).as_bytes())), junk).unwrap();
    s.scan();
    assert_eq!(runs(&site)["runs"].as_array().unwrap().len(), 1);

    // deleted: the record says so and the outputs leave the boxes
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    ci::delete(&mut c, "logs", "r1", &fresh).unwrap();
    assert!(!boxes_hold(&w, &artifact[1000..1064]));
    assert!(ci::runs(&mut c, "logs").unwrap()["r1"].deleted);
    drop(c);
    s.scan();
    assert!(runs(&site)["runs"].as_array().unwrap().is_empty());
    assert_eq!(get(&url("dist/app.bin")).0, 404);

    // a second run, then the repository goes private: the run goes with it,
    // encrypted, and nothing of it stays on a box in the clear
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    ci::store(&mut c, "logs", run("r2"), &files(&log), &[secret.into()], &fresh).unwrap();
    // with what started it, written once however many jobs the run has
    let mut context = serde_json::to_value(commonty_ci_workflow::context::Context::default()).unwrap();
    context["github"] = serde_json::json!({ "actor": "ann" });
    let spec: commonty_git::dispatch::JobSpec = serde_json::from_value(serde_json::json!({
        "job": "0".repeat(64), "repo": "logs", "public": true, "commit": "a".repeat(40), "workflow": "ci.yml",
        "workflow_digest": "", "workflow_name": "ci", "job_name": "build", "needs": [], "runs_on": [], "image": null,
        "environment": null, "oidc": false, "audiences": [], "event": "push", "branch": "topic-beans", "runs": "any-box", "secrets": "none",
        "context": context, "run_id": 7, "queued": 7,
    })).unwrap();
    let notes = || std::fs::read_dir(w.p("box1").join("git/pub/logs/starts")).map_or(0, |d| d.count());
    let held = |c: &mut Client, repo: &str| starts::list(c, repo).into_values().map(|b| (b.event, b.branch, b.actor)).collect::<Vec<_>>();
    let by = vec![("push".to_string(), "topic-beans".to_string(), "ann".to_string())];
    starts::keep(&mut c, "logs", &spec, &fresh).unwrap();
    starts::keep(&mut c, "logs", &spec, &fresh).unwrap();
    assert_eq!((notes(), held(&mut c, "logs")), (1, by.clone()));
    drop(c);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["private", "logs"]).unwrap();
    assert!(!boxes_hold(&w, &artifact[1000..1064]));
    assert!(!boxes_hold(&w, b"topic-beans"));
    let mut c = Client::open(&w.p("laptop")).unwrap();
    assert_eq!(held(&mut c, "logs"), by);
    let back = w.p("back.bin");
    ci::read(&mut c, "logs", "r2", "dist/app.bin", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), artifact);

    // private: the log is masked too (anyone who may read the repository
    // reads its logs), and stored encrypted: the secret is in no stored
    // byte, on the boxes or in this device's own storage folder
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    ci::store(&mut c, "logs", run("r3"), &files(&log), &[secret.into()], &fresh).unwrap();
    assert!(!boxes_hold(&w, secret.as_bytes()));
    ci::read(&mut c, "logs", "r3", "log", &back).unwrap();
    assert_eq!(std::fs::read_to_string(&back).unwrap(), "step 1\nusing token ***\ndone\n");
    let mut stored = Vec::new();
    files_under(&w.p("laptop"), &mut stored);
    assert!(stored.iter().all(|f| {
        let b = std::fs::read(f).unwrap_or_default();
        !b.windows(secret.len()).any(|x| x == secret.as_bytes())
    }));
    drop(c);
    s.scan();
    assert!(shared.entry("ann", "logs").is_none());

    // renamed, its runs follow it under the new name
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    commonty_git::repo::rename(&mut c, "logs", "builds", &fresh).unwrap();
    let after = ci::runs(&mut c, "builds").unwrap();
    assert!(after.contains_key("r2") && after.contains_key("r3"), "{:?}", after.keys());
    assert_eq!(held(&mut c, "builds"), by);
    ci::read(&mut c, "builds", "r3", "dist/app.bin", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), artifact);
}
