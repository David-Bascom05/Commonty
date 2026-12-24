//! The users Worker's logic on an ordinary machine with a made-up fleet, for
//! tests across machines (tests/storage): no Cloudflare, test keys only.
//!
//!   commonty-users-local admin-key
//!       the test admin's SSH key, which signs the first invite
//!   commonty-users-local serve <listen> -
//!       stdin: the names seed, then a <name>=<root seed> line a member. The
//!       first member joins by the first invite and owns the fleet; each
//!       later one is invited by it and joins; then the log is served
//!   commonty-users-local invite <listen> -
//!       stdin: the names seed. An empty fleet with its first invite, printed
//!       as a person types it, then served: for a sign-up through an app
//!   commonty-users-local remove <url> <admin>=@<file> <member>=@<file>
//!       the admin (the first member) removes the member
//!   commonty-users-local rotate <url> <member>=@<file> -
//!       the member's recovery key replaced at the users service, witnessed
//!       by its device (the first way, vouched for)
//!
//! Seeds are secrets: "-" reads one from stdin, "@<file>" from a file only
//! its owner reads; never on the command line (ps, /proc and shell history
//! show it).
//!
//! A member's storage owner key is the public half of its root seed (the
//! seed `commonty-storage` derives from the recovery key); its invite and
//! device keys are made from that seed, so every command finds them again.
use commonty_accounts::transport::Local;
use commonty_accounts::Users;
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_worker::local::serve_at;
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

// the fleet's key: no one's
const FLEET: Key = [5; 32];

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn admin_public() -> Result<String, String> {
    admin()
        .public_key()
        .to_openssh()
        .map_err(|e| e.to_string())
}

fn seed(hexed: &str) -> Result<[u8; 32], String> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(hexed.trim(), &mut k).map_err(|_| "a seed is 64 hex digits".to_string())?;
    Ok(k)
}

// a recovery key's seed: "-" from stdin, "@<file>" from a private file
fn secret_seed(arg: &str) -> Result<[u8; 32], String> {
    if arg == "-" {
        let mut line = String::new();
        use std::io::{BufRead, Read};
        std::io::stdin().lock().take(4096).read_line(&mut line).map_err(|e| e.to_string())?;
        return seed(&line);
    }
    if let Some(path) = arg.strip_prefix('@') {
        // opened once, and the open file checked: no swap between check and read
        use std::io::Read;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // non-blocking, so a pipe named there does not hang the open
        let f = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).custom_flags(0o4000).open(path).map_err(|e| e.to_string())?
        };
        let m = f.metadata().map_err(|e| e.to_string())?;
        if !m.is_file() {
            return Err(format!("{path} is not a file"));
        }
        if m.permissions().mode() & 0o077 != 0 {
            return Err(format!("{path} can be read by others: chmod 600 it"));
        }
        if std::fs::metadata("/proc/self").map(|p| p.uid()).is_ok_and(|u| u != m.uid()) {
            return Err(format!("{path} is not yours"));
        }
        let mut text = String::new();
        f.take(4096).read_to_string(&mut text).map_err(|e| e.to_string())?;
        return seed(&text);
    }
    Err("give a recovery key's seed as - (stdin) or @<file> (a private file), never on the command line".into())
}

struct Member {
    name: String,
    root: SigningKey,
    invite: SigningKey,
    device: SigningKey,
}

fn derived(root: &[u8; 32], what: &str) -> SigningKey {
    let mut h = Sha256::new();
    h.update(format!("commonty-users-local {what}\0").as_bytes());
    h.update(root);
    SigningKey::from_bytes(&h.finalize().into())
}

fn member(arg: &str) -> Result<Member, String> {
    let (name, s) = arg.split_once('=').ok_or("<name>=<root seed hex>")?;
    member_with(name, seed(s)?)
}

