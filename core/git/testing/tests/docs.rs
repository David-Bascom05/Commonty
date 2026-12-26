//! The developer documentation (docs/guide/developers) does what it says:
//! every ```sh block of every page is run, in the page's order, against a
//! fleet made up for that page (two boxes that are folders, a device whose
//! app is the test agent; nothing leaves this computer), and a ```text block
//! right after one is what it printed. What cannot run here is named in
//! NOT_RUN with the reason.
//!
//! In an output, ids of 7 or more hex digits, dates and times stand for any
//! other, and a line that is only `…` for any lines.
//!
//! The pages' programs must be on PATH: git-lfs, sshd, jq, curl, rclone, the
//! AWS command line and Python with boto3 (.github/workflows/storage.yml).
//! `commonty-cli`, `git-remote-commonty` and `git-lfs-commonty` must be built
//! beside this test:
//!   cargo build -p commonty-git -p commonty-agent
//!   cargo test -p commonty-git-testing --test docs
//! One page: COMMONTY_DOCS_PAGE=cli/examples.md
#![cfg(target_os = "linux")]
mod runner;

use commonty_agent::proto::Request;
use commonty_agent::server::Reply;
use commonty_git_testing::TestAgent;
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// (page, the block's first line, why it does not run)
const NOT_RUN: &[(&str, &str, &str)] = &[
    ("git/pull-requests.md", "commonty pr review bo/tool 4 approve --body \"Works here.\"", "another member's repository: this fleet has one member"),
    ("git/merge-queue.md", "commonty pr queue mill 7", "a pull request is queued only once a runner's checks count, and this fleet has no runner"),
    ("git/move-a-repository.md", "export OLD=https://git.example.com/ann/pond.git", "the old host is a folder here: PREPARE sets OLD"),
    ("computers/first-computer.md", "commonty computer ssh workshop -L 8080:localhost:8000 'cd site && nix run nixpkgs#python3 -- -m http.server --bind localhost 8000'", "downloads Python with Nix, and serves until Ctrl+C"),
    ("computers/ssh.md", "ssh-keygen -R workshop.ann.internal", "changes the known hosts of whoever runs this test: ssh-keygen finds them by the password file, not HOME"),
    ("computers/ports-and-names.md", "commonty computer ssh workshop -N -L 8080:localhost:8000", "runs until Ctrl+C: a_port_on_the_computer_answers_here tries the same command"),
    ("computers/ports-and-names.md", "commonty computer ssh workshop -N -R 5432:localhost:5432", "runs until Ctrl+C, and takes a fixed port"),
    ("s3/javascript.md", "npm install @aws-sdk/client-s3", "downloads a package, and this test uses no network"),
    ("s3/javascript.md", "cat > store.mjs <<'EOF'", "needs the package the block before downloads"),
];

/// What a page takes as there already: (page, commands run before its first)
const PREPARE: &[(&str, &str)] = &[(
    "git/move-a-repository.md",
    "git init -q -b main src && cd src && echo pond > a && git add a && git commit -q -m one && git branch deep-water && git tag v1.0
git clone -q --bare . ../old.git && git --git-dir=../old.git update-ref refs/pull/1/head main && cd .. && rm -rf src
export OLD=\"$HOME/old.git\"",
)];

fn docs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/guide/developers")
}

fn pages(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let p = e.unwrap().path();
        if p.is_dir() {
            pages(&p, out);
        } else if p.extension().is_some_and(|x| x == "md") {
            out.push(p);
        }
    }
    out.sort();
}

struct Block {
    lang: String,
    text: String,
    line: usize,
    /// nothing but blank lines between the block before and this one
    follows: bool,
}

fn blocks(page: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut open = false;
    let mut follows = false;
    for (n, l) in page.lines().enumerate() {
        match (l.strip_prefix("```"), open) {
            (Some(lang), false) => {
                out.push(Block { lang: lang.trim().into(), text: String::new(), line: n + 1, follows });
                open = true;
            }
            (Some(_), true) => {
                open = false;
                follows = true;
            }
            (None, true) => {
                let b = out.last_mut().unwrap();
                b.text.push_str(l);
                b.text.push('\n');
            }
            (None, false) => follows &= l.trim().is_empty(),
        }
    }
    assert!(!open, "a code block that never ends");
    out
}

