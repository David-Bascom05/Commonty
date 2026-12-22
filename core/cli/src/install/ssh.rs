use anyhow::{bail, Context, Result};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(clap::Args, Clone)]
pub struct Target {
    /// user@address of the machine booted from the installer
    pub host: String,
    /// The private key to log in with
    #[arg(short = 'i', long)]
    pub identity: Option<String>,
    /// The machine's host key fingerprint, as its screen shows it (SHA256:...)
    #[arg(long)]
    pub fingerprint: String,
    /// Where to keep the host key once it matched the fingerprint
    #[arg(long, default_value = ".commonty-known-hosts")]
    pub known_hosts: String,
}

impl Target {
    pub fn address(&self) -> &str {
        self.host.rsplit('@').next().unwrap_or(&self.host)
    }

    /// Pin the machine's host key, only if it is the one on its screen. Every
    /// connection after this insists on it.
    pub fn pin(&self) -> Result<()> {
        let scan = Command::new("ssh-keyscan")
            .args(["-t", "ed25519", self.address()])
            .stderr(Stdio::null())
            .output()
            .context("running ssh-keyscan")?;
        let line = String::from_utf8(scan.stdout)?;
        if line.trim().is_empty() {
            bail!("{} does not answer SSH", self.address());
        }
        let mut print = Command::new("ssh-keygen")
            .args(["-l", "-f", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("running ssh-keygen")?;
        print
            .stdin
            .take()
            .context("no stdin")?
            .write_all(line.as_bytes())?;
        let found = String::from_utf8(print.wait_with_output()?.stdout)?;
        let found = found.split_whitespace().nth(1).context("no fingerprint")?;
        if found != self.fingerprint {
            bail!(
                "{} answers with {found}, not {}: this is not that machine",
                self.address(),
                self.fingerprint
            );
        }
        std::fs::write(&self.known_hosts, line)?;
        Ok(())
    }

    pub fn options(&self) -> Vec<String> {
        // absolute: nixos-anywhere runs ssh from somewhere else
        let known = std::path::absolute(&self.known_hosts)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| self.known_hosts.clone());
        let mut options = vec![
            format!("UserKnownHostsFile={known}"),
            "StrictHostKeyChecking=yes".into(),
            "BatchMode=yes".into(),
            // a box that restarts mid-session (as install asks it to) sends
            // nothing more: without these the session waited for it forever
            // (TCP connect and the SSH handshake, then the session itself)
            "ConnectTimeout=15".into(),
            "ServerAliveInterval=5".into(),
            "ServerAliveCountMax=6".into(),
        ];
        if let Some(identity) = &self.identity {
            options.push(format!("IdentityFile={identity}"));
        }
        options
    }

    /// Run a script on the machine and give back what it printed
    pub fn script(&self, script: &str) -> Result<String> {
        let mut command = Command::new("ssh");
        for option in self.options() {
            command.arg("-o").arg(option);
        }
        let mut child = command
            .args([&self.host, "bash", "-s"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("running ssh")?;
        child
            .stdin
            .take()
            .context("no stdin")?
            .write_all(script.as_bytes())?;
        let output = child.wait_with_output()?;
        if !output.status.success() {
            bail!("the script on {} failed ({})", self.host, output.status);
        }
        Ok(String::from_utf8(output.stdout)?)
    }
}
