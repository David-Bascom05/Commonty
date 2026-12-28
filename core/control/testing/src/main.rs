//! commonty-test-controllers <workerd> <controller before> <this one> <stand-ins>:
//! a box of this release, whose facts name sites, beside the controller before
//! and then beside this one, on the same storage. Both are the Workers as they
//! are deployed, in Cloudflare's own runtime; Cloudflare's API and the users
//! service are made up (tests/control/cloudflare.js).
use commonty_control_agent::v2::{self, Journal};
use commonty_control_worker::{authority::ClientRequest, doors, wire::{digest, Envelope}};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FLEET: [u8; 32] = [55; 32];
const AT: &str = "127.0.0.1:18787";
/// a tunnel is made, counted and led to in turns of half a minute
const TURNS: u64 = 240;

fn public(k: &SigningKey) -> String {
    hex::encode(k.verifying_key().to_bytes())
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}
fn amount(cpu: u64) -> Value {
    json!({ "cpu_millis": cpu, "memory_bytes": 1u64 << 30, "scratch_bytes": 0, "named": [] })
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The Worker in `code` on the storage in `dir`, told `deployment`
fn start(workerd: &str, code: &str, stand_ins: &str, dir: &Path, deployment: &Value, seed: &str) -> Running {
    let text = |s: &str| serde_json::to_string(s).unwrap();
    let config = format!(
        r#"using Workerd = import "/workerd/workerd.capnp";
const config :Workerd.Config = (
  services = [
    (name = "controller", worker = .controller),
    (name = "cloudflare", worker = .cloudflare),
    # there is no way out of here
    (name = "internet", worker = .cloudflare),
    (name = "disk", disk = (path = {disk}, writable = true)),
  ],
  sockets = [
    (name = "http", address = "{AT}", http = (), service = "controller"),
    (name = "made-up", address = "127.0.0.1:18788", http = (), service = "cloudflare"),
  ],
);
const cloudflare :Workerd.Worker = (
  modules = [(name = "cloudflare.js", esModule = embed "cloudflare.js")],
  compatibilityDate = "2026-01-01",
);
const controller :Workerd.Worker = (
  modules = [
    (name = "index.js", esModule = embed "index.js"),
    (name = "index_bg.wasm", wasm = embed "index_bg.wasm"),
  ],
  compatibilityDate = "2026-01-01",
  globalOutbound = "cloudflare",
  durableObjectNamespaces = [(className = "Controller", uniqueKey = "controller", enableSql = true)],
  durableObjectStorage = (localDisk = "disk"),
  bindings = [
    (name = "CONTROLLER", durableObjectNamespace = "Controller"),
    (name = "ROUTES", kvNamespace = "cloudflare"),
    (name = "USERS", service = "cloudflare"),
    (name = "DEPLOYMENT", text = {deployment}),
    (name = "VERSION", text = "test"),
    (name = "CONTROLLER_SEED", text = {seed}),
    (name = "OIDC_KEY", text = ""),
    (name = "TUNNEL_TOKEN", text = "a token"),
  ],
);
"#,
        disk = text(dir.join("storage").to_str().unwrap()),
        deployment = text(&deployment.to_string()),
        seed = text(seed),
    );
    std::fs::create_dir_all(dir.join("storage")).unwrap();
    std::fs::write(dir.join("config.capnp"), config).unwrap();
    // it reads files beside its settings only
    for (from, name) in [(stand_ins, "cloudflare.js"), (&*format!("{code}/index.js"), "index.js"), (&*format!("{code}/index_bg.wasm"), "index_bg.wasm")] {
        std::fs::write(dir.join(name), std::fs::read(from).unwrap()).unwrap();
    }
    // a reply is numbered by the clock's second at least (engine.rs, `reply`):
    // no deploy follows another within one, so no start here does
    std::thread::sleep(Duration::from_secs(2));
    let child = Command::new(workerd).args(["serve", "--experimental"]).arg(dir.join("config.capnp")).stdin(Stdio::null()).spawn().unwrap();
    let running = Running(child);
    let until = Instant::now() + Duration::from_secs(30);
    while ureq::get(format!("http://{AT}/v2/version")).call().is_err() {
        assert!(Instant::now() < until, "the controller does not answer");
        std::thread::sleep(Duration::from_millis(200));
    }
    running
}

/// One question of the box, as the agent asks it (enrollment.rs, `call`)
fn ask(key: &SigningKey, controller: &str, operation: &str, payload: String) -> Result<String, String> {
    let fleet = hex::encode(FLEET);
    let one = |operation: &str, nonce: String, payload: String| {
        let mut r = ClientRequest { subject: public(key), nonce, expires: now() + 30, operation: operation.into(), payload, signature: String::new() };
        r.signature = hex::encode(key.sign(&r.bytes(&fleet)?).to_bytes());
        let mut answer = ureq::post(format!("http://{AT}/v2/client")).header("cf-connecting-ip", "192.0.2.1").send(serde_json::to_vec(&r).unwrap()).map_err(|e| e.to_string())?;
        let reply: Envelope = serde_json::from_str(&answer.body_mut().read_to_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        reply.verify(controller, &fleet, &r.subject, now())?;
        Ok::<_, String>(reply.payload)
    };
    let mut nonce = [0u8; 32];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").unwrap(), &mut nonce).unwrap();
    let challenge: Value = serde_json::from_str(&one("challenge", hex::encode(nonce), "null".into())?).unwrap();
    one(operation, challenge["nonce"].as_str().unwrap().into(), payload)
}

/// The box connects and reports, and takes the plan it is answered
fn connect(config: &v2::Config, journal: &mut Journal, key: &SigningKey) {
    use tungstenite::client::IntoClientRequest;
    journal.pending = None;
    let report = v2::report(config, journal, now(), key).unwrap();
    let mut hello = format!("ws://{AT}/v2/connect").into_client_request().unwrap();
    hello.headers_mut().insert("x-commonty-auth", serde_json::to_string(&report).unwrap().parse().unwrap());
    let (mut socket, _) = tungstenite::connect(hello).expect("the box is not let in");
    let plan = loop {
        match socket.read().unwrap() {
            tungstenite::Message::Text(t) if t.starts_with('{') => break t,
            _ => {}
        }
    };
    v2::receive(config, journal, &serde_json::from_str(&plan).unwrap(), now()).expect("the box refuses the plan");
    let _ = socket.close(None);
}

/// What was asked of the made-up Cloudflare for sites
fn made() -> Value {
    serde_json::from_str(&ureq::get("http://127.0.0.1:18788/made").call().unwrap().body_mut().read_to_string().unwrap()).unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [workerd, before, this, stand_ins] = &args[..] else { panic!("commonty-test-controllers <workerd> <controller before> <this one> <stand-ins>") };
    let dir = std::env::temp_dir().join(format!("commonty-test-controllers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (key, signer) = (SigningKey::from_bytes(&[11; 32]), SigningKey::from_bytes(&[1; 32]));
    let controller = public(&signer);
    let run = |program: &str, args: &[&str]| assert!(Command::new(program).args(args).current_dir(&dir).status().unwrap().success(), "{program}");
    run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", "release"]);

    // the release the box runs, which says it can be a door
    let contract = json!({
        "schema": 2, "id": 1, "adapter": "PublicGit", "mode": "Replicated", "resources": amount(100), "architectures": ["x86_64"],
        "capabilities": [], "dependencies": [], "data": "PublicVerified", "verifier": "ContentDigest",
        "scaling": { "minimum": 1, "maximum": 4, "demand_per_instance": 100, "trusted_ingress": true },
        "readiness": { "path": "/ready", "digest": null, "needs_data": false }, "effect": "Pure", "safe_overlap": true,
        "checkpoint_format": null, "state_format": 1, "compatible_state": [1], "required_features": [],
    });
    let contracts = json!([contract]).to_string();
    let message = json!({ "counter": 1, "created": 90, "boxes": { "one": {
        "system": "/nix/store/test-system", "closure": "aa".repeat(32), "service_contracts": digest(contracts.as_bytes()),
        "update_state_protocol": 2, "release_signers": "bb".repeat(32), "control_capabilities": [doors::DOOR], "control_architecture": "x86_64",
    } } }).to_string();
    std::fs::write(dir.join("release.json"), &message).unwrap();
    run("ssh-keygen", &["-q", "-Y", "sign", "-f", "release", "-n", "commonty-release", "release.json"]);
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
    let release = json!({ "signed": { "message": message, "signature": read("release.json.sig") }, "contracts": contracts }).to_string();

    let config: v2::Config = serde_json::from_value(json!({
        "schema": 2, "fleet": hex::encode(FLEET), "box_id": 1, "box_epoch": 1, "controller_epoch": 1, "controller_key": controller,
        "endpoint": "https://controller.invalid", "box_name": "one", "release_keys": [], "contracts": [contract], "capabilities": [doors::DOOR],
        "architecture": "x86_64", "service_origin": "", "capacity": amount(4000), "headroom": amount(100),
    })).unwrap();
    let mut journal: Journal = config.initialize().unwrap();
    let pin = json!({ "node": {
        "id": 1, "epoch": 1, "key": public(&key), "name": "one", "home": "", "architecture": "x86_64", "capabilities": [], "capacity": amount(4000),
        "headroom": amount(100), "installed": {}, "release": "", "release_counter": 0, "lifecycle": "Active", "sequence": 0, "seen": 0, "admission_backoff": 0,
    }, "origins": {} });
    let deployment = json!({
        "control": { "fleet": hex::encode(FLEET), "controller": controller, "epoch": 1 }, "box_domain": "commonty.example",
        "release_keys": [read("release.pub").trim()], "pins": [pin], "resources": [], "tunnels": { "account": "account", "zone": "zone" },
        "sites_under": { "domain": "commonty.example", "zone": "zone", "ownerOnly": true },
    });
    let seed = hex::encode([1u8; 32]);
    let door = |have: Value| ask(&key, &controller, "sites-door", json!({ "have": have }).to_string());

    println!("the controller before: the box is let in and takes its plan, and gets no key");
    {
        let _running = start(workerd, before, stand_ins, &dir, &deployment, &seed);
        ask(&key, &controller, "box-release", release.clone()).expect("the release is refused");
        connect(&config, &mut journal, &key);
        println!("  its answer to a door: {}", door(json!([])).expect_err("the controller before knows doors"));
        // and goes on as before
        connect(&config, &mut journal, &key);
        std::thread::sleep(Duration::from_secs(35));
        connect(&config, &mut journal, &key);
        assert_eq!(made()["tunnels"], json!({}), "a tunnel was made");
    }
    println!("this controller, on the same storage: the box is a door");
    {
        let _running = start(workerd, this, stand_ins, &dir, &deployment, &seed);
        connect(&config, &mut journal, &key);
        let until = Instant::now() + Duration::from_secs(TURNS);
        let tunnels = loop {
            let answer: doors::Answer = serde_json::from_str(&door(json!([])).expect("a door is not answered")).unwrap();
            if !answer.tunnels.is_empty() {
                break answer.tunnels;
            }
            assert!(Instant::now() < until, "the door got no key; Cloudflare was asked {}", made());
            std::thread::sleep(Duration::from_secs(5));
        };
        assert_eq!(tunnels.len(), 1);
        assert_eq!(tunnels[&1].as_deref(), Some("the-key-of-tunnel-1"));
        assert_eq!(made()["tunnels"]["tunnel-1"]["ingress"], json!([{ "service": format!("http://127.0.0.1:{}", doors::PORT) }]));
        assert_eq!(made()["records"], json!([]), "a name leads somewhere though no site is up");
        connect(&config, &mut journal, &key);
    }
    println!("the controller before again: the box stays well, and is given no other key");
    {
        let _running = start(workerd, before, stand_ins, &dir, &deployment, &seed);
        connect(&config, &mut journal, &key);
        door(json!([1])).expect_err("the controller before knows doors");
    }
    std::fs::remove_dir_all(&dir).unwrap();
    println!("ok");
}