// ids, dates and times made one word each
fn plain(line: &str) -> String {
    let shape = |w: &str, like: &str| w.len() == like.len() && w.bytes().zip(like.bytes()).all(|(a, b)| if b == b'0' { a.is_ascii_digit() } else { a == b });
    let mut out = String::new();
    let mut word = String::new();
    for c in line.trim_end().chars().chain(['\0']) {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | ':') {
            word.push(c);
            continue;
        }
        let bare = word.trim_end_matches(':');
        if shape(bare, "0000-00-00") {
            out.push_str("DATE");
        } else if shape(bare, "00:00") || shape(bare, "00:00:00") {
            out.push_str("TIME");
        } else if bare.len() >= 7 && bare.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            out.push_str("ID");
            out.push_str(&word[bare.len()..]);
        } else {
            out.push_str(&word);
        }
        word.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

// whether `is` is `want`, whose `…` lines stand for any lines
fn same(want: &[String], is: &[String]) -> bool {
    match want.split_first() {
        None => is.is_empty(),
        Some((w, rest)) if w == "…" => (0..=is.len()).any(|n| same(rest, &is[n..])),
        Some((w, rest)) => is.split_first().is_some_and(|(i, left)| w == i && same(rest, left)),
    }
}

/// its id, name, when it was taken, and its bytes
type Photo = (String, String, i64, Vec<u8>);

// the services the storage folder does not hold: a made-up inbox, library
// and computers, in the shapes the app answers with
#[derive(Default)]
struct MadeUp {
    photos: Mutex<Vec<Photo>>,
    album: Mutex<Vec<String>>,
    /// the one computer's folder: what its SSH server needs, and its home
    computer: PathBuf,
}

const ALBUM: &str = "5d1c0a9e7b3f48261c0a9e7b3f482610";
const MAIL: &str = "7f3a91c2e5d84b067f3a91c2e5d84b06";

