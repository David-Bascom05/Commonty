//! Commonty git on a device (docs/design/git.md): `git-remote-commonty`,
//! which lets stock git clone, fetch and push `commonty://owner/repo`, the
//! signed records a repository is made of, `git-lfs-commonty`, stock
//! git-lfs's transfer agent for the large files, and the app's side of both
//! (`serve`): the commands hold no key and reach the Commonty app
//! (docs/design/agent.md).

mod about;
pub mod actions;
pub mod app;
pub mod area;
pub mod caches;
pub mod changes;
pub mod checks;
pub mod collabapp;
pub mod ci;
pub mod device;
pub mod early;
pub mod front;
mod whole;
pub mod dispatch;
pub mod pulls;
pub mod queue;
pub mod gitcli;
pub mod gixops;
pub mod images;
pub mod helper;
pub mod later;
pub mod left_out;
pub mod lfs;
pub mod manual;
pub mod mirrors;
pub mod order;
pub mod notify;
pub mod packages;
pub mod protect;
pub mod record;
pub mod releases;
pub mod rulesets;
pub mod records;
pub mod repo;
pub mod runs;
pub mod secrets;
pub mod environments;
pub mod signed;
pub mod schedules;
pub mod serve;
pub mod talk;

pub mod stars;
pub mod storage;
pub mod shared;

// Where this process may reach over HTTP: anywhere, or after `local_only`
// (the UI walk) only this machine, so a test never asks a real service
static LOCAL_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn local_only() {
    LOCAL_ONLY.store(true, std::sync::atomic::Ordering::SeqCst);
}

// `url` refused unless this process may reach its host
pub(crate) fn may_reach(url: &str) -> Result<(), String> {
    let host = host_of(url);
    if !LOCAL_ONLY.load(std::sync::atomic::Ordering::SeqCst) || matches!(host, "localhost" | "127.0.0.1" | "::1") {
        Ok(())
    } else {
        Err(format!("{host}: only this machine is reached here"))
    }
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_host_of_an_address() {
        assert_eq!(super::host_of("https://git.commonty.org/api/v1/repos"), "git.commonty.org");
        assert_eq!(super::host_of("http://127.0.0.1:8080/x"), "127.0.0.1");
        assert_eq!(super::host_of("http://[::1]:9/x"), "::1");
        assert_eq!(super::host_of("http://a@localhost.evil.com/x"), "localhost.evil.com");
        assert_eq!(super::host_of("http://localhost@evil.com/x"), "evil.com");
    }
}
