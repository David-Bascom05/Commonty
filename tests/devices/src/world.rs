use crate::fault::Door;
use crate::{until, Person};
use commonty_accounts_worker::local::{pump_forever, serve_at};
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A network of the stories' own, with no way out: a device is built with
/// the live fleet.json (the control service's address among it) and no story
/// may reach it. A default route that leads nowhere, as a house whose line is
/// down still has: with none at all the apps behave as on no network
fn own_network() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let others: Vec<String> = fs::read_to_string("/proc/net/dev")
            .unwrap_or_default()
            .lines()
            .filter_map(|l| Some(l.split_once(':')?.0.trim().to_string()))
            // lo, ours, and what a kernel puts in every new namespace
            .filter(|i| i != "lo" && !i.starts_with("cw") && !["tunl0", "sit0", "ip6tnl0", "gre0", "gretap0", "erspan0", "ip_vti0", "ip6_vti0", "ip6gre0"].contains(&i.as_str()))
            .collect();
        assert!(others.is_empty(), "this network has a way out ({others:?}): run the stories in one of their own (unshare --net)");
        sh("ip link add cwout type veth peer name cwnowhere && ip addr add 192.0.2.2/24 dev cwout && ip link set cwout up && ip link set cwnowhere up && ip route add default via 192.0.2.1");
    });
}

/// Run inside a box's network: its own 127.0.0.1:PORT handed to the host's.
/// A box speaks to the users service over https, or to its own machine
/// (accounts/client, safe_url): with the host's plain address it refuses
/// every shared file, so the service is given to it on its own loopback
const FORWARD: &str = "const net = require(\"net\"); const [port, host, ready] = process.argv.slice(1); \
    net.createServer((a) => { const b = net.connect(+port, host); a.pipe(b).pipe(a); \
    a.on(\"error\", () => b.destroy()); b.on(\"error\", () => a.destroy()); }).listen(+port, \"127.0.0.1\", () => require(\"fs\").writeFileSync(ready, \"\"));";

/// The fleet's key at the users service: no one's
const FLEET: [u8; 32] = [5; 32];
const STORAGE_SEED: [u8; 32] = [94; 32];

pub struct WorldSpec {
    /// which world on this machine: its subnet, bridge and namespaces
    pub number: u8,
    pub name: &'static str,
}

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Boxed {
    pub name: &'static str,
    veth: String,
    netns: String,
    script: String,
    logs: PathBuf,
    process: Kill,
}

impl Boxed {
    /// The box stopped and started again, what it keeps on its disk in
    /// memory lost: only before anything was saved on it
    fn restart(&mut self) {
        end_processes(&self.netns);
        let _ = self.process.0.wait();
        // the mounts went with the processes; the socket's file did not
        let _ = fs::remove_file(self.logs.with_extension("").join("retention.sock"));
        self.process = run_box(&self.netns, &self.script, &self.logs);
    }
}

pub struct World {
    pub dir: PathBuf,
    number: u8,
    pub admin_public: String,
    pub users_url: String,
    pub mail_url: String,
    /// the storage service, as devices reach it: through a door
    pub storage_door: Door,
    /// the users service, as devices reach it
    pub users_door: Door,
    pub storage_key: String,
    pub names_key: String,
    pub mail_key: String,
    pub notices: PathBuf,
    pub boxes: Vec<Boxed>,
    pub first_invite: String,
    host: String,
    users_port: u16,
    _services: Vec<Kill>,
    _users: Arc<Mutex<Service>>,
    // last, so the boxes and services are gone before the network is:
    // kept when the story fails, every part's log in it
    _ground: Ground,
}

fn sh(command: &str) {
    let out = Command::new("sh").arg("-c").arg(command).output().expect("sh runs");
    assert!(out.status.success(), "{command}: {}", String::from_utf8_lossy(&out.stderr));
}

fn log(dir: &Path, name: &str) -> Stdio {
    File::options().create(true).append(true).open(dir.join(format!("{name}.log"))).expect("a log file").into()
}