impl MadeUp {
    fn serve(&self, storage: &Path, req: Request, input: Option<&Path>) -> Result<Reply, String> {
        let bytes = |v: Value, b: Vec<u8>| Ok(Reply::Then(v, vec![Box::new(std::io::Cursor::new(b)) as Box<dyn Read + Send>]));
        let entry = json!({ "id": MAIL, "read": false, "received": 1_781_172_000u64, "from": "bo", "to": "ann", "subject": "Plan for June", "date": "2026-06-11 10:00" });
        let mut photos = self.photos.lock().unwrap();
        let mut album = self.album.lock().unwrap();
        match req {
            // Files as the app answers them (app/tauri/src/agent.rs, files)
            Request::FilesList { prefix } => {
                let c = commonty_git_testing::open(storage)?;
                Ok(Reply::Json(Value::Array(
                    c.list()
                        .into_iter()
                        .filter(|l| !l.name.starts_with("git/") && prefix.as_deref().is_none_or(|p| l.name.starts_with(p)))
                        .map(|l| json!({ "name": l.name, "size": l.size, "time": l.time }))
                        .collect(),
                )))
            }
            Request::FilesGet { name } => {
                let b = commonty_git_testing::open(storage)?.get(&name).map_err(|e| e.to_string())?;
                bytes(json!({ "size": b.len() }), b)
            }
            Request::FilesPut { name, .. } => {
                let mut c = commonty_git_testing::open(storage)?;
                c.put_reader(&name, std::fs::File::open(input.ok_or("no bytes came")?).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())?;
                Ok(Reply::Json(Value::Null))
            }
            Request::FilesDelete { name } => {
                let mut c = commonty_git_testing::open(storage)?;
                c.resolve(&name).map_err(|_| format!("{name}: no such file"))?;
                c.delete(&name).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())?;
                Ok(Reply::Json(Value::Null))
            }
            Request::MailList { .. } => Ok(Reply::Json(json!({ "entries": [entry] }))),
            Request::MailRead { id } if id == MAIL => {
                Ok(Reply::Json(json!({ "entry": entry, "text": "Shall we meet on Friday?", "attachments": [{ "name": "plan.pdf" }] })))
            }
            Request::MailRead { .. } => Err("no such message".into()),
            Request::MailSend { .. } => Ok(Reply::Json(json!({}))),
            Request::PhotosImport { name, .. } => {
                let b = std::fs::read(input.ok_or("no bytes came")?).map_err(|e| e.to_string())?;
                let id = blake3::hash(&b).to_hex().to_string();
                let already = photos.iter().any(|p| p.0 == id);
                if !already {
                    photos.push((id.clone(), name, 1_781_172_000, b));
                }
                Ok(Reply::Json(json!({ "id": id, "already": already })))
            }
            Request::PhotosList { album: only, .. } => Ok(Reply::Json(json!({ "more": false, "photos":
                photos.iter().filter(|p| only.is_none() || album.contains(&p.0)).map(|p| json!({ "id": p.0, "taken": p.2, "media": "photo", "name": p.1 })).collect::<Vec<_>>() }))),
            Request::PhotosGet { id, .. } => {
                let p = photos.iter().find(|p| p.0 == id).ok_or("no such photo")?;
                bytes(json!({ "size": p.3.len(), "name": p.1 }), p.3.clone())
            }
            Request::PhotosExport { album: only, .. } => {
                Ok(Reply::Json(json!({ "ids": photos.iter().filter(|p| only.is_none() || album.contains(&p.0)).map(|p| p.0.clone()).collect::<Vec<_>>() })))
            }
            Request::PhotosAlbums => Ok(Reply::Json(json!([{ "id": ALBUM, "name": "Garden", "count": album.len() }]))),
            Request::PhotosAlbumAdd { ids, .. } => {
                album.extend(ids);
                Ok(Reply::Json(json!({ "ok": true })))
            }
            Request::PhotosAlbumRemove { ids, .. } => {
                album.retain(|i| !ids.contains(i));
                Ok(Reply::Json(json!({ "ok": true })))
            }
            Request::PhotosTrash { ids } => {
                photos.retain(|p| !ids.contains(&p.0));
                Ok(Reply::Json(json!({ "trashed": ids.len() })))
            }
            Request::ComputersList => Ok(Reply::Json(json!([{ "name": "workshop", "state": "running", "user": "ann", "address": "workshop.ann.internal" }]))),
            // its login is whoever runs this test: the SSH server is a real
            // one, and may let nobody else in
            Request::ComputersReach { name } if name == "workshop" => Ok(Reply::Json(json!({ "host": "workshop.ann.internal", "user": me(), "proxy": true }))),
            Request::ComputersKey => Ok(Reply::Json(json!({ "raw": hex(&login_key().verifying_key().to_bytes()) }))),
            Request::ComputersSign { data } => {
                use ed25519_dalek::Signer;
                let data: Vec<u8> = (0..data.len()).step_by(2).map(|i| u8::from_str_radix(&data[i..i + 2], 16).unwrap()).collect();
                Ok(Reply::Json(json!({ "signature": hex(&login_key().sign(&data).to_bytes()) })))
            }
            Request::ComputersConnect { name } if name == "workshop" => {
                let conf = self.computer.join("sshd_config");
                Ok(Reply::Pipe(json!({ "host": "workshop.ann.internal" }), Box::new(move |from, into| carry(&conf, from, into))))
            }
            Request::ComputersReach { name } | Request::ComputersConnect { name } => Err(format!("you have no computer named {name}")),
            _ => Err("not in the made-up fleet".into()),
        }
    }
}

