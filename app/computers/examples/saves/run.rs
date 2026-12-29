//! A computer's saves, start to end: the app's side (saves.rs) against the
//! box's own (commonty-compute-box) on real encrypted disks under a real
//! QEMU. Only systemd, the guest and the member's storage are stand-ins. The
//! last part loses the box, disks and key and all, and brings the computer
//! back on an empty one.
use commonty_app_computers::saves::{self, Mine, Source, Step};
use commonty_compute_box::host::{lock, work_as, Config, Host};
use commonty_compute_box::{nbd::Disk, now, order::Order, qmp};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PIECE: u64 = saves::PIECE;
const GIB: u64 = 1 << 30;
const A: &str = "0123456789abcdef";
const B: &str = "fedcba9876543210";

fn tool(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file());
    found.unwrap_or_else(|| panic!("this test needs {name} on its PATH"))
}

fn script(at: PathBuf, text: &str) -> PathBuf {
    std::fs::write(&at, format!("#!{}\n{text}", tool("bash").display())).unwrap();
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    at
}

/// A box in a folder of its own
struct Boxed {
    dir: PathBuf,
    host: Arc<Mutex<Host>>,
    now: now::Now,
    saves: Arc<commonty_compute_box::saves::Saves>,
    frozen: Arc<Mutex<Vec<String>>>,
}

