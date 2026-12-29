//! Runs one site's server: systemd starts it for each connection to a place's
//! socket, that connection its standard input (docs/design/sites.md, A site with
//! a server).

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::fd::AsFd;
    let file = std::env::args().nth(1).ok_or("commonty-site-server <config.json>")?;
    let config: commonty_sites_box::vm::Config = serde_json::from_slice(&std::fs::read(file)?)?;
    // SAFETY: sets this process's own mask, and cannot fail
    unsafe { libc::umask(0o027) };
    let asked = std::os::unix::net::UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    asked.set_nonblocking(true)?;
    Ok(commonty_sites_box::vm::run(&config, tokio::net::UnixStream::from_std(asked)?).await?)
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("a box is Linux");
}
