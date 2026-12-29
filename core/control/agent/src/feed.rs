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

/// The owner's storage space as this box learns it: from the copy its
/// owner's device sealed to it at joining (`sealed_space`), else from the
/// private jobs its owner sends it (a notice names the space its objects are
/// in, for boxes that joined before the copy), kept beside the journal with
/// the owner key it came under. The controller never says whose a box is.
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

/// Where the storage service reads whose box this is
pub const OWNER_FILE: &str = "/run/commonty-control/owner.json";

/// The owner's space told to the storage service (commonty-storage-net's
/// home.rs), or taken back once the box has no owner: a file of the group
/// `socket` has, read by nobody else
#[cfg(unix)]
pub fn share_owner_space(out: &Path, socket: &Path, space: Option<&str>) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let Some(space) = space else {
        return match std::fs::remove_file(out) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let bytes = serde_json::to_vec(&serde_json::json!({ "space": space }))?;
    if commonty_storage::kept::read(out)?.as_deref() == Some(&bytes[..]) {
        return Ok(());
    }
    let group = std::fs::metadata(socket)?.gid();
    let tmp = out.with_extension("new");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(&bytes)?;
    std::os::unix::fs::fchown(&f, None, Some(group))?;
    f.set_permissions(std::fs::Permissions::from_mode(0o640))?;
    std::fs::rename(&tmp, out)
}

#[cfg(not(unix))]
pub fn share_owner_space(_: &Path, _: &Path, _: Option<&str>) -> std::io::Result<()> {
    Ok(())
}

/// Where the storage service reads whose devices this box's AI answers
/// (os/services/ai): the owner's space, while the box is in someone's fleet
pub const AI_OWNER: &str = "/run/commonty-ai-owner/space";

/// Says it, or that there is none; nothing on a box without AI (no folder)
pub fn say_owner(file: &Path, space: Option<&str>) -> Result<(), String> {
    if !file.parent().is_some_and(Path::is_dir) {
        return Ok(());
    }
    let Some(space) = space.filter(|s| hex64(s)) else {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    };
    let new = file.with_extension("new");
    std::fs::write(&new, space).map_err(|e| e.to_string())?;
    // for the folder's group, whatever the service's mask
    #[cfg(unix)]
    std::fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o640)).map_err(|e| e.to_string())?;
    std::fs::rename(&new, file).map_err(|e| e.to_string())
}

/// The owner's space from the copy its device sealed to this box at joining
/// (commonty_control_worker::boxowner), handed back by the controller with
/// the digest of the record the box joined under: taken only when it opens
/// with this box's key and checks against that digest, so a box knows its
/// owner's space from its first look, before any job
pub fn sealed_space(to_box: &str, digest: &str, fleet: &str, key: &ed25519_dalek::SigningKey) -> Result<String, String> {
    use base64::Engine;
    let sealed = base64::engine::general_purpose::STANDARD.decode(to_box).map_err(|_| "the owner's copy encoding")?;
    let plain = commonty_storage::keys::box_unseal(key, &sealed).map_err(|e| e.to_string())?;
    let copy: commonty_control_worker::boxowner::ToBox =
        serde_json::from_slice(&plain).map_err(|_| "the owner's copy does not read")?;
    copy.check(fleet, &hex::encode(key.verifying_key().to_bytes()), digest)
}

