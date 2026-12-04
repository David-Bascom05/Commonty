//! Accounts from the admin's machine (docs/design/accounts.md): the fleet
//! owner's account, made once with the admin key fleet.json trusts, and
//! invites. Everything shown is read from the users Worker's log and checked
//! here, never taken on the Worker's word.
use super::unlock::piped;
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::users::hex32;
use commonty_accounts::Users;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_core::signin::{self, Change, Step, Way, DEVICE};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::VerifyingKey;
use serde::Deserialize;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const DEFAULT_URL: &str = "https://users.commonty.org";

#[derive(clap::Subcommand)]
pub enum Account {
    /// Make the fleet owner's account: the first one, signed with the admin
    /// key. The owner's storage key becomes the account's, so what it stores
    /// stays its own. Refused once an owner exists
    CreateOwner(CreateOwner),
    /// Invite someone: a code for them, emailed when the mail side is there
    Invite(Invite),
    /// Every account, its ways in, and the open invites, from the checked log
    List(Admin),
}

#[derive(clap::Args, Clone)]
pub struct Admin {
    /// The admin's SSH key: a key file, or the public half of one an agent
    /// (the TPM's) holds; one of fleet.json's adminKeys
    #[arg(long)]
    pub key: Option<PathBuf>,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
    /// The users service
    #[arg(long, default_value = DEFAULT_URL)]
    pub url: String,
    /// The fleet owner's account key (64 hex digits): their storage owner key,
    /// as the users Worker's FLEET_OWNER. Asked of the Worker and checked
    /// against the device code when not given
    #[arg(long)]
    pub owner: Option<String>,
}

#[derive(clap::Args)]
pub struct CreateOwner {
    /// The owner's username
    #[arg(long)]
    name: String,
    /// The owner's storage owner key (`commonty-storage fleet owner`)
    #[arg(long)]
    storage_key: String,
    /// The code the owner's app shows under "This device" (its key and its
    /// signature): the account's first way in
    #[arg(long)]
    device: String,
    /// The owner's own outside address, for sign-in notices
    #[arg(long)]
    email: Option<String>,
    #[command(flatten)]
    admin: Admin,
}

#[derive(clap::Args)]
pub struct Invite {
    /// Where the invite email goes
    #[arg(long)]
    email: Option<String>,
    #[command(flatten)]
    admin: Admin,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    admin_keys: Vec<String>,
}

fn admin_keys(repo: &Path) -> Result<Vec<String>> {
    let text =
        fs::read_to_string(repo.join(FLEET).join("fleet.json")).context("reading fleet.json")?;
    Ok(serde_json::from_str::<Fleet>(&text)
        .context("fleet.json")?
        .admin_keys)
}

pub fn run(command: &Account) -> Result<()> {
    match command {
        Account::CreateOwner(args) => create_owner(args),
        Account::Invite(args) => invite(args),
        Account::List(args) => list(args),
    }
}

fn users(a: &Admin, owner: Option<[u8; 32]>) -> Result<Users> {
    let admins = admin_keys(&a.repo)?;
    let owner = match (owner, &a.owner) {
        (Some(o), _) => o,
        (None, Some(o)) => hex32(o).map_err(anyhow::Error::msg)?,
        // the Worker's word, then held to by every check of its log
        (None, None) => commonty_accounts::users::served_owner(
            &commonty_accounts::transport::Http::new(&a.url),
        )
        .map_err(anyhow::Error::msg)?,
    };
    let u = Users::http(&a.url, owner, admins);
    u.info().map_err(anyhow::Error::msg)?;
    Ok(u)
}

/// `ssh-keygen -Y sign` over exactly these bytes, for the users namespace
fn ssh_sign(key: &Path, message: &[u8]) -> Result<String> {
    let mut sign = Command::new("ssh-keygen");
    sign.args(["-Y", "sign", "-q", "-n", SSH_NAMESPACE, "-f"]).arg(key);
    piped(sign, message).context("signing with the admin key")
}

/// The device code an app shows: its way key and its signature of
/// way_bytes for the account, hex, joined by a colon
pub fn parse_device(code: &str) -> Result<([u8; 32], String)> {
    let (k, sig) = code
        .trim()
        .split_once(':')
        .context("a device code is <key>:<signature>")?;
    let key = hex32(k).map_err(anyhow::Error::msg)?;
    if sig.len() != 128 || hex::decode(sig).is_err() {
        bail!("the device code's signature is not 64 bytes of hex");
    }
    Ok((key, sig.to_string()))
}

fn key_path(a: &Admin) -> Result<&Path> {
    a.key
        .as_deref()
        .context("give --key: the admin's SSH key (or its public half, held by an agent)")
}