impl Boxed {
    fn new(name: &str) -> Boxed {
        let dir = std::env::temp_dir().join(format!("computer-saves-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("offered")).unwrap();
        std::fs::create_dir_all(dir.join("units")).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        // the OS image: 1 GiB, its first 8 MiB something
        std::fs::write(dir.join("raw"), pattern(200, 2 * PIECE as usize)).unwrap();
        std::fs::OpenOptions::new().write(true).open(dir.join("raw")).unwrap().set_len(GIB).unwrap();
        let ok = Command::new(tool("qemu-img")).args(["convert", "-f", "raw", "-O", "qcow2"]).arg(dir.join("raw")).arg(dir.join("offered/nixos.qcow2")).status().unwrap();
        assert!(ok.success());
        let units = dir.join("units");
        let u = units.display();
        let run = script(dir.join("systemd-run"), &format!(
            "umask 000; unit=; wait=\nwhile [ \"$1\" != -- ]; do case \"$1\" in --unit=*) unit=${{1#--unit=}};; --wait) wait=1;; esac; shift; done; shift\n\
             if [ -n \"$wait\" ]; then exec \"$@\"; fi\n\
             \"$@\" </dev/null >{u}/$unit.log 2>&1 &\necho $! > {u}/$unit.service\n"));
        let alive = "alive() { [ -r /proc/$1/stat ] && case \"$(</proc/$1/stat)\" in *') Z '*) return 1;; esac; }";
        let ctl = script(dir.join("systemctl"), &format!(
            "{alive}\nverb=$1; for unit; do :; done; f={u}/$unit; [ -e $f ] || exit 3; pid=$(<$f)\n\
             case $verb in is-active) alive $pid || exit 3;;\n\
             stop) kill $pid 2>/dev/null; while alive $pid; do {} 0.05; done; {} -f $f;; esac\n", tool("sleep").display(), tool("rm").display()));
        // the computer's QEMU without KVM; its guest agent is this test's, which
        // writes to the disks in the guest's place too
        let qemu = script(dir.join("qemu"), &format!(
            "a=(); for x; do case \"$x\" in q35,accel=kvm) x=q35,accel=tcg;; host,vmx=off,svm=off) x=max;; socket,id=qga,*) x=null,id=qga;; *,if=virtio,discard=*) x=${{x/if=virtio/if=none}};; esac; a+=(\"$x\"); done\nexec {} \"${{a[@]}}\"\n",
            tool("qemu-system-x86_64").display()));
        let mkfs = script(dir.join("mkfs"), "printf seed > \"$4\"; for i in {1..9}; do printf '%0512d' 0 >> \"$4\"; done\n");
        let uid = match std::fs::metadata(&dir).unwrap().uid() {
            0 => 100,
            own => own,
        };
        let c: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [uid, uid],
            "state": dir.join("state"), "run": dir.join("run"), "qemu": qemu, "qemu_img": tool("qemu-img"), "images": dir.join("offered"), "nested": false,
            "attach": "/a", "systemd_run": run, "systemctl": ctl, "mkfs_fat": mkfs, "mcopy": tool("true"),
            "save_speed": 4 * GIB, "save_spare": GIB, "cpu_millis": 8000, "memory": 64 * GIB,
        })).unwrap();
        Boxed { dir, host: Arc::new(Mutex::new(Host::open(c).unwrap())), now: Default::default(), saves: Default::default(), frozen: Default::default() }
    }

    fn order(&self, o: Order) -> Result<(), String> {
        let id = o.id().to_string();
        let starts = matches!(o, Order::Start { .. });
        // the network service has no part here: a start asks it for nothing
        let nets = lock(&self.host).state.computers.get_mut(&id).map(|r| std::mem::take(&mut r.settings.networks));
        let r = work_as(&self.host, None, |h| h.begin(o)).map(|_| ());
        if let (Some(n), Some(r)) = (nets, lock(&self.host).state.computers.get_mut(&id)) {
            r.settings.networks = n;
        }
        if r.is_ok() && starts {
            self.guest(&id);
        }
        r
    }

    fn create(&self, id: &str) {
        let settings = json!({"id": id, "name": "dev", "os": "nixos", "cpuMillis": 1000, "memory": GIB, "rootBytes": 8 * GIB, "homeBytes": GIB, "where": "any"});
        self.order(Order::Create { settings: serde_json::from_value(settings).unwrap(), user: "ann".into(), ssh_keys: vec![] }).unwrap();
        self.named(id);
    }

    fn named(&self, id: &str) {
        let node = json!([{"network": "11".repeat(32), "node": "dev.ann"}]);
        lock(&self.host).state.computers.get_mut(id).unwrap().settings.networks = serde_json::from_value(node).unwrap();
    }

    fn vm(&self, id: &str) -> PathBuf {
        self.dir.join("run").join(id).join("vm")
    }

    /// The guest's agent: it answers, and keeps what it was asked
    fn guest(&self, id: &str) {
        let at = self.vm(id).join("agent.sock");
        let _ = std::fs::remove_file(&at);
        let l = UnixListener::bind(&at).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o777)).unwrap();
        let kept = self.frozen.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut out = c.try_clone().unwrap();
                for line in BufReader::new(c).split(b'\n') {
                    let Ok(line) = line else { break };
                    let v: Value = serde_json::from_slice(line.strip_prefix(&[0xff]).unwrap_or(&line)).unwrap_or_default();
                    let what = v["execute"].as_str().unwrap_or_default().to_string();
                    let answer = if what == "guest-sync-delimited" { v["arguments"]["id"].clone() } else { json!(1) };
                    if what.contains("fsfreeze") {
                        kept.lock().unwrap().push(what);
                    }
                    if writeln!(out, "{}", json!({"return": answer})).is_err() {
                        break;
                    }
                }
            }
        });
    }

    /// The running computer's disk, as its guest has it
    fn disk<T>(&self, id: &str, disk: &str, f: impl FnOnce(&mut Disk) -> T) -> T {
        let uid = lock(&self.host).uid(id).unwrap();
        let limit = Duration::from_secs(30);
        let sock = self.vm(id).join("guest.sock");
        let _ = std::fs::remove_file(&sock);
        let ask = |x: &str, a: Value| qmp::qmp(&self.vm(id).join("qmp.sock"), uid, limit).unwrap().ask(&json!({"execute": x, "arguments": a}).to_string()).unwrap();
        ask("nbd-server-start", json!({"addr": {"type": "unix", "data": {"path": sock}}}));
        ask("block-export-add", json!({"type": "nbd", "id": "g", "node-name": disk, "name": disk, "writable": true}));
        let c = UnixStream::connect(&sock).unwrap();
        let (mut to, mut from) = (c.try_clone().unwrap(), c);
        let mut d = Disk::open(&mut to, &mut from, disk).unwrap();
        let out = f(&mut d);
        d.flush().unwrap();
        drop((to, from));
        ask("nbd-server-stop", json!({}));
        out
    }
    fn write(&self, id: &str, disk: &str, piece: u64, seed: u8) {
        self.disk(id, disk, |d| d.write(piece * PIECE, &pattern(seed, PIECE as usize)).unwrap());
    }
    fn is(&self, id: &str, disk: &str, piece: u64, seed: u8) -> bool {
        let want = if seed == 0 { vec![0; PIECE as usize] } else { pattern(seed, PIECE as usize) };
        self.disk(id, disk, |d| d.read(piece * PIECE, PIECE as u32).unwrap()) == want
    }

    /// Every QEMU of it killed, as by a power cut
    fn cut(&self) {
        let mut pids = Vec::new();
        for f in std::fs::read_dir(self.dir.join("units")).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "service")) {
            let pid = std::fs::read_to_string(f.path()).unwrap();
            let _ = Command::new(tool("bash")).args(["-c", &format!("kill -9 {}", pid.trim())]).stderr(std::process::Stdio::null()).status();
            pids.push(pid.trim().to_string());
        }
        // gone once the kernel says so, however busy this machine is
        for pid in pids {
            while std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z ")) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

impl Drop for Boxed {
    fn drop(&mut self) {
        self.cut();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pattern(seed: u8, len: usize) -> Vec<u8> {
    let mut x = u64::from(seed).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len / 8).flat_map(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x.to_le_bytes()
    }).collect()
}

type Then = Box<dyn Fn(&App)>;

/// The app: the member's storage, and the boxes their computers are on
struct App {
    store: RefCell<BTreeMap<String, Vec<u8>>>,
    on: RefCell<BTreeMap<String, Boxed>>,
    clock: Cell<u64>,
    /// this device's clock is behind its boxes' by so much
    behind: Cell<u64>,
    /// pieces taken off a box
    read: Cell<u64>,
    /// the app quits before it writes a name that holds this
    quits: RefCell<Option<&'static str>>,
    limit: Cell<u64>,
    /// uploads that wait on this device, and whether any goes
    waits: Cell<usize>,
    goes: Cell<bool>,
    /// its box, asked so, does it and the answer is lost: asked again
    lost: Cell<bool>,
    /// locked from the ask of this name on
    locks: RefCell<Option<&'static str>>,
    locked: Cell<bool>,
    /// done just before the ask of this name
    before: RefCell<Option<(&'static str, Then)>>,
    asked: RefCell<Vec<String>>,
    /// what was deleted, as the storage keeps it
    gone: RefCell<BTreeMap<String, Vec<u8>>>,
    /// what another device did, told when this one next listens
    others: RefCell<Option<Then>>,
    /// a box of the storage is away: what is heard is never all
    away: Cell<bool>,
    /// a save with a piece of its own
    lone: RefCell<Option<(u64, String)>>,
}

impl App {
    fn boxed<T>(&self, id: &str, f: impl FnOnce(&Boxed) -> T) -> T {
        f(self.on.borrow().get(id).unwrap())
    }
    fn taken(&self, f: impl FnOnce()) -> u64 {
        let was = self.read.get();
        f();
        self.read.get() - was
    }
    /// The next look, once its box has heard nothing for so long that the app
    /// before counts as gone: that time is set, not waited for
    fn resume_later(&self, id: &str) -> Result<saves::Left, String> {
        let left = |s| self.boxed(id, |b| lock(&b.host).config.save_left = s);
        left(Some(0));
        let r = saves::resume(self, id);
        left(None);
        r
    }
    fn a_day_later(&self) {
        self.clock.set(self.clock.get() + saves::EVERY);
    }
}

impl Source for App {
    fn here(&self) -> bool {
        !self.locked.get()
    }
    fn mine(&self, id: &str) -> Result<Mine, String> {
        self.boxed(id, |b| {
            let h = lock(&b.host);
            let r = h.state.computers.get(id).ok_or("no such computer")?;
            Ok(Mine { id: id.into(), name: "dev".into(), os: "nixos".into(), running: r.running, cores: 1.0, memory: 1.0, ..Mine::default() })
        })
    }
    fn change(&self, id: &str, what: &str) -> Result<(), String> {
        if self.locked.get() {
            return Err("locked".into());
        }
        let id_ = id.to_string();
        if what == "start" {
            return self.boxed(id, |b| b.order(Order::Start { id: id_ }));
        }
        // no system runs in it to end when it is asked to: ended here, tried
        // until the stop is through and never after it, so no later start is hit
        let (at, uid) = self.boxed(id, |b| (b.vm(id).join("qmp.sock"), lock(&b.host).uid(id).unwrap()));
        let through = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                while !through.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = qmp::qmp(&at, uid, Duration::from_secs(10)).and_then(|mut q| q.ask(r#"{"execute":"quit"}"#));
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            let r = self.boxed(id, |b| b.order(Order::Stop { id: id_ }));
            through.store(true, std::sync::atomic::Ordering::SeqCst);
            r
        })
    }
    fn ask(&self, id: &str, ask: &Value, _: Duration) -> Result<Value, String> {
        let what = ask["do"].as_str().unwrap();
        if ask["do"] == "read" {
            self.read.set(self.read.get() + 1);
        }
        let first = self.before.borrow_mut().take_if(|b| b.0 == what);
        if let Some((_, f)) = first {
            f(self);
        }
        if *self.locks.borrow() == Some(what) {
            self.locked.set(true);
        }
        if self.locked.get() {
            return Err("locked".into());
        }
        self.asked.borrow_mut().push(what.into());
        let line = json!({"node": "dev.ann", "id": id, "save": ask}).to_string();
        let once = || self.boxed(id, |b| now::ask(&b.now, &b.saves, &b.host, &line));
        if self.lost.get() {
            once();
        }
        let v = once();
        v.get("ok").cloned().ok_or_else(|| v["error"].as_str().unwrap_or_default().to_string())
    }
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.store.borrow().get(path).cloned().ok_or_else(|| "not found".into())
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        if self.quits.borrow().is_some_and(|q| path.contains(q)) {
            return Err("quit".into());
        }
        // a list is never there with a part of it missing
        if let Some((of, _)) = path.split_once("/saves/") {
            let l: saves::Save = serde_json::from_slice(bytes).unwrap();
            assert!(l.packs.iter().all(|p| self.store.borrow().contains_key(&format!("{of}/packs/{p}"))), "{path} names a part that is not there");
        }
        let old = self.store.borrow_mut().insert(path.into(), bytes.into());
        assert!(old.is_none(), "{path} is written once, never changed");
        Ok(())
    }
    fn list(&self, prefix: &str) -> Result<BTreeMap<String, u64>, String> {
        Ok(self.store.borrow().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), v.len() as u64)).collect())
    }
    fn remove(&self, paths: &[String]) -> Result<(), String> {
        let mut s = self.store.borrow_mut();
        for p in paths {
            let was = s.remove(p).unwrap_or_else(|| panic!("{p}"));
            self.gone.borrow_mut().insert(p.clone(), was);
        }
        Ok(())
    }
    fn back(&self, paths: &[String]) -> Result<(), String> {
        for p in paths {
            let was = self.gone.borrow_mut().remove(p).ok_or("not in the history")?;
            assert!(self.store.borrow_mut().insert(p.clone(), was).is_none(), "{p} was there");
        }
        Ok(())
    }
    fn hear(&self) -> Result<bool, String> {
        let told = self.others.borrow_mut().take();
        if let Some(f) = told {
            f(self);
        }
        Ok(!self.away.get())
    }
    fn room(&self) -> Result<(u64, u64), String> {
        Ok((0, self.limit.get()))
    }
    fn waiting(&self) -> usize {
        let n = self.waits.get();
        if self.goes.get() {
            self.waits.set(n.saturating_sub(1));
        } else {
            // half an hour with nothing sent is not waited for here
            self.clock.set(self.clock.get() + 600);
        }
        n
    }
    fn now(&self) -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + self.clock.get() - self.behind.get()
    }
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d.min(Duration::from_millis(300)));
    }
    fn tell(&self, _: &str, _: Step) {}
}

