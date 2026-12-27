//! The first time a repository is opened on a device: its page is there
//! before its copy is whole (commonty_git's early)
use crate::git::GitExt;
use commonty_app_device::device::Device;
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::{second, with_slow_box, Slow, PLACE};
use commonty_git::app::Local;
use commonty_storage::{boxes::PieceStore, client::Client};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A box at the end of a line: each call a round trip, all of them sharing
/// what the line carries
struct Line {
    at: Arc<Slow>,
    trip: Duration,
    // bytes a second; none: as fast as it goes
    rate: Option<u64>,
    free: Mutex<Instant>,
}

impl Line {
    fn carry(&self, bytes: usize) {
        std::thread::sleep(self.trip);
        let Some(rate) = self.rate else { return };
        let until = {
            let mut free = self.free.lock().unwrap();
            *free = (*free).max(Instant::now()) + Duration::from_secs_f64(bytes as f64 / rate as f64);
            *free
        };
        std::thread::sleep(until.saturating_duration_since(Instant::now()));
    }
}

impl PieceStore for Line {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> { self.at.put(name, bytes) }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.at.get(name).inspect(|b| self.carry(b.len())) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.at.get_range(name, offset, len).inspect(|b| self.carry(b.len())) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.carry(0); self.at.exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.at.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.carry(0); self.at.list(prefix) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> { self.carry(0); self.at.list_page(prefix, after, limit) }
    fn free(&self) -> std::io::Result<u64> { self.at.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.at.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.at.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

fn git(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git").arg("-C").arg(dir)
        .args(["-c", "user.name=maria", "-c", "user.email=maria@example.org", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// Bytes that do not compress, others for each `seed`
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..n.div_ceil(8)).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).take(n).collect()
}

/// maria's `garden`, pushed in `pushes` of `files` files of `size` each, and
/// her second device, new, at the end of a line
fn new_device(tmp: &Path, pushes: usize, files: usize, size: usize, rate: Option<u64>, trip: u64) -> Client {
    let (d, slow) = with_slow_box(&tmp.join("one"));
    pushed(&d, tmp, pushes, files, size);
    let mut c = second(&d, &tmp.join("two"), &slow);
    c.attach(PLACE, "r", "h", "box", Arc::new(Line { at: slow, trip: Duration::from_millis(trip), rate, free: Mutex::new(Instant::now()) }));
    c
}

fn pushed(d: &Device, tmp: &Path, pushes: usize, files: usize, size: usize) {
    let work = tmp.join("work");
    std::fs::create_dir_all(work.join("assets")).unwrap();
    std::fs::create_dir_all(work.join("src")).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    let kept = tmp.join("pushed");
    std::fs::create_dir_all(&kept).unwrap();
    let mut listed = std::collections::BTreeMap::new();
    for push in 0..pushes {
        for f in 0..files {
            std::fs::write(work.join(format!("assets/{push}-{f}.bin")), noise((push * files + f) as u64 + 1, size)).unwrap();
        }
        std::fs::write(work.join("README.md"), format!("# Garden\n\nPush {push}\n")).unwrap();
        std::fs::write(work.join("src/main.rs"), format!("fn main() {{ println!(\"{push}\"); }}\n")).unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", &format!("Push {push}")]);
        let g = commonty_git::gitcli::Git::at(&work.join(".git"));
        let tip = g.rev_parse("main").unwrap();
        d.with_client_mut(|c| {
            let up = [commonty_git::repo::Update { src: Some(tip.clone()), dst: "refs/heads/main".into(), force: false }];
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            let (answers, _) = commonty_git::repo::push(c, &g, "first-garden", "maria", &up, &listed, &fresh, &kept, &|_, _| true);
            answers.into_iter().try_for_each(|(_, a)| a)
        }).unwrap();
        listed.insert("refs/heads/main".to_string(), tip);
    }
    commonty_app_device::testing::until_whole(d);
}

fn page() -> [Value; 4] {
    [json!({ "do": "repo", "repo": "first-garden" }), json!({ "do": "tree", "repo": "first-garden" }), json!({ "do": "commits", "repo": "first-garden" }), json!({ "do": "readme", "repo": "first-garden" })]
}

fn act(v: &Value) -> commonty_git::app::Action {
    crate::git::action(v.clone()).unwrap()
}

/// When the list, each part of the front page, and the whole copy were there
fn open(tmp: &Path, c: &mut Client) -> (Vec<(String, Duration, Value)>, Duration) {
    let local = Local::new(&tmp.join("two/git"), "maria");
    let began = Instant::now();
    let list = local.run(c, act(&json!({ "do": "repos" }))).unwrap();
    let mut got = vec![("repos".to_string(), began.elapsed(), list)];
    let going = local.beginning("first-garden");
    let whole = std::thread::scope(|s| {
        let behind = s.spawn(|| {
            let _going = going;
            local.run(c, act(&page()[0])).unwrap();
            began.elapsed()
        });
        for a in page() {
            if let Some(v) = local.early(&act(&a)) {
                got.push((a["do"].as_str().unwrap().into(), began.elapsed(), v.unwrap()));
            }
        }
        behind.join().unwrap()
    });
    (got, whole)
}

// a name no other test pushes to: a push says so by name to the whole process
#[test]
fn the_front_page_is_there_before_the_copy_is_whole() {
    let tmp = tempfile::tempdir().unwrap();
    // two pushes of 12 MiB each on a line of 6 MiB a second
    let mut c = new_device(tmp.path(), 2, 6, 2 << 20, Some(6 << 20), 2);
    let (got, whole) = open(tmp.path(), &mut c);
    assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["repos", "repo", "tree", "commits", "readme"]);
    for (what, at, _) in &got {
        assert!(*at < whole / 2, "{what} at {at:?}, the copy at {whole:?}");
    }
    let of = |what: &str| &got.iter().find(|g| g.0 == what).unwrap().2;
    assert_eq!(of("repos")[0]["name"], "first-garden");
    assert_eq!(of("readme")["text"], "# Garden\n\nPush 1\n");
    // the whole copy says the same, but for the files' sizes and the language
    let local = Local::new(&tmp.path().join("two/git"), "maria");
    assert!(!local.cold("first-garden") && !tmp.path().join("two/git/kept/first-garden/first.git").exists());
    let now = |i: usize| local.quick(&act(&page()[i])).unwrap().unwrap();
    assert_eq!(&now(2), of("commits"));
    assert_eq!(&now(3), of("readme"));
    let names = |t: &Value| t["entries"].as_array().unwrap().iter().map(|e| (e["name"].clone(), e["id"].clone())).collect::<Vec<_>>();
    assert_eq!(names(&now(1)), names(of("tree")));
    assert_eq!(of("repo")["commits"], 2);
    assert_eq!(now(0)["language"], "rust");
}

/// The app itself: every read of the page asked at once, on a device whose
/// copy was taken away, and the copy whole behind them
#[test]
fn the_app_fetches_a_first_copy_once_behind_the_page() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("one");
    std::fs::create_dir_all(&dir).unwrap();
    write_bound(&dir, &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let (d, _) = with_slow_box(&dir);
    pushed(&d, tmp.path(), 2, 3, 2 << 20);
    let local = crate::git::local(&d, &dir.join("git"), "maria");
    assert!(local.cold("first-garden"));
    let list = d.git_in(None, act(&json!({ "do": "repos" }))).unwrap();
    assert_eq!(list[0]["name"], "first-garden");
    assert!(local.cold("first-garden"), "the list made the copy");
    let ask = |a: &Value| d.git_in(None, act(a)).unwrap();
    let got: Vec<Value> = std::thread::scope(|s| page().map(|a| s.spawn(move || ask(&a))).into_iter().map(|t| t.join().unwrap()).collect());
    assert_eq!(got[3]["text"], "# Garden\n\nPush 1\n");
    assert_eq!(got[2]["commits"].as_array().unwrap().len(), 2);
    // a file only the whole copy has, waited for
    let blob = ask(&json!({ "do": "blob", "repo": "first-garden", "path": "assets/0-0.bin" }));
    assert_eq!(blob["size"], 2 << 20);
    assert!(d.git_in(None, act(&json!({ "do": "repo", "repo": "nothing" }))).is_err());
    let began = Instant::now();
    while local.cold("first-garden") || dir.join("git/kept/first-garden/first.git").exists() {
        assert!(began.elapsed() < Duration::from_secs(30), "never whole");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The app's fresh look answers with the list, and makes the first copies
/// behind it without the repository ever opened
#[test]
fn the_app_makes_first_copies_behind_the_list() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("one");
    std::fs::create_dir_all(&dir).unwrap();
    write_bound(&dir, &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let (d, _) = with_slow_box(&dir);
    pushed(&d, tmp.path(), 2, 3, 2 << 20);
    let local = crate::git::local(&d, &dir.join("git"), "maria");
    assert!(local.cold("first-garden"));
    let list = d.git_in(None, act(&json!({ "do": "refresh" }))).unwrap();
    assert_eq!(list[0]["name"], "first-garden");
    let began = Instant::now();
    while !local.uncopied().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(30), "never copied");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Measured by hand: cargo test -p commonty-app-git first_opening -- --ignored --nocapture
#[test]
#[ignore = "about a minute: 300 MB over a line of 50 Mbit/s"]
fn first_opening_of_300_mb() {
    let pushes: usize = std::env::var("PUSHES").ok().and_then(|p| p.parse().ok()).unwrap_or(1);
    let tmp = tempfile::tempdir().unwrap();
    let mut c = new_device(tmp.path(), pushes, 150 / pushes, 2 << 20, Some(6_250_000), 40);
    let (got, whole) = open(tmp.path(), &mut c);
    for (what, at, _) in got {
        println!("{what}: {at:.1?}");
    }
    println!("whole: {whole:.1?}");
}

/// While the large files of one never opened here are held back, every folder
/// opens, every file is found and those of code are read
#[test]
fn folders_behind_large_files_open_before_these_come() {
    use crate::gitworld::{World, BOX_GATE};
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    w.push_large("shelves", 24, 50, 10).unwrap();
    commonty_git::app::tell_moved("shelves");
    BOX_GATE.shut(commonty_git::early::MOST);
    let asked = [json!({ "do": "tree", "path": "crates/kernel/src" }), json!({ "do": "tree", "path": "tests/shapes" }), json!({ "do": "tree", "path": "models" }),
        json!({ "do": "paths" }), json!({ "do": "blob", "path": "crates/kernel/src/part299.rs" }), json!({ "do": "commits", "path": "docs", "limit": 1 })];
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        for a in &asked {
            let (w, tell) = (&w, tell.clone());
            s.spawn(move || {
                let mut v = a.clone();
                v["repo"] = json!("shelves");
                let v = act(&v);
                let _ = tell.send((a, w.first(&v, |copy| { std::thread::spawn(copy); }).unwrap_or_else(|| w.run(v))));
            });
        }
        let got: Vec<_> = asked.iter().map_while(|_| told.recv_timeout(Duration::from_secs(15)).ok()).collect();
        let cold = w.local().cold("shelves");
        BOX_GATE.open();
        assert!(cold, "the copy was whole: nothing is shown by this");
        assert_eq!(got.len(), asked.len(), "waited for the copy: {:?}", asked.iter().filter(|a| got.iter().all(|(g, _)| g != a)).collect::<Vec<_>>());
        for (a, v) in got {
            let v = v.unwrap();
            match (a["do"].as_str().unwrap(), a["path"].as_str()) {
                ("tree", p) => assert_eq!(v["entries"].as_array().unwrap().len(), match p { Some("models") => 10, Some("tests/shapes") => 170, _ => 300 }),
                ("paths", _) => assert!(v.as_array().unwrap().contains(&json!("tests/shapes/part169.rs"))),
                ("blob", _) => assert!(v["text"].as_str().unwrap().starts_with("line 0: ")),
                _ => assert_eq!(v["commits"][0]["summary"], "Build 0"),
            }
        }
    });
}

/// Measured by hand, what a person sees of one of 300 MB with 5,000 commits,
/// 1,000 files of code and 131 models, never opened here, over 50 Mbit/s:
/// cargo test -p commonty-app-git at_1_5_and_20 -- --ignored --nocapture
#[test]
#[ignore = "about two minutes: 300 MB over a line of 50 Mbit/s"]
fn what_is_there_at_1_5_and_20_seconds() {
    use crate::gitworld::{World, BOX_MS, BOX_RATE};
    use std::sync::atomic::Ordering::Relaxed;
    let mb: usize = std::env::var("MB").ok().and_then(|m| m.parse().ok()).unwrap_or(300);
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    w.push_large("seen", mb, 5000, 131).unwrap();
    if let Ok(kind) = std::env::var("EXTRA") {
        let work = tmp.path().join("work-seen");
        let work = if work.exists() { work } else { std::fs::read_dir(tmp.path()).unwrap().flatten().map(|e| e.path()).inspect(|p| println!("{p:?}")).find(|p| p.ends_with("work-seen")).unwrap() };
        let sh = format!(r#"set -e; cd {}
          git rev-list HEAD > ../l; git rev-parse 'HEAD^{{tree}}' >> ../l
          git ls-tree -r -t -l HEAD | awk '$2=="tree" || $4+0 <= 262144 {{print $3}}' >> ../l
          if [ {kind} = trees ]; then git rev-list --objects HEAD | cut -d' ' -f1 | git cat-file --batch-check='%(objecttype) %(objectname)' | awk '$1=="tree"{{print $2}}' >> ../l; fi
          sort -u ../l > ../m; git -c pack.compression=6 pack-objects --stdout -q --delta-base-offset < ../m > ../extra.pack; ls -l ../extra.pack; wc -l ../m"#, work.display());
        let t = Instant::now();
        let o = std::process::Command::new("bash").args(["-c", &sh]).output().unwrap();
        println!("{} {} in {:.1?}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr), t.elapsed());
        let b = std::fs::read(work.join("../extra.pack")).unwrap();
        let mut c = commonty_storage::client::Client::open(&w.storage()).unwrap();
        {
            let mut a = commonty_git::repo::area(&mut c, "seen", false);
            a.put_all(Some((commonty_git::record::hex(&commonty_git::record::id_of(&b)).as_str(), &b)), &[]).unwrap();
            a.done().unwrap();
        }
        c.sync().unwrap();
        assert!(c.reclaim_cache() > 0);
    }
    commonty_git::app::tell_moved("seen");
    BOX_RATE.store(6_250_000, Relaxed);
    BOX_MS.store(40, Relaxed);
    let began = Instant::now();
    let ask = |v: &Value| {
        let a = act(v);
        w.first(&a, |copy| { std::thread::spawn(copy); }).unwrap_or_else(|| w.run(a))
    };
    let count = |v: &Value| v.as_array().or(v["paths"].as_array()).map_or(0, Vec::len);
    std::thread::scope(|s| {
        for (what, v) in [
            ("front: files", json!({ "do": "tree" })), ("front: README", json!({ "do": "readme" })), ("front: commits", json!({ "do": "commits" })),
            ("folder app/screens", json!({ "do": "tree", "path": "app/screens" })), ("folder assets", json!({ "do": "tree", "path": "assets" })),
            ("folder crates/kernel/src", json!({ "do": "tree", "path": "crates/kernel/src" })), ("folder models", json!({ "do": "tree", "path": "models" })),
            ("folder tests/shapes", json!({ "do": "tree", "path": "tests/shapes" })), ("history of docs", json!({ "do": "commits", "path": "docs", "limit": 1 })),
            ("file crates/kernel/src/part299.rs", json!({ "do": "blob", "path": "crates/kernel/src/part299.rs" })),
        ] {
            let ask = &ask;
            s.spawn(move || {
                let mut v = v;
                v["repo"] = json!("seen");
                let ok = ask(&v).is_ok();
                println!("{:6.1} s  {what}{}", began.elapsed().as_secs_f32(), if ok { "" } else { ": failed" });
            });
        }
        s.spawn(|| {
            let mut had = 0;
            loop {
                let got = ask(&json!({ "do": "paths", "repo": "seen" })).unwrap();
                if count(&got) > had {
                    had = count(&got);
                    println!("{:6.1} s  Go to file finds {had} files", began.elapsed().as_secs_f32());
                }
                if got["more"] != json!(true) { break }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    });
    while w.local().cold("seen") { std::thread::sleep(Duration::from_millis(100)) }
    println!("{:6.1} s  the copy is whole", began.elapsed().as_secs_f32());
    BOX_RATE.store(0, Relaxed);
    BOX_MS.store(0, Relaxed);
}

/// The walk's own world opens a large repository as the app does: its front
/// page before its copy is whole. MB=300 for one as large as people have
#[test]
fn the_walks_world_opens_a_large_one_before_its_copy_is_whole() {
    use crate::gitworld::{World, BOX_MS, BOX_RATE};
    use std::sync::atomic::Ordering::Relaxed;
    let mb: usize = std::env::var("MB").ok().and_then(|m| m.parse().ok()).unwrap_or(24);
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    let ask = |v: Value| w.run(act(&v)).unwrap();
    let began = Instant::now();
    w.push_large("first-workshop", mb, 5000, 131).unwrap();
    println!("pushed {mb} MB in {:.1?}", began.elapsed());
    commonty_git::app::tell_moved("first-workshop");
    assert!(w.local().cold("first-workshop"));
    // 50 Mbit/s, 40 ms away
    BOX_RATE.store(6_250_000, Relaxed);
    BOX_MS.store(40, Relaxed);
    let began = Instant::now();
    let got: Vec<Value> = std::thread::scope(|s| {
        let w = &w;
        ["repo", "tree", "commits", "readme"].map(|d| s.spawn(move || {
            let v = w.first(&act(&json!({ "do": d, "repo": "first-workshop" })), |copy| { std::thread::spawn(copy); }).unwrap().unwrap();
            println!("{d} after {:.1?}", began.elapsed());
            v
        })).into_iter().map(|t| t.join().unwrap()).collect()
    });
    let page = began.elapsed();
    assert!(w.local().cold("first-workshop"), "the page waited for the whole copy");
    BOX_RATE.store(0, Relaxed);
    BOX_MS.store(0, Relaxed);
    assert_eq!(got[3]["text"], "# Workshop\n\nBuild 4999\n");
    assert_eq!(got[2]["commits"][0]["summary"], "Build 4999");
    // a model kept as a Git LFS object, once the copy is there
    let model = ask(json!({ "do": "bytes", "repo": "first-workshop", "path": "models/post-130.stl" }));
    println!("page {page:.1?}, a model after {:.1?}: {model:.60}", began.elapsed());
    assert!(model["size"].as_u64().unwrap() > 1000, "{model}");
}

/// A large repository made on another device: the fresh look lists it at
/// once and answers, and never waits for its first copy
#[test]
fn a_fresh_look_lists_a_large_one_before_its_copy() {
    let tmp = tempfile::tempdir().unwrap();
    // 12 MiB on a line of 4 MiB a second
    let mut c = new_device(tmp.path(), 1, 6, 2 << 20, Some(4 << 20), 2);
    let local = Local::new(&tmp.path().join("two/git"), "maria");
    let began = Instant::now();
    let list = local.run(&mut c, act(&json!({ "do": "refresh" }))).unwrap();
    let took = began.elapsed();
    assert_eq!(list[0]["name"], "first-garden");
    assert!(took < Duration::from_millis(1500), "the list came after {took:?}");
    // its copy is left to be made behind the list, which then has it whole
    assert_eq!(local.uncopied(), ["first-garden"]);
    let card = local.run(&mut c, act(&json!({ "do": "repo", "repo": "first-garden" }))).unwrap();
    assert!(local.uncopied().is_empty());
    let list = local.run(&mut c, act(&json!({ "do": "refresh" }))).unwrap();
    assert_eq!(list, json!([card]));
}

/// A repository made on another device once this one had read its list whole:
/// it stays in the list while its copy is still to come
#[test]
fn a_repository_from_another_device_stays_in_the_list() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("one"));
    pushed(&d, tmp.path(), 1, 1, 1 << 10);
    let mut c = second(&d, &tmp.path().join("two"), &slow);
    let local = Local::new(&tmp.path().join("two/git"), "maria");
    let garden = std::collections::BTreeSet::from(["first-garden".to_string()]);
    let both = std::collections::BTreeSet::from(["first-garden".to_string(), "first-shed".to_string()]);
    local.run(&mut c, act(&json!({ "do": "refresh" }))).unwrap();
    local.run(&mut c, act(&json!({ "do": "repo", "repo": "first-garden" }))).unwrap();
    let names = |c: &mut Client, action: &str| {
        let list = local.run(c, act(&json!({ "do": action }))).unwrap();
        list.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!((names(&mut c, "refresh"), names(&mut c, "repos")), (garden.clone(), garden));
    let one = Local::new(&tmp.path().join("one/git"), "maria");
    d.with_client_mut(|c| one.run(c, act(&json!({ "do": "create", "repo": "first-shed", "description": "", "public": false })))).unwrap();
    commonty_app_device::testing::until_whole(&d);
    c.sync().unwrap();
    assert_eq!(names(&mut c, "refresh"), both);
    assert_eq!(local.uncopied(), ["first-shed"]);
    assert_eq!(names(&mut c, "repos"), both);
    // and after a change here dropped the kept list
    local.forget_cards();
    assert_eq!(names(&mut c, "repos"), both);
    assert_eq!(names(&mut c, "refresh"), both);
    assert_eq!(local.uncopied(), ["first-shed"]);
}

struct Gated(Arc<Slow>, Arc<crate::gitworld::Gate>);

impl PieceStore for Gated {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> { self.0.put(name, bytes) }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.0.get(name).inspect(|b| self.1.pass(b.len())) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(name, offset, len).inspect(|b| self.1.pass(b.len())) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.0.exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.0.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.0.list(prefix) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> { self.0.list_page(prefix, after, limit) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

/// The app itself, its box holding back the large part of a repository:
/// every tab beside Code is there all the same
#[test]
fn no_tab_waits_for_a_large_repository_to_come_in() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("one");
    std::fs::create_dir_all(&dir).unwrap();
    write_bound(&dir, &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let (d, slow) = with_slow_box(&dir);
    pushed(&d, tmp.path(), 1, 12, 2 << 20);
    let gate = Arc::new(crate::gitworld::Gate::new());
    // what this device pushed is on the box alone, as on a new one
    let cache = d.read_copy().unwrap().dir().join("cache");
    for f in std::fs::read_dir(&cache).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    let held = Arc::new(Gated(slow, gate.clone()));
    d.with_client_mut(|c| { c.attach(PLACE, "r", "h", "box", held); Ok(()) }).unwrap();
    gate.shut(commonty_git::early::MOST);
    let local = crate::git::local(&d, &dir.join("git"), "maria");
    let tip = d.git_in(None, act(&page()[2])).unwrap()["commits"][0]["id"].clone();
    let of = |v: Value| { let mut v = v; v["repo"] = json!("first-garden"); v };
    let asked = [json!({ "do": "issues", "kind": "issue", "state": "open" }), json!({ "do": "issues", "kind": "pull", "state": "closed" }), json!({ "do": "branches" }), json!({ "do": "tags" }),
        json!({ "do": "releases" }), json!({ "do": "packages" }), json!({ "do": "runs" }), json!({ "do": "caches" }), json!({ "do": "actions" }), json!({ "do": "watch" }), json!({ "do": "rulesets" }),
        json!({ "do": "about" }), json!({ "do": "images" }), json!({ "do": "activity" })];
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        for a in &asked {
            let (d, tell, a) = (&d, tell.clone(), of(a.clone()));
            s.spawn(move || { let v = d.git_in(None, act(&a)); let _ = tell.send((a["do"].as_str().unwrap().to_string(), v)); });
        }
        let mut left: Vec<String> = asked.iter().map(|a| a["do"].as_str().unwrap().to_string()).collect();
        let mut wrong = Vec::new();
        while !left.is_empty() {
            let Ok((what, v)) = told.recv_timeout(Duration::from_secs(10)) else { break };
            left.remove(left.iter().position(|l| *l == what).unwrap());
            if let Err(e) = &v { wrong.push(format!("{what}: {e}")); }
            if what == "about" { assert_eq!(v.unwrap()["counting"], true); }
        }
        let cold = local.cold("first-garden");
        gate.open();
        assert!(cold, "the copy was whole: nothing is shown by this");
        assert!(left.is_empty() && wrong.is_empty(), "waited for the copy: {left:?}, refused: {wrong:?}");
    });
    // whole, and counted, once it is let through
    let began = Instant::now();
    while d.git_in(None, act(&of(json!({ "do": "about" })))).unwrap()["counting"] == true {
        assert!(began.elapsed() < Duration::from_secs(30), "never counted");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(d.git_in(None, act(&of(json!({ "do": "commit", "id": tip })))).unwrap()["commit"]["summary"], "Push 0");
}