// the device's key a computer lets in, made up
fn login_key() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&[7; 32])
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn me() -> String {
    let o = Command::new("id").arg("-un").output().unwrap();
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

const SSHD: &str = "/usr/sbin/sshd";

/// The computer `workshop`: the system's own SSH server, started for one
/// connection and spoken to over its standard input, so nothing listens. Its
/// logins land in a home of its own, never this user's; and an `ssh` in `bin`
/// that reads and keeps nothing of this user's (ssh finds ~/.ssh by the
/// password file, not HOME)
fn computer(dir: &Path, bin: &Path) {
    use base64::Engine;
    use std::os::unix::fs::PermissionsExt;
    assert!(Path::new(SSHD).is_file(), "{SSHD} is not here: install openssh-server");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let key = dir.join("host_key");
    let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key).status().unwrap();
    assert!(made.success());
    let raw = login_key().verifying_key().to_bytes();
    let blob: Vec<u8> = [&[0, 0, 0, 11][..], b"ssh-ed25519", &[0, 0, 0, 32], &raw].concat();
    std::fs::write(dir.join("authorized_keys"), format!("ssh-ed25519 {}\n", base64::engine::general_purpose::STANDARD.encode(blob))).unwrap();
    let login = dir.join("login");
    std::fs::write(&login, format!("#!/bin/sh\nexport HOME={h}\ncd {h}\nexec bash -c \"$SSH_ORIGINAL_COMMAND\"\n", h = home.display())).unwrap();
    let ssh = bin.join("ssh");
    std::fs::write(&ssh, format!("#!/bin/sh\nexec /usr/bin/ssh -F /dev/null -o UserKnownHostsFile={} \"$@\"\n", dir.join("known_hosts").display())).unwrap();
    for f in [&login, &ssh] {
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(
        dir.join("sshd_config"),
        format!(
            "HostKey {d}/host_key\nAuthorizedKeysFile {d}/authorized_keys\nPidFile none\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPermitRootLogin yes\nLogLevel QUIET\nPermitUserEnvironment no\nForceCommand {d}/login\n",
            d = dir.display()
        ),
    )
    .unwrap();
    let o = Command::new(SSHD).arg("-t").arg("-f").arg(dir.join("sshd_config")).output().unwrap();
    assert!(o.status.success(), "sshd: {} (as root it needs the folder /run/sshd)", String::from_utf8_lossy(&o.stderr));
}

// one connection's SSH server, both ways until either side ends
fn carry(conf: &Path, mut from: Box<dyn Read + Send>, mut into: Box<dyn Write + Send>) {
    let mut sshd = Command::new(SSHD).arg("-i").arg("-f").arg(conf).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let (mut to, mut out) = (sshd.stdin.take().unwrap(), sshd.stdout.take().unwrap());
    let copy = |from: &mut dyn Read, into: &mut dyn Write| {
        let mut b = [0u8; 16384];
        while let Ok(n) = from.read(&mut b) {
            if n == 0 || into.write_all(&b[..n]).and_then(|_| into.flush()).is_err() {
                break;
            }
        }
    };
    std::thread::spawn(move || copy(&mut *from, &mut to));
    copy(&mut out, &mut *into);
    drop(out);
    let _ = sshd.wait();
}

fn commands() -> PathBuf {
    let dir = Path::new(env!("CARGO_BIN_EXE_commonty-test-agent")).parent().unwrap().to_path_buf();
    for c in ["commonty-cli", "git-remote-commonty", "git-lfs-commonty"] {
        assert!(dir.join(c).is_file(), "{c} is not built: cargo build -p commonty-git -p commonty-agent");
    }
    dir
}

// eight pages at a time: each has a world of its own. A page that waits for a
// change goes alone, after them: a change is told to the whole process
fn run_pages(all: Vec<(String, String)>) -> Vec<String> {
    let (alone, all): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, text)| text.contains("commonty git wait"));
    let all = Mutex::new(all);
    let mut wrong: Vec<String> = std::thread::scope(|s| {
        let going: Vec<_> = (0..8).map(|_| s.spawn(|| {
            let mut wrong = Vec::new();
            loop {
                let Some((name, text)) = all.lock().unwrap().pop() else { return wrong };
                wrong.extend(run_page(&name, &text));
            }
        })).collect();
        going.into_iter().flat_map(|g| g.join().unwrap()).collect()
    });
    wrong.extend(alone.iter().flat_map(|(name, text)| run_page(name, text)));
    wrong
}

/// A home, two boxes that are folders and the device's app, made up for one page
struct World {
    tmp: tempfile::TempDir,
    path: std::ffi::OsString,
    agent: TestAgent,
}

impl World {
    /// A program with this world's environment and nothing of this computer's
    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("PATH", &self.path)
            .env("HOME", self.tmp.path().join("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org")
            .env("COMMONTY_AGENT", &self.agent.address);
        c
    }
}

