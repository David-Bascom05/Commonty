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
//! The pages' programs must be on PATH: jq, curl, rclone, the AWS command
//! line and Python with boto3 (.github/workflows/app.yml).
//! `commonty-cli`, `git-remote-commonty` and `git-lfs-commonty` must be built
//! beside this test:
//!   cargo build -p commonty-git -p commonty-agent
//!   cargo test -p commonty-git-testing --test docs
//! One page: COMMONTY_DOCS_PAGE=cli/examples.md
#![cfg(target_os = "linux")]

use commonty_agent::proto::Request;
use commonty_agent::server::Reply;
use commonty_git_testing::TestAgent;
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// (page, the block's first line, why it does not run)
const NOT_RUN: &[(&str, &str, &str)] = &[
    ("s3/javascript.md", "npm install @aws-sdk/client-s3", "downloads a package, and this test uses no network"),
    ("s3/javascript.md", "cat > store.mjs <<'EOF'", "needs the package the block before downloads"),
];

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
            _ => Err("not in the made-up fleet".into()),
        }
    }
}

fn commands() -> PathBuf {
    let dir = Path::new(env!("CARGO_BIN_EXE_commonty-test-agent")).parent().unwrap().to_path_buf();
    for c in ["commonty-cli", "git-remote-commonty", "git-lfs-commonty"] {
        assert!(dir.join(c).is_file(), "{c} is not built: cargo build -p commonty-git -p commonty-agent");
    }
    dir
}

// eight pages at a time: each has a world of its own
fn run_pages(all: Vec<(String, String)>) -> Vec<String> {
    let all = Mutex::new(all);
    std::thread::scope(|s| {
        let going: Vec<_> = (0..8).map(|_| s.spawn(|| {
            let mut wrong = Vec::new();
            loop {
                let Some((name, text)) = all.lock().unwrap().pop() else { return wrong };
                wrong.extend(run_page(&name, &text));
            }
        })).collect();
        going.into_iter().flat_map(|g| g.join().unwrap()).collect()
    })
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

fn world() -> World {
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
    let made_up = MadeUp::default();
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
    let world = world();
    let p = |s: &str| world.tmp.path().join(s);
    let tmp = &world.tmp;
    std::fs::write(p("cwd"), p("home").to_str().unwrap()).unwrap();
    std::fs::write(p("vars"), "").unwrap();
    for (i, b) in all.iter().enumerate().filter(|(_, b)| runs(b)) {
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

#[test]
fn what_does_not_run_is_still_on_its_page_and_says_why() {
    for (page, line, why) in NOT_RUN {
        assert!(why.len() > 20, "{page}: {line}: why?");
        let text = std::fs::read_to_string(docs().join(page)).unwrap_or_else(|e| panic!("{page}: {e}"));
        assert!(blocks(&text).iter().any(|b| b.lang == "sh" && b.text.lines().next() == Some(line)), "{page} has no block {line:?}");
    }
}

/// Commands that work and that the help does not list
const NOT_IN_HELP: &[&str] = &["commonty git checks <repo> <commit>", "commonty computer connect <name>"];

// the reference pages give a command as its own help does, with every option
#[test]
fn every_command_of_the_reference_is_in_the_help() {
    let o = Command::new(commands().join("commonty-cli")).arg("help").output().unwrap();
    let said = [o.stdout, o.stderr].concat();
    // a line of the help, without the note after it
    let bare = |l: &str| l.trim().split("   (").next().unwrap().trim_end().to_string();
    let help: Vec<String> = String::from_utf8(said).unwrap().lines().map(|l| bare(l.strip_prefix("commonty: ").unwrap_or(l))).filter(|l| l.starts_with("commonty ")).collect();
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
