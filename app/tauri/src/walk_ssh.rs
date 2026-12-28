//! The walk's way to a computer's shell, the one people have: the page's
//! terminal runs `commonty computer ssh dev`, whose key, address, way there
//! and signatures come over the agent's socket; stock ssh, through the app's
//! own network stack and a private network's routers, meets an ssh server.
//! Made up: the controller's word on the computer, the network's records,
//! the person's Allow, and that the server is this machine's (`WALK_SSHD`,
//! a path; without it dev's shell is run here, with nothing between).
use commonty_agent::proto::{Request, Risk};
use commonty_agent::server::{Backend, Question, Reply, Server};
use commonty_app_computers::computers::{command_here, key_shown, login_signed, openssh_public};
use commonty_network::addr::NetId;
use commonty_network::rules::{Entry, Kind, Network, Role};
use commonty_network::userspace::Stack;
use commonty_network::{NetTrust, Router};
use commonty_transport::{mem::Hub, NodeKey};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};

const HOST: &str = "dev.david.internal";

/// `commonty computer ssh <name>` with this way there, None without WALK_SSHD
pub(crate) fn command(name: &str) -> Result<Option<Command>, String> {
    static WAY: OnceLock<Result<Way, String>> = OnceLock::new();
    let Some(sshd) = std::env::var_os("WALK_SSHD") else { return Ok(None) };
    let way = WAY.get_or_init(|| Way::made(Path::new(&sshd))).as_ref().map_err(Clone::clone)?;
    let mut c = command_here(name)?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(way.dir.join("bin")).chain(std::env::split_paths(&path))).map_err(|e| e.to_string())?;
    c.env("COMMONTY_AGENT", way.dir.join("agent/agent.sock")).env("PATH", path);
    Ok(Some(c))
}

struct Way {
    dir: PathBuf,
    _server: Arc<Server>,
    _computer: Arc<Stack>,
}

struct App {
    key: SigningKey,
    user: String,
    rt: tokio::runtime::Runtime,
    stack: Arc<Stack>,
}

impl Backend for App {
    fn session(&self) -> Option<u64> {
        Some(1)
    }
    fn show_unlock(&self) {}
    fn ask(&self, _: &Question) -> bool {
        true
    }
    fn serve(&self, req: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        match req {
            Request::ComputersKey => Ok(Reply::Json(key_shown(&self.key))),
            Request::ComputersReach { .. } => Ok(Reply::Json(json!({ "host": HOST, "user": self.user, "proxy": true }))),
            Request::ComputersConnect { .. } => {
                let (rt, stack) = (self.rt.handle().clone(), self.stack.clone());
                let ip = stack.resolve(HOST).ok_or("dev is not on the network")?;
                Ok(Reply::Pipe(json!({ "host": HOST }), Box::new(move |from, into| {
                    commonty_app_device::privnet::carry(&rt, &stack, (ip, 22).into(), from, into);
                })))
            }
            Request::ComputersSign { data } => Ok(Reply::Json(login_signed(&data, &self.key)?)),
            _ => Err("not a computers request".into()),
        }
    }
}

fn why(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("the walk's ssh: {what}: {e}")
}

