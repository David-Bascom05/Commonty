//! A game server from end to end (docs/design/games.md): a member's app, the
//! controller, two boxes and the game's runner, as they are. The member makes
//! a server, a second person joins it and changes the world, it is stopped,
//! its box has no room any more, it moves to the other box and the change is
//! there.
//!
//! Stood in for: QEMU and its disks (this binary under other names, the
//! "VM" being the real runner on the sockets QEMU would give the box),
//! systemd (the same), the private network (a descriptor handed to the box,
//! and the loopback for the player), storage (a folder) and the game (a
//! small one in shell: the catalogue's download needs the internet).
//!
//! The box's own code asks for root (its files and each computer's user), so
//! this runs as root only, and says it did nothing otherwise: the games-fleet
//! VM test (tests/games) runs it. An example, for its own `main`: it stands
//! in for the box's tools under their names. As root by hand:
//! `cargo run -p commonty-app-games --example fleet_e2e`.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    fleet::main()
}

#[cfg(target_os = "linux")]
mod fleet {
    use commonty_accounts::transport::Local;
    use commonty_accounts::{Speaker, Users};
    use commonty_accounts_core::log::{Action, Entry};
    use commonty_accounts_worker::service::Service;
    use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
    use commonty_app_games::games::{Games, Invited, Source};
    use commonty_games_box as box_games;
    use commonty_compute_box::host::{self, Host};
    use commonty_control_worker::authority::{Challenge, ClientRequest};
    use commonty_control_worker::engine::{Config, Engine};
    use commonty_control_worker::protocol::ResourceRequest;
    use commonty_control_worker::scheduler::{Lifecycle, Node};
    use commonty_accounts_guests::access::Place;
    use commonty_games_runner::game::Layout;
    use commonty_games_runner::serve::Runner;
    use ed25519_dalek::SigningKey;
    use serde_json::{json, Value};
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const VM_UID: u32 = 62500;
    const PORT: u16 = 7777;
    const SSH: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri dana@laptop";

