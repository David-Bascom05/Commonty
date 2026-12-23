//! The way in from outside the house: a Cloudflare tunnel per box carrying SSH,
//! behind an Access login (os/base/access/tunnel.nix). Everything here is made
//! again or left as it is when run twice
use super::secrets;
use crate::install::{check_name, Scratch};
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How long a login lasts on one device
const SESSION: &str = "720h";

#[derive(clap::Subcommand)]
pub enum Tunnel {
    /// Make a box's tunnel, its address, its login, and its token in its secrets
    Add(Add),
}

#[derive(clap::Args)]
pub struct Add {
    /// The box's name
    name: String,
    /// The Cloudflare account's id
    #[arg(long)]
    account: String,
    /// A file holding an API token that may edit tunnels, Access and the domain's DNS
    #[arg(long)]
    token_file: PathBuf,
    /// Who may log in: kept by Cloudflare, not in the repository
    #[arg(long)]
    email: String,
    /// An age key that opens the box's secrets file, where it has one already
    #[arg(long)]
    secrets_key: Option<PathBuf>,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
}

#[derive(clap::Args)]
pub struct Ssh {
    /// The box's name
    name: String,
    /// The admin's key
    #[arg(short = 'i', long)]
    identity: Option<PathBuf>,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// A command to run there, instead of a shell
    #[arg(last = true)]
    command: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    ssh_domain: Option<String>,
}

pub fn host(repo: &Path, name: &str) -> Result<String> {
    check_name(name)?;
    let text =
        fs::read_to_string(repo.join(FLEET).join("fleet.json")).context("reading fleet.json")?;
    let fleet: Fleet = serde_json::from_str(&text).context("fleet.json")?;
    let domain = fleet
        .ssh_domain
        .context("fleet.json names no sshDomain to reach boxes at")?;
    check_domain(&domain)?;
    Ok(format!("ssh-{name}.{domain}"))
}

/// A name ssh hands on to a shell, and Cloudflare's API to a URL: nothing in
/// it but a domain name's letters
fn check_domain(domain: &str) -> Result<()> {
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if domain.split('.').count() < 2 || !domain.split('.').all(label) {
        bail!("sshDomain {domain:?} is not a domain name");
    }
    Ok(())
}

pub fn run(command: &Tunnel) -> Result<()> {
    match command {
        Tunnel::Add(args) => add(args),
    }
}

/// Cloudflare's API, the token handed to curl in a file only this user reads
pub(super) struct Api {
    config: PathBuf,
    _work: Scratch,
}