/// A command of the workspace's, built beside the test
pub fn built(name: &str) -> PathBuf {
    let me = std::env::current_exe().unwrap();
    me.ancestors()
        .skip(1)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("build it first: cargo build -p commonty -p commonty-storage-net -p commonty-mail-box ({name} is not beside the test)"))
}

fn worker_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workers").join(name)
}

fn node(script: PathBuf, env: &[(&str, String)], stdout: Stdio, stderr: Stdio) -> Child {
    let node = std::env::var_os("NODE").unwrap_or_else(|| "node".into());
    Command::new(node)
        .arg(script)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .expect("node runs a Worker")
}

fn run_out(command: &mut Command) -> String {
    let out = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(out.status.success(), "{command:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn base64url(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, x)| n | u32::from(*x) << (16 - 8 * i));
        for i in 0..=c.len() {
            out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

const BOX_NAMES: [&str; 3] = ["a", "b", "c"];

impl World {
    pub fn start(spec: WorldSpec) -> World {
        // the world is its own network: no proxy of this machine's is in it
        // (every part inherits this environment)
        static NO_PROXY: std::sync::Once = std::sync::Once::new();
        NO_PROXY.call_once(|| {
            for v in ["http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
                std::env::remove_var(v);
            }
        });
        own_network();
        let n = spec.number;
        let tmp = tempfile::Builder::new().prefix(&format!("two-devices-{}-", spec.name)).tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let ground = Ground { number: n, tmp: Some(tmp) };
        let net = format!("10.77.{n}");
        let host = format!("{net}.1");
        let bridge = format!("cwbr{n}");
        remove_net(n);
        sh(&format!("ip link add {bridge} type bridge && ip addr add {host}/24 dev {bridge} && ip link set {bridge} up"));

        let (admin, admin_public) = commonty_app_device::testing::ssh_key(&dir);
        let names = SigningKey::from_bytes(&[91; 32]);
        let users_key = SigningKey::from_bytes(&[92; 32]);
        let hold = SigningKey::from_bytes(&[93; 32]);
        let storage = SigningKey::from_bytes(&STORAGE_SEED);
        let names_hex = hex::encode(names.verifying_key().to_bytes());
        let storage_hex = hex::encode(storage.verifying_key().to_bytes());

        // the users service
        let mut service = Service::new(FLEET, vec![admin_public.clone()]);
        service.set_mail(Some(MailSide { names: names.clone(), users: users_key.clone(), link_origin: "https://commonty.org".into() }));
        let service = Arc::new(Mutex::new(service));
        // on the bridge for the boxes, on the loopback for this machine's own
        // (the command takes plain HTTP nowhere else)
        let users = serve_at("0.0.0.0:0", service.clone()).expect("the users service listens").port();
        let users_url = format!("http://127.0.0.1:{users}");

        // the mail service
        let notices = dir.join("notices");
        let mut mail = node(
            worker_dir("mail").join("serve.mjs"),
            &[
                ("DOMAIN", "commonty.org".into()),
                ("NAMES_KEY", names_hex.clone()),
                ("USERS_ORIGIN", users_url.clone()),
                ("USERS_KEY", hex::encode(users_key.verifying_key().to_bytes())),
                ("WORKER_SEED", hex::encode(hold.to_bytes())),
                ("WORKER_KEY", hex::encode(hold.verifying_key().to_bytes())),
                ("NOTICE_FROM", "notices@commonty.org".into()),
                ("LINK_ORIGIN", "https://commonty.org".into()),
                ("CF_ACCOUNT", "acct".into()),
                ("CF_API_TOKEN", "token".into()),
                ("PORT", "0".into()),
                ("NOTICES", notices.display().to_string()),
                ("TEST_EMAIL", "1".into()),
                ("FAKE_CF", "1".into()),
            ],
            Stdio::piped(),
            log(&dir, "mail"),
        );
        let mut lines = BufReader::new(mail.stdout.take().unwrap()).lines();
        let port: u16 = lines
            .next()
            .and_then(|l| l.ok()?.strip_prefix("listening ")?.parse().ok())
            .expect("the mail service started");
        std::thread::spawn(move || lines.for_each(drop));
        let mail = Kill(mail);
        // boxes reach it on the bridge, devices too
        let mail_url = format!("http://{host}:{port}");
        pump_forever(service.clone(), mail_url.clone());

        let storage_node = storage_service(&dir, n, &host, &storage, &names_hex, &users_url);

        // the admin signs the first invite, as `commonty account first-invite`
        fs::create_dir_all(dir.join("fleet")).unwrap();
        fs::write(dir.join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
        let out = run_out(Command::new(built("commonty")).args(["account", "first-invite", "--owner", &hex::encode(FLEET), "--url", &users_url, "--key"]).arg(&admin).args(["--repo"]).arg(&dir));
        let first_invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).expect("a first invite").to_string();

        World {
            number: n,
            admin_public,
            storage_door: Door::to(format!("{host}:{}", 21000 + u16::from(n))),
            users_door: Door::to(format!("127.0.0.1:{users}")),
            users_url,
            mail_url,
            storage_key: storage_hex,
            names_key: names_hex,
            mail_key: hex::encode(hold.verifying_key().to_bytes()),
            notices,
            boxes: Vec::new(),
            first_invite,
            host,
            users_port: users,
            _services: vec![mail, storage_node],
            _users: service,
            dir,
            _ground: ground,
        }
    }

    /// The three boxes started. An account made
    /// before this is one they know from the start; one made after it is new
    /// to them, as a person who signs up today is
    pub fn start_boxes(&mut self) {
        let n = self.number;
        let host = self.host.clone();
        let dir = self.dir.clone();
        let storage_hex = self.storage_key.clone();
        let names_hex = self.names_key.clone();
        let users_port = self.users_port;
        let admin_public = self.admin_public.clone();
        let mail_url = self.mail_url.clone();
        let storage_url = format!("http://{host}:{}", 21000 + u16::from(n));
        let mut boxes = Vec::new();
        for (i, name) in BOX_NAMES.into_iter().enumerate() {
            boxes.push(start_box(&dir, n, i, name, &storage_url, &storage_hex, users_port, &names_hex, &admin_public, &mail_url));
        }
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(5))).build().into();
        until("all three boxes known to the storage service", Duration::from_secs(40), || {
            let text = agent.post(&format!("{storage_url}/storage/boxes")).header("content-type", "application/json").send(&b"{}"[..]).ok()?.body_mut().read_to_string().ok()?;
            let v: Value = serde_json::from_str(&text).ok()?;
            (v["boxes"].as_array()?.len() == 3).then_some(())
        });
        // each box asked for the fleet's list as it came up, and asks again an
        // hour later: the first ones heard of no others, and refuse them until
        // then. A fleet's boxes have been up longer than that, so these are
        // started again, now that the list holds all three
        for b in &mut boxes {
            b.restart();
        }

        self.boxes = boxes;
    }

    /// A way to the storage service of one device's own, to break
    pub fn another_storage_door(&self) -> Door {
        Door::to(format!("{}:{}", self.host, 21000 + u16::from(self.number)))
    }

    /// `user`'s device, with a folder of its own, not yet signed in
    pub fn device(&self, user: &str, name: &str) -> Person {
        self.device_through(user, name, &self.storage_door)
    }

    pub fn device_through(&self, user: &str, name: &str, storage: &Door) -> Person {
        let dir = self.dir.join(format!("{user}-{name}"));
        fs::create_dir_all(&dir).unwrap();
        let config = json!({
            "dir": dir.display().to_string(),
            "users": self.users_door.url,
            "owner": hex::encode(FLEET),
            "admins": [self.admin_public],
            "mail": self.mail_url,
            "mailKey": self.mail_key,
            "namesKey": self.names_key,
            "storage": storage.url,
            "storageKey": self.storage_key,
        });
        Person::new(name, config, self.dir.join(format!("{user}-{name}.log")))
    }

    /// The code in the newest invite mailed to `email`, once the person has
    /// confirmed the address (Cloudflare's link, the mail service asks first)
    pub fn invite_mailed_to(&self, email: &str) -> String {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        until(&format!("an invite mailed to {email}"), Duration::from_secs(30), || {
            let _ = agent.post(&format!("{}/test/confirm?email={email}", self.mail_url)).send_empty();
            let text = fs::read_to_string(&self.notices).unwrap_or_default();
            text.lines().rev().find_map(|l| {
                let m: Value = serde_json::from_str(l).ok()?;
                (m["to"] == email).then_some(())?;
                let code = m["text"].as_str()?.split_once('#')?.1.split_whitespace().next()?;
                Some(code.trim_end_matches('.').to_string())
            })
        })
    }

    /// Mail from outside, as Cloudflare's Email Routing hands it over
    /// False: bounced, the address unknown to the mail service
    pub fn mail_from_outside(&self, to: &str, subject: &str) -> bool {
        let raw = format!("From: Shop <shop@example.net>\r\nTo: {to}\r\nSubject: {subject}\r\n\r\nhello\r\n");
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let mut r = agent
            .post(&format!("{}/test/email", self.mail_url))
            .header("x-from", "shop@example.net")
            .header("x-to", to)
            .send(raw.as_bytes())
            .expect("the mail service takes mail");
        r.body_mut().read_to_string().unwrap_or_default().contains("\"rejected\":null")
    }

    /// A box's network cable pulled
    pub fn unplug(&self, name: &str) {
        let b = self.boxes.iter().find(|b| b.name == name).expect("a box");
        sh(&format!("ip link set {} down", b.veth));
    }

    pub fn plug_in(&self, name: &str) {
        let b = self.boxes.iter().find(|b| b.name == name).expect("a box");
        sh(&format!("ip link set {} up", b.veth));
    }
}

// the storage Worker, with the boxes' TPM keys as fleet/boxes has them
fn storage_service(dir: &Path, n: u8, host: &str, storage: &SigningKey, names_hex: &str, users_url: &str) -> Kill {
    let net = format!("10.77.{n}");
    let storage_hex = hex::encode(storage.verifying_key().to_bytes());
        // each box's TPM key: the storage service is told it, as fleet/boxes has it
        let mut tpms = serde_json::Map::new();
    for name in BOX_NAMES {
        let key = dir.join(format!("{name}.tpm.pem"));
        sh(&format!("openssl ecparam -name prime256v1 -genkey -noout -out {}", key.display()));
        let spki = run_out(Command::new("sh").arg("-c").arg(format!("openssl ec -in {} -pubout -outform DER 2>/dev/null | base64 -w0", key.display())));
        tpms.insert(name.into(), json!({ "tpm": spki }));
    }
    // three boxes in three homes, as Cloudflare would see them
    let seen: serde_json::Map<String, Value> = [("US", "NY", "NA"), ("DE", "BE", "EU"), ("JP", "13", "AS")]
        .iter()
        .enumerate()
        .map(|(i, (country, region, continent))| {
            (
                format!("{net}.{}", 11 + i),
                json!({ "cf": { "continent": continent, "country": country, "regionCode": region, "city": region }, "address": format!("198.51.{}.{}", 100 + i, n) }),
            )
        })
        .collect();
    let storage_port = 21000 + u16::from(n);
    let storage_node = Kill(node(
        worker_dir("storage").join("serve.mjs"),
        &[
            ("PORT", storage_port.to_string()),
            // the fleet owner's storage key is made by the first sign-up:
            // no status or checks for them here
            ("OWNER", "0".repeat(64)),
            ("BOXES", Value::Object(tpms).to_string()),
            ("WORKER_SEED", hex::encode(storage.to_bytes())),
            ("WORKER_KEY", storage_hex.clone()),
            ("USERS_URL", users_url.to_string()),
            ("NAMES_KEY", names_hex.to_string()),
            ("FROM", "storage@commonty.org".into()),
            ("TO", "owner@example.net".into()),
            ("MAILBOX", dir.join("storage-mail").display().to_string()),
            ("FAKE_CF", Value::Object(seen).to_string()),
        ],
        log(dir, "storage"),
        log(dir, "storage"),
    ));
    until("the storage service listens", Duration::from_secs(20), || std::net::TcpStream::connect((host, storage_port)).ok());
    storage_node
}

#[allow(clippy::too_many_arguments)]
// Each box's disk is its own and empty: a box takes nothing past 90% full
// (FILL_LIMIT_PERCENT), and the machine's own disk may be fuller than that
fn start_box(dir: &Path, n: u8, i: usize, name: &'static str, storage: &str, storage_key: &str, users_port: u16, names_key: &str, admin_public: &str, mail: &str) -> Boxed {
    let netns = format!("cw{n}{name}");
    let veth = format!("cw{n}{name}h");
    let ip = format!("10.77.{n}.{}", 11 + i);
    sh(&format!(
        "ip netns add {netns} && ip link add {veth} type veth peer name eth0 netns {netns} && \
         ip link set {veth} master cwbr{n} up && ip -n {netns} addr add {ip}/24 dev eth0 && \
         ip -n {netns} link set eth0 up && ip -n {netns} link set lo up && ip -n {netns} route add default via 10.77.{n}.1"
    ));
    let users = format!("http://127.0.0.1:{users_port}");
    let node = std::env::var_os("NODE").map(PathBuf::from).unwrap_or_else(|| "node".into());
    let at = dir.join(format!("box-{name}"));
    fs::create_dir_all(at.join("data")).unwrap();
    // how the mail box finds the store, as os/services/storage writes it: the
    // retention service holds it, under /etc (each box's own mount below)
    let mapping = at.join("retention.json");
    fs::write(&mapping, json!([{ "disk": 0, "root": at.join("data"), "state": at.join("state"), "socket": at.join("retention.sock") }]).to_string()).unwrap();
    fs::create_dir_all("/etc/commonty-storage").expect("root");
    let config = at.join("box.json");
    let key_file = at.join("box.key");
    fs::write(
        &config,
        json!({
            "listen": format!("{ip}:7480"),
            "data": at.join("data"),
            "state_dir": at.join("state"),
            "key_file": key_file,
            "name": name,
            "region": "claimed",
            "home": "claimed",
            "worker": storage,
            "worker_key": storage_key,
            "relay": storage,
            "retention_socket": at.join("retention.sock"),
            "users": users,
            "users_owner": hex::encode(FLEET),
            "users_names_key": names_key,
            "admin_keys": [admin_public],
        })
        .to_string(),
    )
    .unwrap();
    // the mail box as os/services/mail writes it, with nothing by hand: an
    // empty accounts file, and the users log for a box that reads it
    let accounts = at.join("mail-accounts");
    fs::write(&accounts, "").unwrap();
    let mail_config = at.join("mail.json");
    fs::write(
        &mail_config,
        json!({
            "worker": mail, "data": at.join("data"), "key_file": key_file, "accounts_file": accounts,
            "users": users, "users_owner": hex::encode(FLEET), "admin_keys": [admin_public],
        })
        .to_string(),
    )
    .unwrap();
    let key = run_out(Command::new(built("commonty-storage-box")).arg("--config").arg(&config).arg("key"));
    // the TPM's word for the box's key, a software key standing for the TPM
    let bound = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let message = at.join("tpm-message");
    fs::write(&message, commonty_storage_net::tpm::message(name, &hex32(&key), bound)).unwrap();
    let signature = at.join("tpm-signature");
    sh(&format!("openssl dgst -sha256 -sign {} -out {} {}", dir.join(format!("{name}.tpm.pem")).display(), signature.display(), message.display()));
    fs::write(at.join("box.key.tpm"), format!("{bound} {}\n", base64url(&fs::read(&signature).unwrap()))).unwrap();

    let logs = dir.join(format!("box-{name}.log"));
    // its own /run too: the change feed's socket is a fixed path there
    let script = format!(
        "mount -t tmpfs tmpfs /run && mkdir -p /run/commonty-feed && \
         mount -t tmpfs -o size=2g tmpfs '{data}' && \
         mount -t tmpfs tmpfs /etc/commonty-storage && cp '{mapping}' /etc/commonty-storage/retention.json && \
         {{ '{node}' -e '{FORWARD}' {users_port} 10.77.{n}.1 /run/users-ready & }} && \
         while [ ! -e /run/users-ready ]; do sleep 0.05; done && \
         '{retention}' --config '{config}' prepare && \
         {{ '{retention}' --config '{config}' serve & }} && \
         while [ ! -S '{socket}' ]; do sleep 0.05; done && \
         {{ '{mailbox}' --config '{mail_config}' serve & }} && \
         exec '{server}' --config '{config}' serve",
        retention = built("commonty-retention").display(),
        mailbox = built("commonty-mail-box").display(),
        server = built("commonty-storage-box").display(),
        config = config.display(),
        mail_config = mail_config.display(),
        mapping = mapping.display(),
        data = at.join("data").display(),
        socket = at.join("retention.sock").display(),
        node = node.display(),
    );
    File::create(&logs).unwrap();
    let process = run_box(&netns, &script, &logs);
    Boxed { name, veth, netns, script, logs, process }
}

fn run_box(netns: &str, script: &str, logs: &Path) -> Kill {
    let out = File::options().append(true).open(logs).expect("a box's log");
    let process = Command::new("ip")
        .args(["netns", "exec", netns, "sh", "-c", script])
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .expect("the box starts");
    Kill(process)
}

// every process in a namespace, by its number
fn end_processes(netns: &str) {
    let _ = Command::new("sh").arg("-c").arg(format!("for p in $(ip netns pids {netns} 2>/dev/null); do kill -9 $p; done")).status();
}

fn hex32(s: &str) -> [u8; 32] {
    let mut k = [0; 32];
    hex::decode_to_slice(s, &mut k).expect("a key in hex");
    k
}

// a world's namespaces and bridge, with every process in them
fn remove_net(n: u8) {
    for name in BOX_NAMES {
        let ns = format!("cw{n}{name}");
        end_processes(&ns);
        let _ = Command::new("sh")
            .arg("-c")
            .arg(format!("ip netns del {ns} 2>/dev/null; ip link del cw{n}{name}h 2>/dev/null"))
            .status();
    }
    let _ = Command::new("ip").args(["link", "del", &format!("cwbr{n}")]).stderr(Stdio::null()).status();
}

// Made first, so a world that fails half way up keeps its logs and takes its
// network down too
struct Ground {
    number: u8,
    tmp: Option<tempfile::TempDir>,
}

impl Drop for Ground {
    fn drop(&mut self) {
        remove_net(self.number);
        if !(std::thread::panicking() || std::env::var_os("TWO_DEVICES_KEEP").is_some()) {
            return;
        }
        let Some(tmp) = self.tmp.take() else { return };
        let kept = tmp.keep();
        let Some(to) = std::env::var_os("TWO_DEVICES_LOGS").map(PathBuf::from) else {
            eprintln!("every part's log: {}", kept.display());
            return;
        };
        let dest = to.join(kept.file_name().unwrap());
        let _ = fs::create_dir_all(&dest);
        for f in fs::read_dir(&kept).into_iter().flatten().flatten() {
            if f.path().extension().is_some_and(|e| e == "log") {
                let _ = fs::copy(f.path(), dest.join(f.file_name()));
            }
        }
        eprintln!("every part's log: {}", dest.display());
    }
}