/// One owner look told: a change since the last look (`was`; none on a
/// fresh box, which was in no one's fleet) goes to the owner's devices as
/// `o/<space>/notice/<state>-<at>`, the space the one kept under `owner`.
/// Returns the name told
pub fn tell_owner_change(socket: &Path, space_file: &Path, was: Option<&str>, state: &str, owner: Option<&str>, at: u64) -> Option<String> {
    if was.unwrap_or("box-left") == state {
        return None;
    }
    let name = owner_space(space_file, owner).and_then(|s| notice_name(&s, state, at))?;
    tell(socket, &name);
    Some(name)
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

    #[cfg(unix)]
    #[test]
    fn the_storage_service_is_told_the_owner_and_told_when_there_is_none() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (out, sock) = (dir.path().join("owner.json"), dir.path().join("sock"));
        std::fs::write(&sock, "").unwrap();
        let s = "ab".repeat(32);
        share_owner_space(&out, &sock, Some(&s)).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(v["space"], s);
        assert_eq!(std::fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o640);
        share_owner_space(&out, &sock, None).unwrap();
        assert!(!out.exists());
        share_owner_space(&out, &sock, None).unwrap();
    }

    #[test]
    fn whose_the_box_is_is_said_and_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ai/space");
        say_owner(&file, Some(&"ab".repeat(32))).unwrap();
        assert!(!file.exists(), "a box without AI");
        std::fs::create_dir(dir.path().join("ai")).unwrap();
        say_owner(&file, Some(&"ab".repeat(32))).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "ab".repeat(32));
        say_owner(&file, None).unwrap();
        assert!(!file.exists());
        say_owner(&file, Some("not a space")).unwrap();
        assert!(!file.exists());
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

    #[cfg(unix)]
    #[test]
    fn a_fresh_box_tells_its_first_owner_event_to_the_space_sealed_to_it_with_no_job() {
        use base64::Engine;
        use commonty_control_worker::boxowner::{Record, ToBox};
        use commonty_storage::keys::{box_seal_public, seal_to};
        use ed25519_dalek::{Signer, SigningKey};
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("sock");
        let listener = std::os::unix::net::UnixDatagram::bind(&sock).unwrap();
        listener.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        let (fleet, account) = ([1; 32], [4; 32]);
        let the_box = SigningKey::from_bytes(&[2; 32]);
        let device = SigningKey::from_bytes(&[3; 32]);
        let space = "5a".repeat(32);
        let bk = the_box.verifying_key().to_bytes();
        let dk = device.verifying_key().to_bytes();
        // what the owner's app makes at joining: the record the admins get,
        // and its space, sealed to the box
        let sig = device.sign(&Record::bytes(&fleet, &bk, &account, &dk, 7)).to_bytes();
        let record = Record::from_signature(&fleet, &bk, &account, dk, 7, sig);
        let digest = commonty_control_worker::fleet::record_digest(&record).unwrap();
        let seal = |c: &ToBox| {
            let plain = serde_json::to_vec(c).unwrap();
            base64::engine::general_purpose::STANDARD.encode(seal_to(&box_seal_public(&bk).unwrap(), &plain).unwrap())
        };
        let copy = ToBox::new(record.clone(), &space, |m| device.sign(m).to_bytes());
        let sealed = seal(&copy);
        let f = hex::encode(fleet);
        let file = dir.path().join("owner-space.json");
        // the first look: in no one's fleet yet, nothing told
        assert_eq!(tell_owner_change(&sock, &file, None, "box-left", None, 10), None);
        // claimed: the copy the controller hands back opens with this box's
        // key alone, for the record it joined under alone
        assert_eq!(sealed_space(&sealed, &digest, &f, &the_box).unwrap(), space);
        assert!(sealed_space(&sealed, &digest, &f, &SigningKey::from_bytes(&[9; 32])).is_err());
        assert!(sealed_space(&sealed, &"00".repeat(32), &f, &the_box).is_err(), "another record");
        assert!(sealed_space(&sealed, &digest, &"11".repeat(32), &the_box).is_err(), "another fleet");
        // a space the device did not sign is refused
        let forged = seal(&ToBox { space: "6b".repeat(32), ..copy.clone() });
        assert!(sealed_space(&forged, &digest, &f, &the_box).is_err());
        // no private job was sent: the space is the sealed one
        assert_eq!(owner_space(&file, Some("k1")), None);
        keep_owner_space(&file, "k1", &sealed_space(&sealed, &digest, &f, &the_box).unwrap()).unwrap();
        let told = tell_owner_change(&sock, &file, Some("box-left"), "box-active", Some("k1"), 20).unwrap();
        assert_eq!(told, format!("o/{space}/notice/box-active-20"));
        let mut buf = [0u8; 256];
        let n = listener.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], told.as_bytes());
        // a box joined before its first look tells it too; a look that
        // finds no change tells nothing
        assert!(tell_owner_change(&sock, &file, None, "box-active", Some("k1"), 21).is_some());
        assert_eq!(tell_owner_change(&sock, &file, Some("box-active"), "box-active", Some("k1"), 22), None);
    }
}