impl Api {
    pub(super) fn new(token_file: &Path) -> Result<Self> {
        let work = Scratch::new()?;
        let token = fs::read_to_string(token_file).context("reading the token")?;
        let config = work.0.join("curl");
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&config)?
            .write_all(
                format!("header = \"Authorization: Bearer {}\"\n", token.trim()).as_bytes(),
            )?;
        Ok(Self {
            config,
            _work: work,
        })
    }

    pub(super) fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let answer = self.answer(method, path, body)?;
        if answer["success"] != json!(true) {
            bail!("Cloudflare refused {method} {path}: {}", answer["errors"]);
        }
        Ok(answer["result"].clone())
    }

    /// A multipart upload (a Worker's code): `forms` as curl's --form takes them
    pub(super) fn upload(&self, path: &str, forms: &[String]) -> Result<Value> {
        let mut curl = Command::new("curl");
        curl.args([
            "--silent",
            "--show-error",
            "--max-time",
            "120",
            "--request",
            "PUT",
        ])
        .arg("--config")
        .arg(&self.config);
        for form in forms {
            curl.arg("--form").arg(form);
        }
        let out = curl
            .arg(format!("https://api.cloudflare.com/client/v4/{path}"))
            .stdin(Stdio::null())
            .output()
            .context("running curl")?;
        let answer: Value = serde_json::from_slice(&out.stdout).context("Cloudflare's answer")?;
        if answer["success"] != json!(true) {
            bail!("Cloudflare refused the upload: {}", answer["errors"]);
        }
        Ok(answer["result"].clone())
    }

    /// Cloudflare's whole answer, refused or not
    pub(super) fn answer(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let mut curl = Command::new("curl");
        curl.args([
            "--silent",
            "--show-error",
            "--max-time",
            "60",
            "--request",
            method,
        ])
        .arg("--config")
        .arg(&self.config)
        .args(["--header", "content-type: application/json"]);
        if body.is_some() {
            curl.args(["--data-binary", "@-"]);
        }
        let mut child = curl
            .arg(format!("https://api.cloudflare.com/client/v4/{path}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("running curl")?;
        let input = child.stdin.take().context("no stdin")?;
        if let Some(body) = body {
            let mut input = input;
            input.write_all(body.to_string().as_bytes())?;
        }
        let out = child.wait_with_output()?;
        serde_json::from_slice(&out.stdout).context("Cloudflare's answer")
    }
}

/// The record that points the name at the tunnel: made, or found already
/// right. Anything else at that name is never touched
fn record(found: &[Value], target: &str) -> Result<bool> {
    match found {
        [] => Ok(false),
        [one] if one["type"] == "CNAME" && one["content"] == target => Ok(true),
        _ => bail!("the name is in use for something else in DNS: nothing was changed there"),
    }
}

/// SSH at the box's SSH name, the box's front door for public sites (public
/// git, at git-<box>.<domain>: it serves them or forwards to a box holding a
/// copy, docs/design/addresses.md), which the control Worker reaches and
/// checks before it sends anyone there, and its relay
/// for the transport (relay-<box>.<domain>, docs/design/transport.md)
fn ingress(host: &str, git: &str, relay: &str) -> Value {
    json!({ "config": { "ingress": [
        { "hostname": host, "service": "ssh://localhost:22" },
        { "hostname": git, "service": "http://127.0.0.1:7495" },
        { "hostname": relay, "service": "http://127.0.0.1:7482" },
        { "service": "http_status:404" },
    ] } })
}

/// The box's relay for the transport (os/services/storage, transportRelay)
pub fn relay_origin(domain: &str, name: &str) -> String {
    format!("relay-{name}.{domain}")
}

/// The box's own origin for public git (os/services/git's port)
pub fn git_origin(domain: &str, name: &str) -> String {
    format!("git-{name}.{domain}")
}

fn login(name: &str, host: &str, email: &str) -> Value {
    json!({
        "name": format!("commonty-os-ssh-{name}"),
        "domain": host,
        "type": "self_hosted",
        "session_duration": SESSION,
        "app_launcher_visible": false,
        "policies": [{
            "name": "the admin",
            "decision": "allow",
            "include": [{ "email": { "email": email } }],
        }],
    })
}

fn add(args: &Add) -> Result<()> {
    let host = host(&args.repo, &args.name)?;
    if !args.email.contains('@') || args.email.chars().any(char::is_whitespace) {
        bail!("{} is not an email address", args.email);
    }
    let account = &args.account;
    if account.len() != 32 || !account.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("that is not an account id");
    }
    let api = Api::new(&args.token_file)?;
    let tunnels = format!("accounts/{account}/cfd_tunnel");
    let tunnel_name = format!("commonty-os-{}", args.name);

    let found = api.call(
        "GET",
        &format!("{tunnels}?name={tunnel_name}&is_deleted=false"),
        None,
    )?;
    let id = match found.as_array().and_then(|f| f.first()) {
        Some(t) => t["id"].as_str().context("a tunnel's id")?.to_string(),
        None => {
            let made = api.call(
                "POST",
                &tunnels,
                Some(json!({ "name": tunnel_name, "config_src": "cloudflare" })),
            )?;
            println!("made the tunnel {tunnel_name}");
            made["id"].as_str().context("a tunnel's id")?.to_string()
        }
    };
    let domain = host.split_once('.').context("a domain")?.1;
    let git = git_origin(domain, &args.name);
    let relay = relay_origin(domain, &args.name);
    api.call(
        "PUT",
        &format!("{tunnels}/{id}/configurations"),
        Some(ingress(&host, &git, &relay)),
    )?;

    let zones = api.call("GET", &format!("zones?name={domain}"), None)?;
    let zone = zones[0]["id"]
        .as_str()
        .with_context(|| format!("{domain} is not in this account"))?;
    let target = format!("{id}.cfargotunnel.com");
    for name in [&host, &git, &relay] {
        let records = api.call(
            "GET",
            &format!("zones/{zone}/dns_records?name={name}"),
            None,
        )?;
        if !record(records.as_array().context("records")?, &target)? {
            api.call(
                "POST",
                &format!("zones/{zone}/dns_records"),
                Some(json!({ "type": "CNAME", "name": name, "content": target, "proxied": true })),
            )?;
            println!("{name} now leads to it");
        }
    }

    let apps = api.call("GET", &format!("accounts/{account}/access/apps"), None)?;
    let app = apps
        .as_array()
        .context("apps")?
        .iter()
        .find(|a| a["domain"] == host.as_str())
        .and_then(|a| a["id"].as_str().map(String::from));
    let body = login(&args.name, &host, &args.email);
    match app {
        Some(app) => {
            api.call(
                "PUT",
                &format!("accounts/{account}/access/apps/{app}"),
                Some(body),
            )?;
        }
        None => {
            api.call(
                "POST",
                &format!("accounts/{account}/access/apps"),
                Some(body),
            )?;
            println!("{host} asks for a login, which lasts a month");
        }
    }

    let token = api.call("GET", &format!("{tunnels}/{id}/token"), None)?;
    let token = token.as_str().context("the tunnel's token")?;
    secrets::put(
        &args.repo,
        &args.name,
        "tunnel-token",
        token,
        args.secrets_key.as_deref(),
    )?;
    println!(
        "{}'s tunnel token is in fleet/secrets/{}.yaml: a release takes it there",
        args.name, args.name
    );
    Ok(())
}