fn saved_and_brought_back() {
    let app = App { store: Default::default(), on: Default::default(), clock: Cell::new(0), read: Cell::new(0), quits: Default::default(), limit: Cell::new(1 << 40), behind: Cell::new(0),
        waits: Cell::new(0), goes: Cell::new(true), lost: Cell::new(false), locks: Default::default(), locked: Cell::new(false), before: Default::default(), asked: Default::default(), lone: Default::default(),
        gone: Default::default(), others: Default::default(), away: Cell::new(false) };
    app.on.borrow_mut().insert(A.into(), Boxed::new("a"));
    app.boxed(A, |b| b.create(A));
    app.change(A, "start").unwrap();
    app.boxed(A, |b| {
        b.write(A, "home", 0, 1);
        b.write(A, "home", 1, 2);
        b.write(A, "home", 255, 3);
        b.write(A, "root", 100, 4);
        b.write(A, "root", 2047, 5);
    });

    // one of the same name lies in Trash there
    app.boxed(A, |b| {
        let mut h = lock(&b.host);
        let mut r = h.state.computers[A].clone();
        r.settings.id = "0000000000000001".into();
        (r.trashed, r.running) = (Some(1), false);
        h.state.computers.insert(r.settings.id.clone(), r);
    });

    step("no room in the storage: said, and nothing kept");
    app.limit.set(4 * PIECE);
    assert!(saves::pass(&app, A).unwrap_err().contains("no room"));
    assert!(app.store.borrow().is_empty());
    app.limit.set(1 << 40);

    step("the first save: all that is on the disks, the image's part too");
    let mut first = None;
    let n = app.taken(|| first = saves::pass(&app, A).unwrap());
    let first = first.unwrap();
    // the image's 2, home's 3, root's 2
    assert_eq!(n, 7);
    let s = saves::read(&app, A, first.0, &first.1).unwrap();
    assert!(s.frozen && s.disks["root"].pieces.len() == 4 && s.disks["home"].pieces.len() == 3, "{s:?}");
    app.boxed(A, |b| assert_eq!(*b.frozen.lock().unwrap(), ["guest-fsfreeze-freeze", "guest-fsfreeze-thaw"]));

    step("nothing more within the day");
    assert_eq!(app.taken(|| assert_eq!(saves::pass(&app, A).unwrap(), None)), 0);

    step("the next: only what changed since, zeroes among it");
    app.boxed(A, |b| {
        b.write(A, "home", 1, 6);
        b.write(A, "home", 7, 1); // what another piece has already
        b.disk(A, "home", |d| d.write(255 * PIECE, &vec![0; PIECE as usize]).unwrap());
    });
    app.a_day_later();
    let mut second = None;
    let n = app.taken(|| second = saves::pass(&app, A).unwrap());
    let second = second.unwrap();
    assert_eq!(n, 1);
    let s = saves::read(&app, A, second.0, &second.1).unwrap();
    assert_eq!(s.disks["home"].pieces.iter().map(|p| p.0).collect::<Vec<_>>(), [0, 1, 7]);

    step("a save cut short is never offered, and the next goes on from it");
    app.boxed(A, |b| b.write(A, "home", 20, 7));
    app.a_day_later();
    *app.quits.borrow_mut() = Some("/saves/");
    saves::pass(&app, A).unwrap_err();
    assert_eq!(saves::saves(&app, A).unwrap().len(), 2);
    *app.quits.borrow_mut() = None;
    assert_eq!(app.taken(|| assert!(saves::pass(&app, A).unwrap().is_some())), 0, "its pieces were there");

    step("disks grown while it runs");
    app.boxed(A, |b| {
        let mut to = lock(&b.host).state.computers[A].settings.clone();
        to.home_bytes = 2 * GIB;
        to.networks.clear();
        b.order(Order::Resize { settings: to }).unwrap();
        b.named(A);
        b.write(A, "home", 300, 8);
    });
    let grown = saves::take(&app, A, true).unwrap();
    // what it alone has, written over before the next
    app.boxed(A, |b| b.write(A, "home", 300, 14));
    *app.lone.borrow_mut() = Some(grown.clone());
    assert_eq!(saves::read(&app, A, grown.0, &grown.1).unwrap().disks["home"].bytes, 2 * GIB);

    step("a power cut: what changed is not known, so all is listed and only what is new taken");
    app.boxed(A, |b| {
        b.write(A, "root", 9, 9);
        b.cut();
    });
    app.change(A, "start").unwrap();
    assert_eq!(app.taken(|| { saves::take(&app, A, true).unwrap(); }), 2);

    step("a stopped computer is saved too");
    app.boxed(A, |b| b.write(A, "root", 10, 10));
    app.change(A, "stop").unwrap();
    assert_eq!(app.taken(|| { saves::take(&app, A, true).unwrap(); }), 1);
    app.change(A, "start").unwrap();

    step("back to the first save: what was there is saved before it. Each ask is made twice, as when its answer is lost");
    app.lost.set(true);
    app.boxed(A, |b| b.write(A, "home", 30, 11));
    saves::put_back(&app, A, first.0, &first.1, A, true).unwrap();
    app.lost.set(false);
    app.boxed(A, |b| {
        assert!(b.is(A, "home", 0, 1) && b.is(A, "home", 1, 2) && b.is(A, "home", 255, 3));
        assert!(b.is(A, "home", 7, 0) && b.is(A, "home", 20, 0) && b.is(A, "home", 30, 0) && b.is(A, "home", 300, 0));
        assert!(b.is(A, "root", 100, 4) && b.is(A, "root", 2047, 5) && b.is(A, "root", 9, 0));
        assert!(b.dir.join("state/computers").join(A).join("home.qcow2.before").exists(), "the old disk stays until the next save");
    });
    let before = saves::saves(&app, A).unwrap()[0].clone();
    assert!(saves::read(&app, A, before.0, &before.1).unwrap().disks["home"].pieces.iter().any(|p| p.0 == 30));
    saves::take(&app, A, true).unwrap();
    app.boxed(A, |b| assert!(!b.dir.join("state/computers").join(A).join("home.qcow2.before").exists()));

    step("a save with a damaged piece changes nothing");
    let s = saves::read(&app, A, second.0, &second.1).unwrap();
    let pack = format!("{}{A}/packs/{}", saves::FOLDER, s.packs[s.disks["home"].pieces[1].2 as usize]);
    let whole = app.store.borrow()[&pack].clone();
    app.store.borrow_mut().get_mut(&pack).unwrap()[5] ^= 1;
    app.boxed(A, |b| b.write(A, "home", 40, 12));
    assert!(saves::put_back(&app, A, second.0, &second.1, A, true).unwrap_err().contains("damaged"));
    app.boxed(A, |b| assert!(b.is(A, "home", 40, 12) && b.is(A, "home", 1, 2), "it runs again as it was"));
    app.store.borrow_mut().insert(pack, whole);

    for when in ["put-begin", "put-end"] {
        step(&format!("its owner starts it, works on it and stops it just before {when}: that work stays"));
        *app.before.borrow_mut() = Some((when, Box::new(|app| {
            app.change(A, "start").unwrap();
            app.boxed(A, |b| b.write(A, "home", 41, 13));
            app.change(A, "stop").unwrap();
        })));
        let e = saves::put_back(&app, A, second.0, &second.1, A, true).unwrap_err();
        assert!(e.contains("started meanwhile"), "{e}");
        assert!(!app.mine(A).unwrap().running, "off, as its owner left it");
        app.change(A, "start").unwrap();
        app.boxed(A, |b| {
            assert!(b.is(A, "home", 41, 13) && b.is(A, "home", 40, 12));
            b.write(A, "home", 41, 0);
        });
    }

    step("what is on it now does not reach the storage: no new disks, and its box keeps its copy");
    app.asked.borrow_mut().clear();
    *app.before.borrow_mut() = Some(("begin", Box::new(|app| {
        app.waits.set(1);
        app.goes.set(false);
    })));
    let e = saves::put_back(&app, A, second.0, &second.1, A, true).unwrap_err();
    assert!(e.contains("saved first") && !app.asked.borrow().iter().any(|a| a == "put-begin" || a == "taken"), "{e}");
    app.boxed(A, |b| {
        assert!(b.is(A, "home", 40, 12), "it runs again as it was");
        assert!(b.dir.join("state/computers").join(A).join("save-home.qcow2").exists());
    });
    // and with something waiting from the start it is not even stopped
    app.asked.borrow_mut().clear();
    assert!(saves::put_back(&app, A, second.0, &second.1, A, true).is_err());
    assert!(!app.asked.borrow().iter().any(|a| a == "stopping"));
    app.goes.set(true);
    app.waits.set(0);

    step("the app locks in the middle of it: the next look starts it again, and says so");
    *app.locks.borrow_mut() = Some("put-end");
    saves::put_back(&app, A, second.0, &second.1, A, true).unwrap_err();
    *app.locks.borrow_mut() = None;
    app.locked.set(false);
    assert!(!app.mine(A).unwrap().running);
    assert_eq!(saves::resume(&app, A), Ok(saves::Left::Busy), "another device may be at it");
    assert!(app.resume_later(A).unwrap_err().contains("runs again as it was"));
    app.boxed(A, |b| assert!(b.is(A, "home", 40, 12)));
    app.change(A, "stop").unwrap();
    assert_eq!(app.resume_later(A), Ok(saves::Left::Nothing), "its owner's stop stands");
    app.change(A, "start").unwrap();

    step("a pack gone from the storage: the next save is whole, and so is every one after it");
    let last = saves::saves(&app, A).unwrap()[0].clone();
    let l = saves::read(&app, A, last.0, &last.1).unwrap();
    let lost = format!("{}{A}/packs/{}", saves::FOLDER, l.packs[l.disks["home"].pieces[0].2 as usize]);
    let kept = app.store.borrow_mut().remove(&lost).unwrap();
    app.a_day_later();
    let whole = saves::pass(&app, A).unwrap().unwrap();
    let l = saves::read(&app, A, whole.0, &whole.1).unwrap();
    assert!(l.disks["home"].pieces.iter().any(|p| p.0 == 40) && all_there(&app, A, &l));
    saves::take(&app, A, true).unwrap();
    app.store.borrow_mut().insert(lost, kept);

    step("the box is lost, disks, key and all: the computer comes back on an empty one");
    drop(app.on.borrow_mut().remove(A));
    app.on.borrow_mut().insert(B.into(), Boxed::new("b"));
    app.boxed(B, |b| b.create(B));
    app.change(B, "start").unwrap();
    *app.locks.borrow_mut() = Some("put-end");
    saves::put_back(&app, A, second.0, &second.1, B, false).unwrap_err();
    *app.locks.borrow_mut() = None;
    app.locked.set(false);
    assert_eq!(app.resume_later(B), Ok(saves::Left::Mended), "cut short by a lock, it gets its save at the next look");
    app.boxed(B, |b| {
        assert!(b.is(B, "home", 0, 1) && b.is(B, "home", 1, 6) && b.is(B, "home", 7, 1) && b.is(B, "home", 255, 0));
        assert!(b.is(B, "root", 100, 4) && b.is(B, "root", 2047, 5));
        let image = b.disk(B, "root", |d| d.read(0, 2 * PIECE as u32).unwrap());
        assert!(image == pattern(200, 2 * PIECE as usize), "the system itself");
    });

    step("and it is saved from now on, by this device's clock where the box's is a year ahead");
    app.behind.set(365 * saves::EVERY);
    let at = saves::pass(&app, B).unwrap().unwrap().0;
    assert!(at <= app.now(), "{at} is ahead");
    app.a_day_later();
    assert!(saves::pass(&app, B).unwrap().is_some());

    step("deleted by hand: what other saves need stays");
    let all = saves::saves(&app, A).unwrap();
    // one with a piece no other has: the last taken off the box before it was lost has none
    let gone = [app.lone.borrow().clone().unwrap()];
    let (had, only) = (saves::bytes(&app, A).unwrap(), saves::taking(&app, A, &gone).unwrap());
    assert!(only > 0);
    // while one that stays does not read, nobody knows what it needs
    let other = app.store.borrow().keys().find(|k| k.contains(&format!("-{}.json", first.1))).unwrap().clone();
    let reads = app.store.borrow_mut().insert(other.clone(), b"{".to_vec()).unwrap();
    assert_eq!(saves::taking(&app, A, &gone), Ok(0));
    app.store.borrow_mut().insert(other, reads);
    saves::delete(&app, A, &gone).unwrap();
    assert!(saves::bytes(&app, A).unwrap() < had - only);
    let left = saves::saves(&app, A).unwrap();
    assert_eq!(left.len(), all.len() - 1);
    assert!(left.iter().all(|(at, s)| all_there(&app, A, &saves::read(&app, A, *at, s).unwrap())));
    // no pack is one that every device would fetch
    assert!(app.store.borrow().iter().filter(|(k, _)| k.contains("/packs/")).all(|(_, v)| v.len() as u64 > PIECE));
    saves::delete(&app, A, &left).unwrap();
    assert_eq!(saves::bytes(&app, A), Ok(0));
    assert_eq!(saves::computers(&app).unwrap(), [B]);

    step("while it waits for uploads its box hears that it goes on");
    app.boxed(B, |b| (0..24).for_each(|n| b.write(B, "home", 50 + n, 50 + n as u8)));
    app.asked.borrow_mut().clear();
    app.waits.set(14);
    saves::take(&app, B, true).unwrap();
    let asked = app.asked.borrow().clone();
    let (from, to) = (asked.iter().position(|a| a == "read").unwrap(), asked.iter().rposition(|a| a == "read").unwrap());
    assert!(asked[from..to].iter().filter(|a| *a == "status").count() >= 5, "{asked:?}");
    // and storage that takes nothing in for long ends it, with the computer as it was
    app.waits.set(14);
    app.goes.set(false);
    app.boxed(B, |b| b.write(B, "home", 90, 90));
    assert!(saves::take(&app, B, true).unwrap_err().contains("does not take it in"));
    app.goes.set(true);
    app.waits.set(0);

    let whole = |app: &App, (at, s): &(u64, String)| all_there(app, B, &saves::read(app, B, *at, s).unwrap());
    step("another device deletes all saves while this one takes the next: its parts are brought back");
    *app.before.borrow_mut() = Some(("read", Box::new(|app| {
        let all = saves::saves(app, B).unwrap();
        saves::delete(app, B, &all).unwrap();
    })));
    let one = saves::take(&app, B, true).unwrap();
    assert_eq!(saves::saves(&app, B).unwrap(), std::slice::from_ref(&one));
    assert!(whole(&app, &one));

    step("its delete is heard of only once the next is written: the same, and its box is told after");
    let stale: Vec<String> = app.list(&format!("{}{B}/", saves::FOLDER)).unwrap().into_keys().collect();
    app.boxed(B, |b| b.write(B, "home", 91, 91));
    app.asked.borrow_mut().clear();
    *app.others.borrow_mut() = Some(Box::new(move |app| {
        assert!(!app.asked.borrow().iter().any(|a| a == "taken"));
        app.remove(&stale).unwrap();
    }));
    app.away.set(true);
    let two = saves::take(&app, B, true).unwrap();
    app.away.set(false);
    assert!(app.asked.borrow().iter().any(|a| a == "taken"), "a storage box that is away holds nothing up");
    assert_eq!(saves::saves(&app, B).unwrap(), std::slice::from_ref(&two));
    assert!(whole(&app, &two));

    step("this device deletes, and hears only then of a save another wrote: what that needs is brought back");
    let list = app.store.borrow().iter().find(|(k, _)| k.contains(&two.1)).map(|(k, v)| (k.clone(), v.clone())).unwrap();
    let packs = saves::delete(&app, B, std::slice::from_ref(&two)).unwrap();
    assert!(!packs.is_empty() && saves::bytes(&app, B) == Ok(0));
    let of = list.clone();
    *app.others.borrow_mut() = Some(Box::new(move |app| drop(app.store.borrow_mut().insert(of.0.clone(), of.1.clone()))));
    saves::deleted(&app, B, &packs).unwrap();
    assert!(whole(&app, &two));
    // seen at the daily look too, where the device that deleted went away
    let l = saves::read(&app, B, two.0, &two.1).unwrap();
    app.remove(&[format!("{}{B}/packs/{}", saves::FOLDER, l.packs[0])]).unwrap();
    assert_eq!(saves::pass(&app, B).unwrap(), None);
    assert!(whole(&app, &two));
    // gone from the history too, the day gets a save that is whole
    let lost = format!("{}{B}/packs/{}", saves::FOLDER, l.packs[0]);
    app.store.borrow_mut().remove(&lost).unwrap();
    let three = saves::pass(&app, B).unwrap().unwrap();
    assert!(whole(&app, &three));

    step("the parts a first save cut short left are seen, and go when asked");
    let all = saves::saves(&app, B).unwrap();
    saves::delete(&app, B, &all).unwrap();
    assert_eq!(saves::computers(&app).unwrap(), [""; 0]);
    *app.quits.borrow_mut() = Some("/saves/");
    saves::take(&app, B, true).unwrap_err();
    *app.quits.borrow_mut() = None;
    assert_eq!((saves::computers(&app).unwrap(), saves::saves(&app, B).unwrap().len()), (vec![B.to_string()], 0));
    assert!(saves::bytes(&app, B).unwrap() > 0);
    saves::delete(&app, B, &[]).unwrap();
    assert_eq!(saves::bytes(&app, B), Ok(0));
}

