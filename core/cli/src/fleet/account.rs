//! Accounts from the admin's machine (docs/design/accounts.md): the fleet's
//! first invite, signed with the admin key fleet.json trusts, and the list of
//! accounts. Everything shown is read from the users Worker's log and checked
//! here, never taken on the Worker's word.
use super::unlock::piped;
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::users::hex32;
use commonty_accounts::Users;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_core::signin;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use serde::Deserialize;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const DEFAULT_URL: &str = "https://users.commonty.org";

#[derive(clap::Subcommand)]
pub enum Account {
    /// The fleet's first invite, signed with the admin key while the fleet
    /// has no account: a code for the first person, who joins with it in the
    /// app like anyone and owns the fleet. A new one replaces the last; once
    /// they join, the admin key invites no one
    FirstInvite(Admin),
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
    /// The fleet's key (64 hex digits), as the users Worker's FLEET_OWNER:
    /// no one's account, named in every signature. fleet.json's usersOwner
    /// when not given; never taken from the Worker
    #[arg(long)]
    pub owner: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    admin_keys: Vec<String>,
    #[serde(default)]
    users_owner: Option<String>,
}

fn fleet(repo: &Path) -> Result<Fleet> {
    let text =
        fs::read_to_string(repo.join(FLEET).join("fleet.json")).context("reading fleet.json")?;
    serde_json::from_str::<Fleet>(&text).context("fleet.json")
}

pub fn run(command: &Account) -> Result<()> {
    match command {
        Account::FirstInvite(args) => first_invite(args),
        Account::List(args) => list(args),
    }
}

// The fleet's key from what the admin holds (the argument, fleet.json),
// never from the Worker: a Worker naming another is refused.
fn users(a: &Admin) -> Result<Users> {
    commonty_accounts::transport::safe_url(&a.url).map_err(anyhow::Error::msg)?;
    let f = fleet(&a.repo)?;
    let owner = match (&a.owner, &f.users_owner) {
        (Some(o), _) | (None, Some(o)) => hex32(o).map_err(anyhow::Error::msg)?,
        (None, None) => bail!("fleet.json has no usersOwner: give --owner (the users Worker's FLEET_OWNER)"),
    };
    if let Some(pinned) = &f.users_owner {
        if hex32(pinned).map_err(anyhow::Error::msg)? != owner {
            bail!("that is not the fleet key fleet.json names");
        }
    }
    let u = Users::http(&a.url, owner, f.admin_keys);
    u.info().map_err(anyhow::Error::msg)?;
    Ok(u)
}

/// `ssh-keygen -Y sign` over exactly these bytes, for the users namespace
fn ssh_sign(key: &Path, message: &[u8]) -> Result<String> {
    let mut sign = Command::new("ssh-keygen");
    sign.args(["-Y", "sign", "-q", "-n", SSH_NAMESPACE, "-f"]).arg(key);
    piped(sign, message).context("signing with the admin key")
}

fn first_invite(args: &Admin) -> Result<()> {
    let u = users(args)?;
    let key = args
        .key
        .as_deref()
        .context("give --key: the admin's SSH key (or its public half, held by an agent)")?;
    let st = u.state().map_err(anyhow::Error::msg)?;
    if !st.names.accounts.is_empty() {
        bail!("the fleet already has accounts: its first account invites from now on");
    }
    let fleet_key = u.owner();
    let secret = new_secret().map_err(anyhow::Error::msg)?;
    let code = invite_code(&secret);
    let invitee = commonty_accounts::Speaker::public(&invite_key(&secret));
    let act = Act::Names(Entry {
        signer: fleet_key,
        seq: Users::next_names_seq(&st, &fleet_key),
        action: Action::Invite(invitee),
        at: 0,
    });
    let signed = u.admin_signed(&act, ssh_sign(key, &u.admin_bytes(&act))?);
    u.submit(vec![signed], json!({})).map_err(anyhow::Error::msg)?;
    // the fleet's key, kept in the fleet's own file: the app is built with it
    // and every later command checks the Worker against it
    let path = args.repo.join(FLEET).join("fleet.json");
    let before = fs::read_to_string(&path).context("reading fleet.json")?;
    let mut text = super::storage::set_field(&before, "usersOwner", &hex::encode(fleet_key))?;
    if args.url != DEFAULT_URL {
        text = super::storage::set_field(&text, "usersUrl", &args.url)?;
    }
    let pinned = text != before;
    if pinned {
        fs::write(&path, text).context("writing fleet.json")?;
    }
    println!("Invite code: {code}");
    println!("Give it to the first person: they join with it in the app and own the fleet.");
    println!("It replaces any earlier first invite; once they join, the admin key invites no one.");
    if pinned {
        println!("fleet.json now names the fleet's key (usersOwner): commit it, and build the app with it.");
    }
    Ok(())
}

fn list(args: &Admin) -> Result<()> {
    let u = users(args)?;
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
        if commonty_accounts_core::log::is_removed(&st.names, &a.key) {
            out.push_str(&format!("{line}  removed\n"));
            continue;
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