pub fn ssh(args: &Ssh) -> Result<()> {
    let (mut ssh, work) = connect(&args.repo, &args.name, args.identity.as_deref(), None, &[])?;
    ssh.args(&args.command);
    let status = ssh.status().context("running ssh")?;
    drop(work);
    std::process::exit(status.code().unwrap_or(1));
}

/// ssh to the admin on a box: through its tunnel, or at `address` on the
/// house's network. It holds the box to its own key, as its install kept it,
/// where there is one; at an address there must be one. The command ends with
/// the destination, ready for what to run there; the scratch holds the key
/// while it runs
pub fn connect(
    repo: &Path,
    name: &str,
    identity: Option<&Path>,
    address: Option<&str>,
    options: &[&str],
) -> Result<(Command, Scratch)> {
    let mut ssh = Command::new("ssh");
    for option in options {
        ssh.args(["-o", option]);
    }
    let host = match address {
        Some(address) => {
            check_name(name)?;
            address
                .parse::<std::net::IpAddr>()
                .with_context(|| format!("{address} is not an IP address"))?;
            address.to_string()
        }
        None => {
            // ssh puts in the host itself, already checked
            ssh.args(["-o", "ProxyCommand=cloudflared access ssh --hostname %h"]);
            host(repo, name)?
        }
    };
    let work = Scratch::new()?;
    let kept = repo
        .join(FLEET)
        .join("boxes")
        .join(format!("{name}.hostkey"));
    match fs::read_to_string(&kept) {
        Ok(key) => {
            let known = work.0.join("known");
            fs::write(&known, format!("{host} {}", key.trim()))?;
            ssh.arg("-o")
                .arg(format!("UserKnownHostsFile={}", known.display()))
                .args(["-o", "StrictHostKeyChecking=yes"]);
        }
        Err(_) if address.is_some() => {
            bail!(
                "{} is missing: nothing to hold {address:?} to",
                kept.display()
            )
        }
        Err(_) => {}
    }
    if let Some(identity) = identity {
        ssh.arg("-i").arg(identity);
    }
    ssh.arg(format!("admin@{host}"));
    Ok((ssh, work))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_is_only_a_domain() {
        assert!(check_domain("commonty.org").is_ok());
        for bad in [
            "",
            "org",
            "a.$(id).org",
            "a b.org",
            "-a.org",
            "a..org",
            "a.org;x",
        ] {
            assert!(check_domain(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_its_own_record_is_kept_and_nothing_else_is_taken() {
        let target = "abc.cfargotunnel.com";
        assert!(!record(&[], target).unwrap());
        assert!(record(&[json!({ "type": "CNAME", "content": target })], target).unwrap());
        for other in [
            json!({ "type": "A", "content": "1.2.3.4" }),
            json!({ "type": "CNAME", "content": "elsewhere.example" }),
        ] {
            assert!(record(&[other], target).is_err());
        }
    }

    #[test]
    fn ssh_and_the_git_origin_go_through_and_only_the_admin_logs_in() {
        let git = git_origin("example.org", "one");
        assert_eq!(git, "git-one.example.org");
        let config = ingress("ssh-one.example.org", &git, &relay_origin("example.org", "one"));
        assert_eq!(
            config["config"]["ingress"][0]["service"],
            "ssh://localhost:22"
        );
        assert_eq!(config["config"]["ingress"][1]["hostname"], "git-one.example.org");
        assert_eq!(config["config"]["ingress"][1]["service"], "http://127.0.0.1:7495");
        assert_eq!(config["config"]["ingress"][2]["hostname"], "relay-one.example.org");
        assert_eq!(config["config"]["ingress"][2]["service"], "http://127.0.0.1:7482");
        assert_eq!(config["config"]["ingress"][3]["service"], "http_status:404");
        let app = login("one", "ssh-one.example.org", "me@example.org");
        assert_eq!(
            app["policies"][0]["include"][0]["email"]["email"],
            "me@example.org"
        );
        assert_eq!(app["session_duration"], SESSION);
    }
}