fn create_owner(args: &CreateOwner) -> Result<()> {
    let owner = hex32(&args.storage_key).map_err(anyhow::Error::msg)?;
    VerifyingKey::from_bytes(&owner).context("the storage key is not a key")?;
    let name = Name::new(args.name.as_bytes())
        .context("a username is 2 to 39 lowercase letters, numbers and single hyphens, not a reserved word")?;
    let (device, proof) = parse_device(&args.device)?;
    let u = users(&args.admin, Some(owner))?;
    let key = key_path(&args.admin)?;
    let st = u.state().map_err(anyhow::Error::msg)?;
    if !st.names.accounts.is_empty() {
        bail!("the fleet already has accounts: the owner's is made once");
    }
    let claim = Act::Names(Entry {
        signer: owner,
        seq: Users::next_names_seq(&st, &owner),
        action: Action::Claim(name),
        at: 0,
    });
    let w = Way {
        key: device,
        kind: DEVICE,
    };
    let register = Act::SignIn(Step {
        account: owner,
        by: owner,
        seq: 1,
        change: Change::Register(owner, w),
        proven: true,
    });
    let claim = u.admin_signed(&claim, ssh_sign(key, &u.admin_bytes(&claim))?);
    let mut register = u.admin_signed(&register, ssh_sign(key, &u.admin_bytes(&register))?);
    register.proof = Some(proof);
    let extra = match &args.email {
        Some(e) => json!({ "email": e }),
        None => json!({}),
    };
    u.submit(vec![claim, register], extra)
        .map_err(anyhow::Error::msg)?;
    let st = u.state().map_err(anyhow::Error::msg)?;
    println!(
        "{} is the fleet owner's account, with one device and the recovery key.",
        st.username(&owner).unwrap_or_default()
    );
    println!("Add a second device or a security key in the app: until then it keeps reminding.");
    Ok(())
}

fn invite(args: &Invite) -> Result<()> {
    let u = users(&args.admin, None)?;
    let key = key_path(&args.admin)?;
    let st = u.state().map_err(anyhow::Error::msg)?;
    let owner = u.owner();
    let secret = new_secret().map_err(anyhow::Error::msg)?;
    let code = invite_code(&secret);
    let invitee = commonty_accounts::Speaker::public(&invite_key(&secret));
    let act = Act::Names(Entry {
        signer: owner,
        seq: Users::next_names_seq(&st, &owner),
        action: Action::Invite(invitee),
        at: 0,
    });
    let signed = u.admin_signed(&act, ssh_sign(key, &u.admin_bytes(&act))?);
    let mut extra = json!({});
    if let Some(e) = &args.email {
        // the email side sends the code; without it, nothing is sent
        extra = json!({ "email": e, "code": code });
    }
    u.submit(vec![signed], extra).map_err(anyhow::Error::msg)?;
    println!("Invite code: {code}");
    if args.email.is_some() {
        println!("It is queued for the invite email. It holds a name for 30 minutes at a time until used.");
    } else {
        println!("Give it to them: the app asks for it when they join.");
    }
    Ok(())
}

fn list(args: &Admin) -> Result<()> {
    let u = users(args, None)?;
    let st = u.state().map_err(anyhow::Error::msg)?;
    print!("{}", table(&st));
    Ok(())
}

pub fn table(st: &commonty_accounts_worker::service::State) -> String {
    let mut out = String::new();
    for a in &st.names.accounts {
        let name = String::from_utf8_lossy(a.name.bytes());
        let mut line = name.to_string();
        if a.admin {
            line.push_str("  admin");
        }
        match signin::find(&st.signin, &a.key) {
            Some(i) => {
                let ways = &st.signin.accounts[i].ways;
                let n = signin::ways_in(&st.signin, &a.key);
                line.push_str(&format!("  {} ways in + recovery key", ways.len()));
                if n < 2 {
                    line.push_str("  (reminded: one device)");
                }
            }
            None => line.push_str("  not signed in yet"),
        }
        if !a.old.is_empty() {
            let old: Vec<String> = a
                .old
                .iter()
                .map(|n| String::from_utf8_lossy(n.bytes()).into_owned())
                .collect();
            line.push_str(&format!("  was {}", old.join(", ")));
        }
        out.push_str(&line);
        out.push('\n');
    }
    let open = st
        .names
        .invited
        .iter()
        .filter(|k| commonty_accounts_core::log::account_of(&st.names.accounts, k).is_none())
        .count();
    out.push_str(&format!("{open} open invites\n"));
    out
}