fn member_with(name: &str, root: [u8; 32]) -> Result<Member, String> {
    Ok(Member {
        name: name.to_string(),
        root: SigningKey::from_bytes(&root),
        invite: derived(&root, "invite"),
        device: derived(&root, "device"),
    })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// the fleet's users service, empty, on this machine
fn fleet(names: &SigningKey) -> Result<(Local, Users), String> {
    let admin_key = admin_public()?;
    let mut service = Service::new(FLEET, vec![admin_key.clone()]);
    service.set_mail(Some(MailSide {
        names: names.clone(),
        users: derived(&[0; 32], "users"),
        link_origin: "https://commonty.org".into(),
    }));
    // allowance tokens (allowance.rs), when the test names a seed and the
    // storage Worker's key
    let hex32 = |name: &str| -> Option<[u8; 32]> { seed(&std::env::var(name).ok()?).ok() };
    service.set_allowance(hex32("COMMONTY_ALLOWANCE_SEED"), hex32("COMMONTY_STORAGE_WORKER_KEY"));
    service.set_allowance_storage(std::env::var("COMMONTY_STORAGE_URL").ok());
    let local = Local::new(service);
    *local.now.lock().unwrap_or_else(|e| e.into_inner()) = now();
    let u = Users::new(Box::new(local.clone()), FLEET, vec![admin_key]);
    Ok((local, u))
}

// the first invite, by the admin key
fn first_invite(u: &Users, invite: Key) -> Result<(), String> {
    let st = u.state()?;
    let act = Act::Names(Entry {
        signer: FLEET,
        seq: Users::next_names_seq(&st, &FLEET),
        action: Action::Invite(invite),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act))
        .and_then(|s| s.to_pem(ssh_key::LineEnding::LF))
        .map_err(|e| e.to_string())?;
    u.submit(vec![u.admin_signed(&act, sig)], json!({}))?;
    Ok(())
}

fn serve_invite(listen: &str, names: &str) -> Result<(), String> {
    let names = SigningKey::from_bytes(&seed(names)?);
    let (local, u) = fleet(&names)?;
    // of no worth but to this made-up fleet, which only this machine reaches
    let secret: [u8; 16] = derived(&names.to_bytes(), "first invite").to_bytes()[..16].try_into().map_err(|_| "no invite")?;
    let code = commonty_accounts::codes::invite_code(&secret);
    first_invite(&u, commonty_accounts::codes::invite_key(&secret).verifying_key().to_bytes())?;
    println!("Invite code: {code}");
    listening(listen, &local, &names, 0)
}

fn serve(listen: &str, names: &str, members: &[Member]) -> Result<(), String> {
    let names = SigningKey::from_bytes(&seed(names)?);
    let (local, u) = fleet(&names)?;
    let (first, rest) = members.split_first().ok_or("name one member at least")?;
    first_invite(&u, first.invite.verifying_key().to_bytes())?;
    u.hold(&first.invite, &first.name)?;
    let owner = u.sign_up(&first.invite, &first.name, &first.root, &first.device, None)?;
    for m in rest {
        u.invite(&owner, &first.device, &m.invite.verifying_key().to_bytes(), None, None)?;
        u.hold(&m.invite, &m.name)?;
        u.sign_up(&m.invite, &m.name, &m.root, &m.device, None)?;
    }
    listening(listen, &local, &names, members.len())
}

fn listening(listen: &str, local: &Local, names: &SigningKey, members: usize) -> Result<(), String> {
    let addr = serve_at(listen, local.service.clone()).map_err(|e| e.to_string())?;
    println!(
        "serving the users log on {addr}: fleet {}, names key {}, {} member(s)",
        hex::encode(FLEET),
        hex::encode(names.verifying_key().to_bytes()),
        members
    );
    loop {
        std::thread::park();
    }
}

fn remove(url: &str, admin: &Member, target: &Member) -> Result<(), String> {
    let u = Users::http(url, FLEET, vec![admin_public()?]);
    u.remove_member(
        &admin.invite.verifying_key().to_bytes(),
        &admin.device,
        &target.invite.verifying_key().to_bytes(),
    )?;
    println!("{} removed {}", admin.name, target.name);
    Ok(())
}

fn rotate(url: &str, m: &Member, new: [u8; 32]) -> Result<(), String> {
    let u = Users::http(url, FLEET, vec![admin_public()?]);
    let new = SigningKey::from_bytes(&new);
    let account = m.invite.verifying_key().to_bytes();
    let step = u.rotate_root_signed(&account, &m.root, &new, &m.device)?;
    u.send_signed(&step)?;
    println!("{}'s recovery key replaced at the users service", m.name);
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [cmd] if cmd == "admin-key" => {
            println!("{}", admin_public()?);
            Ok(())
        }
        [cmd, listen, dash] if cmd == "serve" && dash == "-" => {
            use std::io::{BufRead, Read};
            let mut lines = std::io::BufReader::new(std::io::stdin().lock().take(1 << 16)).lines().map_while(Result::ok).filter(|l| !l.trim().is_empty());
            let names = lines.next().ok_or("stdin: the names seed first")?;
            let members = lines.map(|m| member(m.trim())).collect::<Result<Vec<_>, _>>()?;
            serve(listen, &names, &members)
        }
        [cmd, listen, dash] if cmd == "invite" && dash == "-" => {
            use std::io::{BufRead, Read};
            let mut line = String::new();
            std::io::stdin().lock().take(4096).read_line(&mut line).map_err(|e| e.to_string())?;
            serve_invite(listen, &line)
        }
        [cmd, url, admin, target] if cmd == "remove" => {
            let secret_member = |m: &str| -> Result<Member, String> {
                let (name, s) = m.split_once('=').ok_or("<name>=@<file>")?;
                member_with(name, secret_seed(s)?)
            };
            if admin.ends_with("=-") && target.ends_with("=-") {
                return Err("only one seed comes from stdin".into());
            }
            remove(url, &secret_member(admin)?, &secret_member(target)?)
        }
        [cmd, url, m, new] if cmd == "rotate" => {
            let (name, s) = m.split_once('=').ok_or("<member>=@<file>")?;
            if s == "-" && new == "-" {
                return Err("only one seed comes from stdin".into());
            }
            rotate(url, &member_with(name, secret_seed(s)?)?, secret_seed(new)?)
        }
        _ => Err("usage: commonty-users-local admin-key | serve <listen> - | invite <listen> - | remove <url> <admin>=@<file> <member>=@<file> | rotate <url> <member>=@<file> -".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-users-local: {e}");
            ExitCode::FAILURE
        }
    }
}