fn said(c: &mut Command) -> Result<String, String> {
    let name = c.get_program().to_string_lossy().into_owned();
    let o = c.stdin(Stdio::null()).output().map_err(why(&name))?;
    if !o.status.success() {
        return Err(format!("the walk's ssh: {name}: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn runs(file: &Path, script: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(file, script).map_err(why("a script"))?;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o700)).map_err(why("a script"))
}

impl Way {
    fn made(sshd: &Path) -> Result<Way, String> {
        let dir = std::env::var_os("HOME").map(PathBuf::from).ok_or("no HOME")?.join("walk-ssh");
        std::fs::create_dir_all(dir.join("bin")).map_err(why("its folder"))?;
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
        let key = SigningKey::from_bytes(&seed);

        // the computer's ssh server, one for each connection
        said(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(dir.join("host")))?;
        std::fs::write(dir.join("keys"), openssh_public(&key.verifying_key().to_bytes()) + "\n").map_err(why("the key"))?;
        let d = dir.display();
        std::fs::write(dir.join("sshd_config"), format!("HostKey {d}/host\nAuthorizedKeysFile {d}/keys\nAuthenticationMethods publickey\n\
            StrictModes no\nUsePAM no\nPrintMotd no\nPrintLastLog no\nPidFile none\nForceCommand env ENV= PS1='david@dev:~$ ' sh\n")).map_err(why("its settings"))?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(why("a port"))?;
        let at: SocketAddr = listener.local_addr().map_err(why("a port"))?;
        let (sshd, config, log) = (sshd.to_path_buf(), dir.join("sshd_config"), dir.join("sshd.log"));
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let s = std::os::fd::OwnedFd::from(s);
                let Ok(out) = s.try_clone() else { continue };
                match Command::new(&sshd).arg("-i").arg("-f").arg(&config).arg("-E").arg(&log).stdin(s).stdout(out).stderr(Stdio::null()).spawn() {
                    Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
                    Err(e) => eprintln!("walk: {}: {e}", sshd.display()),
                }
            }
        });

        // stock ssh, reading none of the person's files and writing none
        let ssh = said(Command::new("sh").args(["-c", "command -v ssh"]))?;
        std::fs::write(dir.join("ssh_config"), format!("UserKnownHostsFile {d}/known\nGlobalKnownHostsFile none\n")).map_err(why("ssh's settings"))?;
        runs(&dir.join("bin/ssh"), &format!("#!/bin/sh\nexec '{ssh}' -F '{d}/ssh_config' \"$@\"\n"))?;

        // the member's network: this device, and dev on its box
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(why("a runtime"))?;
        let on = rt.enter();
        let hub = Hub::new();
        let node = |name: &str, k: u8, hosted| Entry { name: name.into(), owner: "david".into(), carrier: NodeKey([k; 32]), device: None, role: Role::Full, hosted };
        let net = Network::new(NetId::of("member", &[10; 32]), Kind::Member, "david", vec![node("dev", 1, true), node("laptop", 2, false)]);
        let port = |k: u8, name: &str| {
            let trust = NetTrust::new();
            let r = Router::new(hub.node(NodeKey([k; 32]), trust.clone(), vec![commonty_network::ALPN.to_vec()]));
            trust.set(&r);
            tokio::spawn(r.clone().serve());
            r.set(vec![net.clone()]);
            let port = r.attach(&net.id, name).ok_or_else(|| format!("{name} is not on the walk's network"))?;
            Ok::<_, String>((r, port))
        };
        let (box_, dev) = port(1, "dev.david")?;
        let (laptop, here) = port(2, "laptop.david")?;
        let computer = Stack::computer(box_, dev, 22, at).ok_or("no computer on the walk's network")?;
        let stack = Stack::start(laptop, here).ok_or("no way onto the walk's network")?;
        drop(on);

        // the app's agent, and the command where the app puts it
        let socket = commonty_agent::ipc::Listener::bind(&dir.join("agent/agent.sock")).map_err(why("the agent's socket"))?;
        let user = said(Command::new("id").arg("-un"))?;
        let server = Server::start(Arc::new(App { key, user, rt, stack }), socket, &dir.join("in"));
        let bin = commonty_agent::install::bin_dir().map_err(why("the command's folder"))?;
        let cli = commonty_agent::install::source_dir().ok_or("no commonty-cli beside the app")?.join("commonty-cli");
        std::fs::create_dir_all(&bin).map_err(why("the command's folder"))?;
        if !bin.join("commonty").exists() {
            std::os::unix::fs::symlink(cli, bin.join("commonty")).map_err(why("the command"))?;
        }
        Ok(Way { dir, _server: server, _computer: computer })
    }
}