// `logs_in`: with a computer to log in to; the rest need no SSH server
fn world(logs_in: bool) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let p = |s: &str| tmp.path().join(s);
    let (home, bin) = (p("home"), p("bin"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    // as the app names it on PATH
    std::os::unix::fs::symlink(commands().join("commonty-cli"), bin.join("commonty")).unwrap();
    let (mut c, _) = Client::init(&p("device"), "laptop").unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    drop(c);
    let made_up = MadeUp { computer: p("computer"), ..MadeUp::default() };
    if logs_in {
        computer(&p("computer"), &bin);
    }
    let agent = TestAgent::start_with(&p("device"), "ann", &p("agent/agent.sock"), Some(Box::new(move |s, r, i| made_up.serve(s, r, i)))).unwrap();
    let path = std::env::join_paths([bin, commands()].into_iter().chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    World { tmp, path, agent }
}

// one terminal's variables carried from block to block, exported or not, as a
// reader's shell keeps them
const KEEP: &str = r#"keep() { for v in $(compgen -v); do case $v in BASH*|EUID|PPID|UID|SHELLOPTS|FUNCNAME|PIPESTATUS|DIRSTACK|GROUPS|IFS|_|v|code) ;; *) declare -p "$v" ;; esac; done | sed 's/^declare -\([-a-zA-Z]*\) /declare -g\1 /; s/^declare -g- /declare -g /'; }
"#;

/// The key the S3 pages show; no such key exists
const SHOWN_KEY: (&str, &str) = ("CMTYEXAMPLEKEY234567", "cmty_sk_PASTE-YOUR-SECRET-HERE");

struct Unkept;

impl commonty_buckets::local::Keep for Unkept {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn save(&self, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

/// The app's own S3 address with a bucket `garden` held in memory, and a page
/// told its port and key in place of those it shows
fn s3(text: &str) -> (commonty_buckets::local::Running, String) {
    use commonty_buckets::local::{Local, May};
    let keys = std::sync::Arc::new(commonty_accounts_limited::store::Store::open(Box::new(Unkept)).unwrap());
    let local = Local::open(std::sync::Arc::new(commonty_buckets::store::Memory::default()), Box::new(Unkept), keys).unwrap();
    local.add_bucket("garden", [1; 32]).unwrap();
    let key = local.make_key("docs", "garden", "", May::Everything, 86_400, 10 << 30, commonty_git::repo::now()).unwrap();
    let running = local.serve(0).unwrap();
    let text = text.replace("127.0.0.1:41731", &running.address.to_string()).replace(SHOWN_KEY.0, &key.id).replace(SHOWN_KEY.1, &key.secret);
    (running, text)
}

/// A page's blocks in a home of its own; what does not hold
fn run_page(name: &str, text: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    // served until the page is done
    let (_s3, text) = if name.starts_with("s3/") {
        let (running, text) = s3(text);
        (Some(running), text)
    } else {
        (None, text.to_string())
    };
    let all = blocks(&text);
    let runs = |b: &Block| b.lang == "sh";
    if !all.iter().any(runs) {
        return wrong;
    }
    let world = world(text.contains("commonty computer ssh"));
    let p = |s: &str| world.tmp.path().join(s);
    let tmp = &world.tmp;
    std::fs::write(p("cwd"), p("home").to_str().unwrap()).unwrap();
    std::fs::write(p("vars"), "").unwrap();
    let first = PREPARE.iter().find(|(page, _)| *page == name).map(|(_, text)| Block { lang: "sh".into(), text: format!("{text}\n"), line: 0, follows: false });
    for (i, b) in first.iter().map(|b| (all.len(), b)).chain(all.iter().enumerate().filter(|(_, b)| runs(b))) {
        let first = b.text.lines().next().unwrap_or("");
        if NOT_RUN.iter().any(|(page, line, _)| *page == name && *line == first) {
            continue;
        }
        // a block that shows an exit code goes on past the failure it shows
        let strict = if b.text.contains("$?") { "" } else { "set -eo pipefail\n" };
        let script = format!(
            "{KEEP}cd \"$(cat {at}/cwd)\"; . {at}/vars\ntrap 'code=$?; pwd > {at}/cwd; keep > {at}/vars; exit $code' EXIT\n{strict}{}",
            b.text,
            at = tmp.path().display()
        );
        let file = p("block.sh");
        std::fs::write(&file, script).unwrap();
        let o = world
            .command("bash")
            .arg("-c")
            .arg("exec bash \"$0\" 2>&1")
            .arg(&file)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&o.stdout).into_owned();
        // what the block pushed started: done by the next block
        if name.starts_with("ci/") {
            runner::drain(&p("device"), "ann");
        }
        if !o.status.success() {
            wrong.push(format!("{name}:{}: ended with {:?}:\n{}\n--- it said\n{said}", b.line, o.status.code(), b.text));
            // the blocks after it build on it
            break;
        }
        if let Some(next) = all.get(i + 1).filter(|n| n.lang == "text" && n.follows) {
            let lines = |t: &str| t.trim_end().lines().map(plain).collect::<Vec<_>>();
            // the app's first question to a program: the pages say it in words
            let said = said.replace(&format!("commonty: {}\n", commonty_agent::server::WAITING), "");
            if !same(&lines(&next.text), &lines(&said)) {
                wrong.push(format!("{name}:{}: the page says\n{}--- it said\n{said}", next.line, next.text));
            }
        }
    }
    wrong
}

#[test]
fn every_block_of_the_developer_pages_runs_and_prints_what_the_page_says() {
    let mut all = Vec::new();
    pages(&docs(), &mut all);
    assert!(!all.is_empty());
    let only = std::env::var("COMMONTY_DOCS_PAGE").ok();
    let all = all
        .into_iter()
        .map(|file| (file.strip_prefix(docs()).unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&file).unwrap()))
        .filter(|(name, _)| only.as_ref().is_none_or(|o| o == name))
        .collect();
    let wrong = run_pages(all);
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n\n"));
}

// computers/ports-and-names.md: `-L` through the computer's login, tried with
// a server and a port of this test's own
#[test]
fn a_port_on_the_computer_answers_here() {
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};
    let world = world(true);
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let there = server.local_addr().unwrap().port();
    // an address of its own: the pages' servers and programs, run beside this
    // test, take ports of 127.0.0.1, and could take the one ssh is about to
    const HERE: &str = "127.0.0.2";
    let here = TcpListener::bind((HERE, 0)).unwrap().local_addr().unwrap().port();
    std::thread::spawn(move || {
        for c in server.incoming() {
            let _ = c.unwrap().write_all(b"The beans are up");
        }
    });
    let mut ssh = world
        .command("commonty")
        .args(["computer", "ssh", "workshop", "-N", "-L", &format!("{HERE}:{here}:127.0.0.1:{there}")])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    let mut said = String::new();
    while said.is_empty() && Instant::now() < until {
        match TcpStream::connect((HERE, here)) {
            Ok(mut c) => drop(c.read_to_string(&mut said)),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    // its ssh ends with the app's side of the connection
    drop(world);
    let _ = ssh.wait();
    assert_eq!(said, "The beans are up");
}

#[test]
fn what_does_not_run_is_still_on_its_page_and_says_why() {
    for (page, line, why) in NOT_RUN {
        assert!(why.len() > 20, "{page}: {line}: why?");
        let text = std::fs::read_to_string(docs().join(page)).unwrap_or_else(|e| panic!("{page}: {e}"));
        assert!(blocks(&text).iter().any(|b| b.lang == "sh" && b.text.lines().next() == Some(line)), "{page} has no block {line:?}");
    }
}

// the app a page builds is the one the device's own tests run: its blocks of
// Rust, one after the other, are that file; other pages show pieces of it
#[test]
fn the_example_app_shown_is_the_one_that_runs() {
    let read = |p: &str| std::fs::read_to_string(docs().join("../../..").join(p)).unwrap();
    let words = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let (app, screen) = (read("app/device/src/example_app.rs"), read("docs/design/example_screen.js"));
    let runs = app.split("// page: begin\n").nth(1).unwrap().split("// page: end\n").next().unwrap();
    let page = blocks(&read("docs/guide/developers/build-an-app/example-app.md"));
    let shown: String = page.iter().filter(|b| b.lang == "rust").map(|b| b.text.as_str()).collect();
    assert_eq!(words(&shown), words(runs));
    assert!(page.iter().filter(|b| b.lang == "js").all(|b| screen.contains(&b.text)));
    let shared = blocks(&read("docs/guide/developers/build-an-app/shared-spaces.md"));
    assert!(shared.iter().filter(|b| b.lang == "rust").all(|b| app.contains(&b.text)));
}

// a workflow a page only shows is one Commonty reads, on machines it knows
#[test]
fn every_workflow_shown_is_one_commonty_takes() {
    use commonty_ci_workflow::{graph::Graph, images, workflow};
    let mut all = Vec::new();
    pages(&docs(), &mut all);
    let mut seen = 0;
    for file in all {
        for b in blocks(&std::fs::read_to_string(&file).unwrap()).into_iter().filter(|b| b.lang == "yaml" && b.text.contains("jobs:")) {
            let at = format!("{}:{}", file.display(), b.line);
            let w = workflow::parse("shown.yml", b.text.as_bytes()).unwrap_or_else(|e| panic!("{at}: {e}"));
            Graph::parse(b.text.as_bytes()).unwrap_or_else(|e| panic!("{at}: {e}"));
            for j in w.jobs {
                assert!(j.runs_on.iter().any(|l| l.contains("${{")) || images::pick(&images::builtin(), &j.runs_on).is_some(), "{at}: {}: no such machine", j.id);
            }
            seen += 1;
        }
    }
    assert!(seen > 0);
}

/// Commands that work and that the help does not list
const NOT_IN_HELP: &[&str] = &["commonty git checks <repo> <commit>", "commonty computer connect <name>"];

// the reference pages give a command as its own help does, with every option
#[test]
fn every_command_of_the_reference_is_in_the_help() {
    let source = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../app/agent/src/bin/commonty-cli.rs")).unwrap();
    // a line of the help, without the note after it
    let bare = |l: &str| l.trim().split("   (").next().unwrap().trim_end_matches(['"', ';', '\\']).trim_end().to_string();
    let help: Vec<String> = source.lines().map(|l| bare(l.split_once("USAGE: &str = \"").map_or(l, |(_, first)| first))).filter(|l| l.starts_with("commonty ")).collect();
    let mut shown = 0;
    for page in ["git", "files", "mail", "photos", "computer"] {
        let text = std::fs::read_to_string(docs().join(format!("cli/{page}.md"))).unwrap();
        for b in blocks(&text).iter().filter(|b| b.lang == "text") {
            for l in b.text.lines().filter(|l| l.starts_with(&format!("commonty {page} "))) {
                assert!(help.contains(&bare(l)) || NOT_IN_HELP.contains(&l), "cli/{page}.md:{}: the help has no such line: {l}", b.line);
                shown += 1;
            }
        }
    }
    assert!(shown > 30, "{shown} commands shown");
}

// a code block says what it is, so one that should run is never missed, and
// nothing names a real host of Commonty's in a command
#[test]
fn every_code_block_says_what_it_is() {
    let mut all = Vec::new();
    pages(&docs(), &mut all);
    for file in all {
        for b in blocks(&std::fs::read_to_string(&file).unwrap()) {
            let at = format!("{}:{}", file.display(), b.line);
            assert!(["sh", "text", "yaml", "json", "toml", "ini", "python", "js", "rust", "powershell"].contains(&b.lang.as_str()), "{at}: {:?}", b.lang);
            assert!(!b.lang.starts_with("sh") || !b.text.contains(".commonty.org"), "{at}: a command names a real host");
        }
    }
}

#[test]
fn outputs_are_compared_but_for_ids_dates_and_left_out_lines() {
    let l = |s: &str| s.lines().map(plain).collect::<Vec<_>>();
    assert!(same(&l("v1  2026-06-11 10:00  First"), &l("v1  2027-01-02 03:04  First")));
    assert!(same(&l("[main 0a1b2c3] x"), &l("[main ffffff9] x")));
    assert!(!same(&l("one\ntwo"), &l("one\nthree")));
    assert!(same(&l("one\n…\nfour"), &l("one\ntwo\nthree\nfour")));
    assert!(!same(&l("one\n…\nfour"), &l("one\ntwo")));
}
