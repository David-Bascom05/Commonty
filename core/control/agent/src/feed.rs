//! The storage box's live change feed (docs/design/feed.md, Between boxes):
//! the agent tells it of a CI job's new state and of an owner event, one
//! name a datagram on its local socket, as the mail box does. Nothing waits
//! on it; a datagram not taken is lost and the devices' hourly resync covers
//! it. A wrong name only makes followers look: they read from storage.
use std::path::Path;

/// where the storage box listens (commonty_feed::local::SOCKET)
pub const SOCKET: &str = "/run/commonty-feed/sock";

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A job's state in its space: `o/<space>/ci/<job>/<state>` (the state in
/// the name, so running and then failed within a second are two signals)
pub fn ci_name(space: &str, job: &str, state: &str) -> Option<String> {
    (hex64(space) && word(job) && word(state)).then(|| format!("o/{space}/ci/{job}/{state}"))
}

/// An owner event in the owner's space: `o/<space>/notice/<what>-<at>`
pub fn notice_name(space: &str, what: &str, at: u64) -> Option<String> {
    (hex64(space) && word(what)).then(|| format!("o/{space}/notice/{what}-{at}"))
}

/// Tells the storage box listening on `socket` that `name` changed
#[cfg(unix)]
pub fn tell(socket: &Path, name: &str) {
    if let Ok(s) = std::os::unix::net::UnixDatagram::unbound() {
        let _ = s.set_nonblocking(true);
        let _ = s.send_to(name.as_bytes(), socket);
    }
}

#[cfg(not(unix))]
pub fn tell(_: &Path, _: &str) {}

/// Where the storage box writes the node key the private networks route
/// this box by (commonty_network::NODE_FILE)
pub const NODE: &str = "/run/commonty-network/node";

/// The storage box's node key, if it wrote one
pub fn node_key(file: &Path) -> Option<String> {
    let s = std::fs::read_to_string(file).ok()?;
    let s = s.trim();
    hex64(s).then(|| s.to_string())
}

/// The controller's signed placements as the feed carries them: each one
/// record (commonty_network::kept::Rec::Placement), checked by the box's
/// keeper whoever hands it over
pub fn placement_records(answer: &commonty_control_worker::network::Answer) -> Vec<Vec<u8>> {
    answer
        .placements
        .iter()
        .map(|s| serde_json::json!({ "k": "placement", "placement": s.placement, "signature": s.signature }).to_string().into_bytes())
        .collect()
}

/// Hands the storage box signed records, one a datagram; never waits
#[cfg(unix)]
pub fn tell_records(socket: &Path, recs: &[Vec<u8>]) {
    if let Ok(s) = std::os::unix::net::UnixDatagram::unbound() {
        let _ = s.set_nonblocking(true);
        for r in recs {
            let _ = s.send_to(r, socket);
        }
    }
}

#[cfg(not(unix))]
pub fn tell_records(_: &Path, _: &[Vec<u8>]) {}

/// The owner's storage space as this box learns it: from the private jobs
/// its owner sends it (a notice names the space its objects are in), kept
/// beside the journal with the owner key it came under. The controller
/// never says whose a box is, so an owner event reaches the owner's devices
/// once the owner has sent this box a job.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OwnerSpace {
    pub owner: String,
    pub space: String,
}

pub fn owner_space(file: &Path, owner: Option<&str>) -> Option<String> {
    let kept: OwnerSpace = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    (Some(kept.owner.as_str()) == owner && hex64(&kept.space)).then_some(kept.space)
}

pub fn keep_owner_space(file: &Path, owner: &str, space: &str) -> Result<(), String> {
    if !hex64(space) {
        return Err("space encoding".into());
    }
    let next = OwnerSpace { owner: owner.into(), space: space.into() };
    let kept: Option<OwnerSpace> = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if kept.as_ref() == Some(&next) {
        return Ok(());
    }
    crate::save_value(file, &next)
}

/// What the owner's devices are told changed about this box: joined to the
/// owner and active, joined but paused or retired, or gone from the fleet
pub fn owner_state(joined: bool, active: bool) -> &'static str {
    match (joined, active) {
        (true, true) => "box-active",
        (true, false) => "box-paused",
        _ => "box-left",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_feeds_and_nothing_else() {
        let s = "ab".repeat(32);
        assert_eq!(ci_name(&s, "0f12", "running").unwrap(), format!("o/{s}/ci/0f12/running"));
        assert_eq!(notice_name(&s, "box-paused", 7).unwrap(), format!("o/{s}/notice/box-paused-7"));
        assert!(ci_name("AB", "j", "running").is_none());
        assert!(ci_name(&s, "../x", "running").is_none());
        assert!(notice_name(&s, "a/b", 1).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_told_name_reaches_the_socket_and_none_waits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sock");
        // no one listening: nothing fails, nothing waits
        tell(&path, "o/x/ci/j/running");
        let listener = std::os::unix::net::UnixDatagram::bind(&path).unwrap();
        listener.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        let name = ci_name(&"cd".repeat(32), "j1", "failed").unwrap();
        tell(&path, &name);
        let mut buf = [0u8; 256];
        let n = listener.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], name.as_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn placements_reach_the_socket_as_records() {
        use commonty_control_worker::network::{Answer, Signed};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sock");
        let listener = std::os::unix::net::UnixDatagram::bind(&path).unwrap();
        listener.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        let a = Answer { placements: vec![Signed { placement: "{\"owner\":\"x\"}".into(), signature: "ab".into() }] };
        tell_records(&path, &placement_records(&a));
        let mut buf = [0u8; 512];
        let n = listener.recv(&mut buf).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!(v, serde_json::json!({ "k": "placement", "placement": "{\"owner\":\"x\"}", "signature": "ab" }));
        let node = dir.path().join("node");
        assert_eq!(node_key(&node), None);
        std::fs::write(&node, format!("{}\n", "ab".repeat(32))).unwrap();
        assert_eq!(node_key(&node), Some("ab".repeat(32)));
        std::fs::write(&node, "AB").unwrap();
        assert_eq!(node_key(&node), None);
    }

    #[test]
    fn the_owners_space_stands_only_under_the_owner_it_came_with() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("owner-space.json");
        let s = "ef".repeat(32);
        assert_eq!(owner_space(&file, Some("k1")), None);
        keep_owner_space(&file, "k1", &s).unwrap();
        assert_eq!(owner_space(&file, Some("k1")), Some(s.clone()));
        assert_eq!(owner_space(&file, Some("k2")), None, "a new owner is not told the old one's");
        assert_eq!(owner_space(&file, None), None);
        assert!(keep_owner_space(&file, "k1", "not hex").is_err());
    }
}