/// Every pack a save names is in the storage
fn all_there(app: &App, id: &str, s: &saves::Save) -> bool {
    s.packs.iter().all(|p| app.store.borrow().contains_key(&format!("{}{id}/packs/{p}", saves::FOLDER)))
}

fn old_saves_go_by_the_rule_and_packs_with_the_last_that_names_them() {
    let day = 86_400;
    let now = 1000 * day;
    let one = |ago: u64, packs: &[&str]| saves::Save { v: 1, save: format!("{ago:016x}"), at: now - ago * day, frozen: true, name: "dev".into(), os: "nixos".into(), cores: 1.0, memory: 1.0,
        packs: packs.iter().map(|p| p.to_string()).collect(), disks: BTreeMap::new() };
    // two a day apart in one month, over a year ago: the newer stays
    let all = [one(1, &["c"]), one(20, &["b", "c"]), one(410, &["a", "b"]), one(411, &["a", "z"])];
    let packs = ["a", "b", "c", "z", "cut-short"].map(String::from).into();
    let (saves, packs) = saves::to_let_go(&all, &packs, now);
    assert_eq!((saves, packs), (vec![format!("{:016x}", 411)], vec!["cut-short".to_string(), "z".into()]));
}

fn step(what: &str) {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    println!("{:>4} s  {what}", BEGAN.get_or_init(std::time::Instant::now).elapsed().as_secs());
}

