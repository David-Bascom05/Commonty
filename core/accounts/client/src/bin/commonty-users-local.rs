//! The users Worker's logic on an ordinary machine with a made-up fleet, for
//! tests across machines (tests/storage): no Cloudflare, test keys only.
//!
//!   commonty-users-local admin-key
//!       the test admin's SSH key, which signs the first invite
//!   commonty-users-local serve <listen> <names seed hex> <name>=<root seed hex>...
//!       the first member joins by the first invite and owns the fleet; each
//!       later one is invited by it and joins; then the log is served
//!   commonty-users-local remove <url> <admin>=<root seed> <member>=<root seed>
//!       the admin (the first member) removes the member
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
    hex::decode_to_slice(hexed.trim(), &mut k).map_err(|_| format!("{hexed} is not a 64-digit seed"))?;
    Ok(k)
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
    let (name, s) = arg.split_once('=').ok_or(format!("{arg}: <name>=<root seed hex>"))?;
    let root = seed(s)?;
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

fn serve(listen: &str, names: &str, members: &[Member]) -> Result<(), String> {
    let admin_key = admin_public()?;
    let mut service = Service::new(FLEET, vec![admin_key.clone()]);
    let names = SigningKey::from_bytes(&seed(names)?);
    service.set_mail(Some(MailSide {
        names: names.clone(),
        users: derived(&[0; 32], "users"),
        link_origin: "https://commonty.org".into(),
    }));
    let local = Local::new(service);
    *local.now.lock().unwrap_or_else(|e| e.into_inner()) = now();
    let u = Users::new(Box::new(local.clone()), FLEET, vec![admin_key]);
    let (first, rest) = members.split_first().ok_or("name one member at least")?;
    // the first invite, by the admin key
    let st = u.state()?;
    let act = Act::Names(Entry {
        signer: FLEET,
        seq: Users::next_names_seq(&st, &FLEET),
        action: Action::Invite(first.invite.verifying_key().to_bytes()),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act))
        .and_then(|s| s.to_pem(ssh_key::LineEnding::LF))
        .map_err(|e| e.to_string())?;
    u.submit(vec![u.admin_signed(&act, sig)], json!({}))?;
    u.hold(&first.invite, &first.name)?;
    let owner = u.sign_up(&first.invite, &first.name, &first.root, &first.device, None)?;
    for m in rest {
        u.invite(&owner, &first.device, &m.invite.verifying_key().to_bytes(), None, None)?;
        u.hold(&m.invite, &m.name)?;
        u.sign_up(&m.invite, &m.name, &m.root, &m.device, None)?;
    }
    let addr = serve_at(listen, local.service.clone()).map_err(|e| e.to_string())?;
    println!(
        "serving the users log on {addr}: fleet {}, names key {}, {} member(s)",
        hex::encode(FLEET),
        hex::encode(names.verifying_key().to_bytes()),
        members.len()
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

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [cmd] if cmd == "admin-key" => {
            println!("{}", admin_public()?);
            Ok(())
        }
        [cmd, listen, names, members @ ..] if cmd == "serve" => {
            let members = members.iter().map(|m| member(m)).collect::<Result<Vec<_>, _>>()?;
            serve(listen, names, &members)
        }
        [cmd, url, admin, target] if cmd == "remove" => remove(url, &member(admin)?, &member(target)?),
        _ => Err("usage: commonty-users-local admin-key | serve <listen> <names seed> <name>=<root seed>... | remove <url> <admin>=<root seed> <member>=<root seed>".into()),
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