    fn now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    }

    fn key(i: u8) -> SigningKey {
        SigningKey::from_bytes(&[i; 32])
    }

    // under which name it was run: the box's tools are links to this binary
    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        let name = Path::new(&args[0]).file_name().unwrap().to_string_lossy().into_owned();
        match (name.as_str(), args.get(1).map(String::as_str)) {
            ("systemd-run", _) => systemd_run(&args[1..]),
            ("systemctl", _) => systemctl(&args[1..]),
            ("qemu-img", _) => qemu_img(&args[1..]),
            ("mkfs.fat", _) => std::fs::write(&args[args.len() - 2], b"").unwrap(),
            ("mcopy", _) => {}
            // the box's own subcommands, which it runs as itself
            (_, Some("pipe")) => commonty_compute_box::qmp::pipe_main(Path::new(&args[2])).unwrap_or(()),
            // QEMU's NICs: a stand-in VM has none
            (_, Some("start")) => {}
            (_, Some("vm")) => vm(&args[2..]),
            // SAFETY: geteuid only reads
            _ if unsafe { libc::geteuid() } != 0 => println!("fleet_e2e: not run: the box's code asks for root (tests/games/games-fleet.nix runs it)"),
            _ => the_day(),
        }
    }

    // --- systemd, as the box calls it ---

    fn pid_file(unit: &str) -> PathBuf {
        let at = std::env::args().next().unwrap();
        Path::new(&at).parent().unwrap().join(format!("{}.pid", unit.trim_end_matches(".service")))
    }

    // the VM outlives this process, as a unit does: init reaps it
    #[allow(clippy::zombie_processes)]
    fn systemd_run(args: &[String]) {
        let end = args.iter().position(|a| a == "--").unwrap();
        let cmd = &args[end + 1..];
        if args[..end].iter().any(|a| a == "--wait") {
            let e = Command::new(&cmd[0]).args(&cmd[1..]).exec();
            panic!("{}: {e}", cmd[0]);
        }
        let unit = args[..end].iter().find_map(|a| a.strip_prefix("--unit=")).unwrap();
        // the VM: this binary, its process group its own so a stop takes the game too
        let me = std::env::current_exe().unwrap();
        let mut vm = Command::new(me);
        vm.arg("vm").arg(pid_file(unit).with_file_name("python")).args(&cmd[1..]).process_group(0).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
        let log = std::fs::File::options().create(true).append(true).open(pid_file(unit).with_extension("log")).unwrap();
        vm.stderr(log);
        let child = vm.spawn().unwrap();
        std::fs::write(pid_file(unit), child.id().to_string()).unwrap();
    }

    fn pid_of(unit: &str) -> Option<i32> {
        let pid: i32 = std::fs::read_to_string(pid_file(unit)).ok()?.parse().ok()?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        (!stat.rsplit(')').next()?.trim_start().starts_with('Z')).then_some(pid)
    }

    // what runs inside a VM goes with it, as under a real QEMU: the game
    // makes its own process group, so it is found by where it runs
    fn kill_inside(dir: &Path) {
        for p in std::fs::read_dir("/proc").unwrap().flatten() {
            let Some(pid) = p.file_name().to_str().and_then(|n| n.parse::<i32>().ok()) else { continue };
            if std::fs::read_link(p.path().join("cwd")).is_ok_and(|c| c.starts_with(dir)) {
                // SAFETY: a process found running inside `dir`, by its number
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }

    fn systemctl(args: &[String]) {
        let unit = args.last().unwrap();
        match args[0].as_str() {
            "is-active" => std::process::exit(i32::from(pid_of(unit).is_none())),
            "stop" => {
                if let Some(pid) = pid_of(unit) {
                    // SAFETY: the group made for this VM above
                    unsafe { libc::kill(-pid, libc::SIGKILL) };
                }
                let _ = std::fs::remove_file(pid_file(unit));
                if let Some(id) = unit.strip_prefix("commonty-computer-") {
                    let boxed = pid_file(unit).parent().unwrap().parent().unwrap().to_path_buf();
                    kill_inside(&boxed.join("state/computers").join(id.trim_end_matches(".service")));
                }
            }
            other => panic!("systemctl {other}"),
        }
    }

    // --- qemu-img: a disk is a file naming its backing file ---

    fn qemu_img(args: &[String]) {
        let disk_of = |a: &str| a.split(',').find_map(|p| p.strip_prefix("file.filename=")).map(PathBuf::from);
        match args[0].as_str() {
            "create" => {
                if let Some(at) = args.iter().position(|a| a == "-b") {
                    std::fs::write(&args[args.len() - 2], &args[at + 1]).unwrap();
                }
            }
            "info" => {
                let disk = args.iter().find_map(|a| disk_of(a)).unwrap();
                let backing = std::fs::read_to_string(disk).unwrap();
                let mut v = json!({ "format": "qcow2" });
                if !backing.is_empty() {
                    v["full-backing-filename"] = json!(backing);
                }
                println!("{v}");
            }
            "resize" => {}
            other => panic!("qemu-img {other}"),
        }
    }

    // --- the VM: the runner behind the sockets QEMU makes ---

    fn part<'a>(args: &'a [String], file: &str) -> &'a str {
        args.iter().flat_map(|a| a.split([',', '=', ':'])).find(|p| p.starts_with('/') && p.ends_with(file)).unwrap_or_else(|| panic!("no {file} in {args:?}"))
    }

    fn listen(path: &str) -> UnixListener {
        let l = UnixListener::bind(path).unwrap();
        std::os::unix::fs::chown(path, Some(VM_UID), Some(VM_UID)).unwrap();
        l
    }

    // the catalogue's game with a small one in its place: the world is a
    // page its server hands out, which a player's `build` writes to
    fn stand_in(spec: &mut Value, python: &str) {
        let g = &mut spec["game"];
        g["recipe"] = json!({
            "install": "mkdir -p saves/Worlds && echo new-world > saves/Worlds/midgard.wld",
            "startup": format!("{python} -m http.server {{{{SERVER_PORT}}}} --bind 127.0.0.1 --directory saves/Worlds >/dev/null 2>&1 & echo '== up'; while read -r l; do case \"$l\" in save) echo saved;; playing) echo 'There are 0 of a max of 8 players online:';; 'build '*) echo \"${{l#build }}\" >> saves/Worlds/midgard.wld; echo built;; exit) kill $!; exit 0;; *) echo \"? $l\";; esac; done"),
            "ready": "== up",
            "stop": "exit",
            "files": {},
        });
        g["rcon"] = Value::Null;
        g["commands"] = json!({ "save": "save", "saved": "saved", "list": "playing" });
    }

    fn vm(args: &[String]) {
        // the box starts its VMs with an empty environment, and the guest has
        // its own: the runner's PATH has the tools (core/games/guest.nix)
        std::env::set_var("PATH", std::fs::read_to_string(Path::new(&args[0]).with_file_name("path")).unwrap());
        let python = std::fs::read_to_string(&args[0]).unwrap();
        let (qmp, game, home) = (part(args, "qmp.sock"), part(args, "game.sock"), part(args, "home.qcow2"));
        let disks = Path::new(home).parent().unwrap().join("guest");
        let runner = Runner::new(Layout { state: disks.join("state"), server: disks.join("server"), wrap: vec![], xvfb: None }, None);
        let (game, qmp) = (listen(game), listen(qmp));
        let r = runner.clone();
        std::thread::spawn(move || {
            for conn in game.incoming().flatten() {
                let (r, python) = (r.clone(), python.clone());
                std::thread::spawn(move || {
                    let mut out = conn.try_clone().unwrap();
                    for line in BufReader::new(conn).lines().map_while(Result::ok) {
                        let mut v: Value = serde_json::from_str(&line).unwrap();
                        if v["do"] == "spec" {
                            stand_in(&mut v["spec"], &python);
                        }
                        if writeln!(out, "{}", r.answer(&v.to_string())).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        for conn in qmp.incoming().flatten() {
            let mut out = conn.try_clone().unwrap();
            if writeln!(out, "{}", json!({ "QMP": {} })).is_err() {
                continue;
            }
            for line in BufReader::new(conn).lines().map_while(Result::ok) {
                if writeln!(out, "{}", json!({ "return": {} })).is_err() {
                    break;
                }
                if line.contains("system_powerdown") {
                    runner.shut_down();
                    std::process::exit(0);
                }
            }
        }
    }

    // --- the box's private network: a link for every NIC asked for ---

    fn attach(socket: &Path) {
        let l = UnixListener::bind(socket).unwrap();
        std::thread::spawn(move || {
            for conn in l.incoming().flatten() {
                let mut ask = String::new();
                BufReader::new(&conn).read_line(&mut ask).unwrap();
                let set = json!({ "mac": "02:00:00:00:00:01", "v6": "fd00::2/64", "v4": null, "dns": ["fd00::1"], "domain": "internal", "mtu": 1280 });
                send_with_fd(&conn, format!("{set}\n").as_bytes(), &std::fs::File::open("/dev/null").unwrap());
            }
        });
    }

    fn send_with_fd(to: &UnixStream, bytes: &[u8], fd: &std::fs::File) {
        use std::os::fd::AsRawFd;
        // SAFETY: the message points at `bytes` and a control buffer that
        // live through the call, sized for the one descriptor put in it
        unsafe {
            let mut iov = libc::iovec { iov_base: bytes.as_ptr() as *mut _, iov_len: bytes.len() };
            let mut space = vec![0u8; libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) as usize];
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = space.as_mut_ptr() as *mut _;
            msg.msg_controllen = space.len() as _;
            let c = libc::CMSG_FIRSTHDR(&msg);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<libc::c_int>() as u32) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(c) as *mut libc::c_int, fd.as_raw_fd());
            assert!(libc::sendmsg(to.as_raw_fd(), &msg, 0) > 0);
        }
    }

    // --- the controller and the accounts it reads ---

    struct Controller {
        engine: Mutex<Engine>,
        config: Config,
        signer: SigningKey,
        accounts: commonty_accounts_worker::service::State,
        count: u64,
    }

    impl Controller {
        fn ask(&self, by: &SigningKey, op: &str, payload: String) -> Result<String, String> {
            let mut engine = self.engine.lock().unwrap();
            let subject = hex::encode(Speaker::public(by));
            let mut call = |nonce: String, op: &str, payload: String| {
                let mut req = ClientRequest { subject: subject.clone(), nonce, expires: now() + 30, operation: op.into(), payload, signature: String::new() };
                req.signature = hex::encode(Speaker::sign(by, &req.bytes(&self.config.fleet).unwrap()));
                engine.client(&self.config, &req, Some((&self.accounts, self.count)), "home-r", now(), &self.signer)
            };
            let mut nonce = [0u8; 32];
            getrandom::getrandom(&mut nonce).unwrap();
            let challenge: Challenge = serde_json::from_str(&call(hex::encode(nonce), "challenge", "null".into())?.payload).unwrap();
            Ok(call(challenge.nonce, op, payload)?.payload)
        }
    }

    // the fleet's names: david (device key 2) and ravi (key 4)
    fn accounts(fleet: [u8; 32]) -> (commonty_accounts_worker::service::State, u64, [u8; 32], [u8; 32]) {
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let local = Local::new(Service::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = now();
        let u = Users::new(Box::new(local), fleet, admins);
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
        let david = u.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap();
        u.invite(&david, &key(2), &Speaker::public(&key(3)), None, None).unwrap();
        let ravi = u.sign_up(&key(3), "ravi", &key(6), &key(4), None).unwrap();
        (u.state().unwrap(), u.records().len() as u64, david, ravi)
    }

    // --- a box: the compute service's code, and its agent ---

    struct BoxUnderTest {
        id: u64,
        control: SigningKey,
        host: Arc<Mutex<Host>>,
        games: Arc<box_games::Games>,
    }

    fn a_box(id: u64, root: &Path, controller: &SigningKey, fleet: &str) -> BoxUnderTest {
        let dir = root.join(format!("box{id}"));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let me = std::env::current_exe().unwrap();
        for tool in ["systemd-run", "systemctl", "qemu-img", "mkfs.fat", "mcopy"] {
            std::os::unix::fs::symlink(&me, bin.join(tool)).unwrap();
        }
        let python = std::env::var("PATH").unwrap().split(':').map(|d| Path::new(d).join("python3")).find(|p| p.exists()).expect("python3");
        std::fs::write(bin.join("python"), python.to_str().unwrap()).unwrap();
        std::fs::write(bin.join("path"), std::env::var("PATH").unwrap()).unwrap();
        std::fs::create_dir_all(dir.join("images")).unwrap();
        std::fs::write(dir.join("images/games.qcow2"), b"image").unwrap();
        attach(&dir.join("attach.sock"));
        let config: host::Config = serde_json::from_value(json!({
            "fleet": fleet, "controller_key": hex::encode(Speaker::public(controller)), "controller_epoch": 1, "box_id": id,
            "uids": [VM_UID, VM_UID + 9], "state": dir.join("state"), "run": dir.join("run"), "qemu": bin.join("qemu"),
            "qemu_img": bin.join("qemu-img"), "images": dir.join("images"), "nested": false, "attach": dir.join("attach.sock"),
            "systemd_run": bin.join("systemd-run"), "systemctl": bin.join("systemctl"), "mkfs_fat": bin.join("mkfs.fat"),
            "mcopy": bin.join("mcopy"), "cpu_millis": 4000, "memory": 8u64 << 30,
        }))
        .unwrap();
        BoxUnderTest { id, control: key(80 + id as u8), host: Arc::new(Mutex::new(Host::open(config).unwrap().with_off(Arc::new(box_games::before_power_off)))), games: Arc::new(box_games::Games::default()) }
    }

    impl BoxUnderTest {
        // the control agent's turn: the controller's orders, done, and said
        fn orders(&self, c: &Controller, after: &mut u64, done: &mut Vec<Value>) {
            let ask = json!({ "after": *after, "done": done }).to_string();
            let answer: Value = serde_json::from_str(&c.ask(&self.control, "compute-orders", ask).unwrap()).unwrap();
            done.clear();
            for e in answer["orders"].as_array().unwrap() {
                let e: commonty_control_worker::wire::Envelope = serde_json::from_value(e.clone()).unwrap();
                *after = e.sequence;
                let r = host::work_as(&self.host, None, |h| h.take(&e));
                if let Err(why) = &r {
                    eprintln!("box {}: {}: {why}", self.id, e.payload);
                }
                done.push(json!({ "seq": e.sequence, "error": r.err() }));
            }
        }
    }

    // --- a person's app ---

    struct Person {
        name: &'static str,
        account: [u8; 32],
        device: SigningKey,
        dir: PathBuf,
        controller: Arc<Controller>,
        boxes: Vec<Arc<BoxUnderTest>>,
        // the network drops as the controller takes a move: its answer and
        // every ask after it are lost until this is off again
        lose: AtomicBool,
        deaf: AtomicBool,
        // the servers others invited them to
        invited: Mutex<Vec<(String, [u8; 32])>>,
    }

    impl Person {
        fn file(&self, path: &str) -> PathBuf {
            // storage is the owner's, whichever device reads it
            self.dir.parent().unwrap().join("storage").join(self.name).join(path)
        }
    }

    impl Source for Person {
        fn me(&self) -> Result<(String, [u8; 32]), String> {
            Ok((self.name.into(), self.account))
        }
        fn controller(&self, op: &str, payload: &Value) -> Result<Value, String> {
            if self.deaf.load(SeqCst) {
                return Err("could not reach the controller".into());
            }
            let answer = self.controller.ask(&self.device, op, payload.to_string())?;
            if payload["do"] == "move" && self.lose.swap(false, SeqCst) {
                self.deaf.store(true, SeqCst);
                return Err("the answer never came".into());
            }
            serde_json::from_str(&answer).map_err(|e| e.to_string())
        }
        // what the box's storage service passes to the compute service
        fn ask(&self, carrier: &[u8; 32], ask: &Value, _: Duration) -> Result<Value, String> {
            let b = self.boxes.iter().find(|b| Speaker::public(&b.control) == *carrier).ok_or("not connected to that box")?;
            let v = box_games::game(&b.host, &b.games, &ask.to_string());
            match v.get("ok") {
                Some(ok) => Ok(ok.clone()),
                None => Err(v["error"].as_str().unwrap_or("no answer").into()),
            }
        }
        fn invited(&self) -> Vec<Invited> {
            let owned = self.invited.lock().unwrap().clone();
            let engine = self.controller.engine.lock().unwrap();
            owned
                .into_iter()
                .filter_map(|(name, owner)| {
                    let hex_owner = hex::encode(owner);
                    let (_, k) = engine.compute.games_of(&hex_owner).find(|(_, k)| k.name == name)?;
                    Some(Invited {
                        node: format!("{name}.david"),
                        name: name.clone(),
                        owner: "david".into(),
                        owner_key: owner,
                        carrier: hex::decode(&k.box_key).unwrap().try_into().unwrap(),
                        thing: commonty_accounts_guests::game_thing(&owner, &name),
                        place: Place::Player,
                    })
                })
                .collect()
        }
        fn players_of(&self, _: &str) -> Vec<(String, String, bool)> {
            vec![]
        }
        fn names(&self) -> BTreeMap<String, String> {
            BTreeMap::new()
        }
        fn invites(&self, _: &str) -> Option<Value> {
            None
        }
        fn members(&self) -> BTreeMap<String, String> {
            BTreeMap::new()
        }
        fn sign_invites(&self, _: &str, _: &[[u8; 32]], _: &[[u8; 32]]) -> Result<(), String> {
            Ok(())
        }
        fn poke(&self, _: &str, _: u16) -> Result<(), String> {
            Ok(())
        }
        fn ssh_key(&self) -> Result<String, String> {
            Ok(SSH.into())
        }
        fn mods_get(&self, _: &str) -> Result<Vec<u8>, String> {
            Err("no mod sources here".into())
        }
        // the list kept on this device (the app seals it)
        fn kept(&self) -> Result<Option<Vec<u8>>, String> {
            Ok(std::fs::read(self.dir.join("games-kept")).ok())
        }
        fn keep(&self, bytes: &[u8]) {
            std::fs::write(self.dir.join("games-kept"), bytes).unwrap();
        }
        fn here(&self) -> Option<u64> {
            Some(1)
        }
        fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(std::fs::read(self.file(path)).ok())
        }
        fn store_write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
            let f = self.file(path);
            std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(f, bytes).map_err(|e| e.to_string())
        }
        fn store_put(&self, path: &str, file: &Path) -> Result<String, String> {
            let n = self.store_versions(path)?.len() + 1;
            self.store_write(&format!("{path}.versions/{n:04}"), &std::fs::read(file).map_err(|e| e.to_string())?)?;
            Ok(format!("{n:04}"))
        }
        fn store_versions(&self, path: &str) -> Result<Vec<String>, String> {
            let mut v: Vec<String> = std::fs::read_dir(self.file(&format!("{path}.versions"))).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v.reverse();
            Ok(v)
        }
        fn store_history(&self, path: &str) -> Result<Vec<(String, u64, u64)>, String> {
            let size = |v: &str| std::fs::metadata(self.file(&format!("{path}.versions/{v}"))).map_or(0, |m| m.len());
            Ok(self.store_versions(path)?.into_iter().map(|v| (v.clone(), v.parse().unwrap_or(0), size(&v))).collect())
        }
        fn store_piece(&self, path: &str, version: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64), String> {
            let all = std::fs::read(self.file(&format!("{path}.versions/{version}"))).map_err(|e| e.to_string())?;
            let from = (offset as usize).min(all.len());
            Ok((all[from..(from + len).min(all.len())].to_vec(), all.len() as u64))
        }
        fn store_list(&self, _: &str) -> Vec<String> {
            vec![]
        }
        fn scratch(&self) -> Result<PathBuf, String> {
            let d = self.dir.join("scratch");
            std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
            Ok(d)
        }
        fn now(&self) -> u64 {
            now()
        }
        fn later(&self, f: Box<dyn FnOnce() + Send>) {
            std::thread::spawn(f);
        }
        // the app's waits, shortened: what they wait for is seconds away here
        fn sleep(&self, d: Duration) {
            std::thread::sleep(d.min(Duration::from_millis(200)));
        }
    }

    // `f` until it gives something, or the day fails with what it last saw
    fn until<T>(what: &str, mut f: impl FnMut() -> Result<T, String>) -> T {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            match f() {
                Ok(v) => return v,
                Err(seen) => assert!(Instant::now() < end, "{what}: {seen}"),
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    // each box's VMs' own errors, and each server's console and status
    fn logs(dir: &Path) {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if f.is_dir() && !f.is_symlink() {
                logs(&f);
            } else if name == "game.log" || name == "status.json" || name.ends_with(".log") {
                eprintln!("--- {}\n{}", f.display(), String::from_utf8_lossy(&std::fs::read(&f).unwrap_or_default()));
            }
        }
    }

    struct Vms(PathBuf);

    impl Drop for Vms {
        fn drop(&mut self) {
            if std::thread::panicking() {
                logs(&self.0);
            }
            for b in ["box1", "box2"] {
                for f in std::fs::read_dir(self.0.join(b).join("bin")).into_iter().flatten().flatten() {
                    if f.path().extension().is_some_and(|e| e == "pid") {
                        if let Some(pid) = std::fs::read_to_string(f.path()).ok().and_then(|p| p.parse::<i32>().ok()) {
                            // SAFETY: the group made for that VM
                            unsafe { libc::kill(-pid, libc::SIGKILL) };
                        }
                    }
                }
            }
            kill_inside(&self.0);
        }
    }

    // what a player's game gets from the server: the world
    fn joined() -> Result<String, String> {
        let mut s = TcpStream::connect(("127.0.0.1", PORT)).map_err(|e| e.to_string())?;
        s.write_all(b"GET /midgard.wld HTTP/1.0\r\n\r\n").map_err(|e| e.to_string())?;
        let mut all = String::new();
        s.read_to_string(&mut all).map_err(|e| e.to_string())?;
        all.split_once("\r\n\r\n").map(|(_, body)| body.to_string()).ok_or(all.clone())
    }

    fn the_day() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755)).unwrap();
        // a copy the computers' user can run, wherever this was built
        let me = std::env::current_exe().unwrap();
        if !me.starts_with(std::env::temp_dir()) {
            let copy = root.join("fleet_e2e");
            std::fs::copy(&me, &copy).unwrap();
            let status = Command::new(&copy).status().unwrap();
            assert!(status.success(), "{status}");
            return;
        }

        // no VM outlives the day, however it ends
        let _vms = Vms(root.to_path_buf());

        let fleet = Speaker::public(&key(200));
        let signer = key(201);
        let (accounts, count, david, ravi) = accounts(fleet);
        let boxes: Vec<Arc<BoxUnderTest>> = [1, 2].map(|id| Arc::new(a_box(id, root, &signer, &hex::encode(fleet)))).into();
        let mut engine = Engine::new(1, now()).unwrap();
        engine.state.recovery_until = now();
        engine.state.authority_until = u64::MAX;
        for b in &boxes {
            let k = hex::encode(Speaker::public(&b.control));
            let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
            let mut n = Node {
                id: b.id, epoch: 1, key: k.clone(), name: format!("home{}", b.id), endpoint: None, origins: Default::default(),
                // the controller keeps no home for a box (#496, addresses.md)
                legacy_home: Default::default(), architecture: "x86_64".into(),
                capabilities: vec!["compute".into(), "compute-cpu:4000".into(), "compute-memory:8192".into()],
                capacity: none(), headroom: none(), installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1,
                lifecycle: Lifecycle::Active, sequence: 0, seen: now(), admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
            };
            n.observed.kvm = true;
            n.observed.compute_images = vec!["games".into()];
            engine.state.nodes.insert(b.id, n);
            engine.pinned.insert(k);
        }
        let config = Config { fleet: hex::encode(fleet), controller: hex::encode(Speaker::public(&signer)), epoch: 1 };
        let controller = Arc::new(Controller { engine: Mutex::new(engine), config, signer, accounts, count });
        // each box's agent and its watch over the game servers
        for b in &boxes {
            let (b, c) = (b.clone(), controller.clone());
            std::thread::spawn(move || {
                let (mut after, mut done) = (0, vec![]);
                loop {
                    b.orders(&c, &mut after, &mut done);
                    box_games::look(&b.host, &b.games);
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
        }
        let person = |name: &'static str, account, device: u8, folder: &str, invited| {
            let dir = root.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            let src = Arc::new(Person { name, account, device: key(device), dir, controller: controller.clone(), boxes: boxes.clone(), lose: AtomicBool::new(false), deaf: AtomicBool::new(false), invited: Mutex::new(invited) });
            (src, &*Box::leak(Box::new(Games::default())))
        };
        let (net, mine) = person("david", david, 2, "david-laptop", vec![]);
        let (ravis, theirs) = person("ravi", ravi, 4, "ravi-phone", vec![]);
        let (laptop, phone): (Arc<dyn Source>, Arc<dyn Source>) = (net.clone(), ravis.clone());
        let ask = |v: Value| mine.handle(laptop.clone(), &v);
        let guest = |v: Value| theirs.handle(phone.clone(), &v);
        let page = |id: &str| ask(json!({ "do": "server", "id": id })).unwrap();
        let is = |id: &str, want: &str| {
            until(want, || {
                ask(json!({ "do": "servers" }))?;
                let p = page(id);
                // a server that failed stays failed: no waiting on it
                assert!(p["state"]["state"] != "failed", "{want}: {p}");
                (p["state"]["state"] == want).then_some(p.clone()).ok_or_else(|| p.to_string())
            })
        };
        let said = |id: &str| {
            let b = &boxes;
            let k = mine.known(&*laptop, id).unwrap();
            let carrier = k.carrier.unwrap();
            b.iter().find(|b| Speaker::public(&b.control) == carrier).unwrap().id
        };

        println!("make");
        ask(json!({ "do": "servers" })).unwrap();
        let made = until("Games is offered", || {
            ask(json!({ "do": "servers" }))?;
            ask(json!({ "do": "create", "game": "terraria", "name": "Ours", "settings": { "WORLD_NAME": "midgard" }, "autoStop": false }))
        });
        let id = made["id"].as_str().unwrap().to_string();
        // its name ends as no other's does: invited by it, once it is made
        let name = made["name"].as_str().unwrap().to_string();
        let node = format!("{name}.david");
        ravis.invited.lock().unwrap().push((name, david));
        is(&id, "running");
        let first = said(&id);
        assert_eq!(until("the server answers", joined), "new-world\n");

        println!("join from a second device, and build");
        until("the guest sees it running", || {
            guest(json!({ "do": "servers" }))?;
            let p = guest(json!({ "do": "server", "id": node }))?;
            (p["state"]["state"] == "running").then_some(()).ok_or_else(|| p.to_string())
        });
        guest(json!({ "do": "join", "id": node })).unwrap();
        let k = theirs.known(&*phone, &node).unwrap();
        phone.ask(&k.carrier.unwrap(), &json!({ "node": node, "req": { "do": "command", "line": "build a tower" } }), Duration::from_secs(30)).unwrap();
        until("the tower is there", || joined().and_then(|w| w.contains("a tower").then_some(()).ok_or(w)));

        println!("stop");
        ask(json!({ "do": "stop", "id": id })).unwrap();
        is(&id, "stopped");
        until("its game is gone", || joined().map_or(Ok(()), Err));
        until("the stop's world is in storage", || {
            let kept = laptop.store_versions(&commonty_app_games::games_worlds::world_path(&id))?;
            (!kept.is_empty()).then_some(()).ok_or_else(|| "none".to_string())
        });

        println!("its box is full: start again on the other");
        controller.engine.lock().unwrap().state.nodes.get_mut(&first).unwrap().capabilities =
            vec!["compute".into(), "compute-cpu:4000".into(), "compute-memory:256".into()];
        let offer = until("the move is offered", || {
            let r = ask(json!({ "do": "start", "id": id }))?;
            (r["move"] == true).then_some(r.clone()).ok_or_else(|| r.to_string())
        });
        assert!(offer["at"].as_u64().is_some(), "the world it would start with was copied at the stop: {offer}");
        assert_eq!(offer["unsure"], false, "{offer}");
        net.lose.store(true, SeqCst);
        ask(json!({ "do": "move", "id": id })).unwrap();
        until("the laptop loses the answer", || {
            let p = page(&id);
            (p["rolling"] == false && !p["rollFailed"].is_null() && p["moving"] == true).then_some(()).ok_or_else(|| p.to_string())
        });

        println!("the owner's other device finishes the move");
        let (other, desk) = person("david", david, 2, "david-desktop", vec![]);
        let other: Arc<dyn Source> = other;
        desk.load_for(&other).unwrap();
        let note = commonty_app_games::games_worlds::move_path(&id);
        let owed = other.store_read(&note).unwrap().expect("the move is noted beside its worlds");
        desk.worlds_pass(&other, None);
        net.deaf.store(false, SeqCst);
        // the laptop, back, sees it done and lets its own note of it go
        mine.worlds_pass(&laptop, None);
        assert_eq!(page(&id)["moving"], false, "{}", page(&id));
        is(&id, "running");
        assert_ne!(said(&id), first, "on the other box");
        assert_eq!(until("the server answers", joined), "new-world\na tower\n", "the change is there");

        // play goes on; a note that storage kept though it was cleared never
        // puts the old world over it
        let k = theirs.known(&*phone, &node).unwrap();
        phone.ask(&k.carrier.unwrap(), &json!({ "node": node, "req": { "do": "command", "line": "build a wall" } }), Duration::from_secs(30)).unwrap();
        until("the wall is there", || joined().and_then(|w| w.contains("a wall").then_some(()).ok_or(w)));
        other.store_write(&note, &owed).unwrap();
        desk.worlds_pass(&other, None);
        assert_eq!(other.store_read(&note).unwrap().unwrap(), b"null");
        assert_eq!(joined().unwrap(), "new-world\na tower\na wall\n");
        // as the new box says them, once the laptop has asked it
        until("and its settings", || {
            let p = page(&id);
            (p["settings"]["WORLD_NAME"] == "midgard").then_some(()).ok_or_else(|| p.to_string())
        });

        println!("resize it while it runs: it restarts at the new size, world kept");
        let size = page(&id)["size"].clone();
        let grown = size["disk_gib"].as_u64().unwrap() + 4;
        ask(json!({ "do": "resize", "id": id, "cores": size["cores"].as_f64().unwrap() as u64, "memoryMib": 2048, "diskGib": grown })).unwrap();
        until("resized", || {
            let p = page(&id);
            (p["size"]["disk_gib"] == grown && p["size"]["memory_mib"] == 2048).then_some(()).ok_or_else(|| p["size"].to_string())
        });
        is(&id, "running");
        assert_eq!(until("the server answers", joined), "new-world\na tower\na wall\n");
        assert!(ask(json!({ "do": "resize", "id": id, "cores": 2, "memoryMib": 2048, "diskGib": grown - 4 })).unwrap_err().contains("only grows"));

        println!("a world from another host is uploaded and put on");
        let zip = root.join("old-host.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        z.start_file("MyOldWorld/midgard.wld", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, b"from another host\n").unwrap();
        z.finish().unwrap();
        mine.upload(&laptop, &id, &zip).unwrap();
        until("the uploaded world is on", || {
            let p = page(&id);
            assert!(p["rollFailed"].is_null(), "{p}");
            (p["rolling"] == false && joined().is_ok_and(|w| w == "from another host\n")).then_some(()).ok_or_else(|| p.to_string())
        });

        println!("stop and delete for good: no disk is left on either box");
        ask(json!({ "do": "stop", "id": id })).unwrap();
        is(&id, "stopped");
        ask(json!({ "do": "delete", "id": id })).unwrap();
        is(&id, "trash");
        ask(json!({ "do": "purge", "id": id })).unwrap();
        for b in &boxes {
            let state = b.host.lock().unwrap().config.state.clone();
            until("purged", || {
                let left: Vec<PathBuf> = ["computers", "trash", "keys"].iter().flat_map(|d| std::fs::read_dir(state.join(d)).unwrap()).map(|e| e.unwrap().path()).collect();
                left.is_empty().then_some(()).ok_or_else(|| format!("{left:?}"))
            });
        }
        println!("fleet_e2e: ok");
    }
}