pub fn main() {
    // what the box's code runs its own program for (core/compute/program)
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["pipe", socket] => Some(qmp::pipe_main(Path::new(socket))),
        ["start", socket] => Some(qmp::start_main(Path::new(socket), &[])),
        _ => None,
    };
    if let Some(r) = done {
        r.unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        });
        return;
    }
    old_saves_go_by_the_rule_and_packs_with_the_last_that_names_them();
    let path = std::env::var_os("PATH").unwrap_or_default();
    if std::env::var_os("COMMONTY_QEMU_TEST").is_none() && !std::env::split_paths(&path).any(|d| d.join("qemu-system-x86_64").is_file()) {
        println!("the saves of a computer skipped: no QEMU here (COMMONTY_QEMU_TEST=1 requires it)");
        return;
    }
    if args == ["run"] {
        saved_and_brought_back();
        println!("test result: ok");
        return;
    }
    // from a copy of its own: the box's code runs the program it is in all
    // the time, and a build beside this test takes that file away
    let dir = std::env::temp_dir().join(format!("computer-saves-program-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let own = dir.join("saves");
    std::fs::copy("/proc/self/exe", &own).unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ended = Command::new(&own).arg("run").status();
    let _ = std::fs::remove_dir_all(&dir);
    if !ended.unwrap().success() {
        std::process::exit(1);
    }
}
