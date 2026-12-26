//! Every member's site that is up, for the fleet's admins
//! (docs/design/sites.md, All sites): what each box says of the ones on it,
//! as one list, and an admin's word that suspends one or lifts it.

use commonty_app_device::device::Device;
use commonty_compute_core::sites::parse;
use commonty_sites::record::site_ok;
use commonty_storage::boxes::PieceStore;
use commonty_storage::public::{self, Suspended, SUSPENDED_NAMESPACE};
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use commonty_storage_net::site_list::{Here, DAYS, NAME};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

type Boxes = Vec<(String, Arc<dyn PieceStore>)>;

/// One list of what the boxes said (`heard`: a box's key and its word) and
/// what is suspended, the most visited first. Visits add up, for each box
/// counts those it answered; the rest is of the newest version any has.
pub fn merged(heard: &[(String, Here)], suspended: &Suspended, today: u64) -> Vec<Value> {
    #[derive(Default)]
    struct Row {
        boxes: Vec<String>,
        visits: u64,
        bytes: u64,
        files: u64,
        built: u64,
    }
    let mut all: BTreeMap<&str, Row> = suspended.sites.iter().filter(|l| site_ok(l)).map(|l| (l.as_str(), Row::default())).collect();
    for (key, here) in heard {
        for s in here.sites.iter().filter(|s| site_ok(&s.label)) {
            let row = all.entry(&s.label).or_default();
            if row.boxes.contains(key) {
                continue;
            }
            row.boxes.push(key.clone());
            let lately = s.visits.iter().filter(|(d, _)| **d <= today && **d + DAYS > today);
            row.visits = lately.fold(row.visits, |n, (_, v)| n.saturating_add(*v));
            if s.built >= row.built {
                (row.built, row.bytes, row.files) = (s.built, s.bytes, s.files);
            }
        }
    }
    let mut rows: Vec<(&str, Row)> = all.into_iter().collect();
    rows.sort_by_key(|(_, r)| std::cmp::Reverse(r.visits));
    let row = |(label, r): (&str, Row)| {
        let member = parse(label)?.member;
        Some(json!({ "site": label, "member": member, "boxes": r.boxes, "visits": r.visits, "bytes": r.bytes, "files": r.files, "built": r.built, "suspended": suspended.sites.contains(label) }))
    };
    rows.into_iter().filter_map(row).collect()
}

// the fleet's boxes as this account knows them, for their public files
fn boxes(device: &Device) -> Result<Boxes, String> {
    let c = device.read_copy()?.read_copy();
    let signer = c.access().signer;
    let boxes = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path));
    Ok(boxes.map(|(k, routes)| (hex::encode(k), Arc::new(RemoteStore::new(k, signer.clone(), routes)) as Arc<dyn PieceStore>)).collect())
}

/// The list as it stands now, how many boxes did not say, and whether this
/// computer has a key to suspend with.
pub fn list(device: &Device) -> Result<Value, String> {
    device.unlocked_here()?;
    device.only_admins()?;
    let c = device.read_copy()?.read_copy();
    let at: Vec<(String, u64)> = c.cat.boxes.iter().filter_map(|b| Some((hex::encode(parse_spec(&b.path)?.0), b.place))).collect();
    // side by side: one that is away takes as long as all of them
    let said: Vec<Option<(String, Here)>> = std::thread::scope(|s| {
        let asked: Vec<_> = at.iter().map(|(key, place)| {
            let store = c.store(*place).cloned();
            s.spawn(move || Some((key.clone(), serde_json::from_slice(&store?.get(NAME).ok()?).ok()?)))
        }).collect();
        asked.into_iter().map(|a| a.join().ok().flatten()).collect()
    });
    let away = said.iter().filter(|s| s.is_none()).count();
    let heard: Vec<(String, Here)> = said.into_iter().flatten().collect();
    let suspended = public::suspended(&device.cfg.admins, &boxes(device)?).0.map(|l| l.1).unwrap_or_default();
    // the list stands without the key; pressing Suspend says what is wrong
    let key = admin_key(device).unwrap_or_else(|e| {
        eprintln!("an admin's key on this computer: {e}");
        None
    });
    let sites = merged(&heard, &suspended, commonty_app_device::device::now() / 86400);
    Ok(json!({ "sites": sites, "away": away, "domain": commonty_app_device::signin::fleet()["sites"]["domain"], "canSuspend": key.is_some() }))
}

/// Suspends a site or lifts it, on every box that answers; how many did not.
pub fn suspend(device: &Device, site: &str, on: bool) -> Result<Value, String> {
    device.unlocked_here()?;
    device.only_admins()?;
    if !site_ok(site) {
        return Err("that is not a site's name".into());
    }
    let key = admin_key(device)?.ok_or("this computer has no admin key to sign it with")?;
    let boxes = boxes(device)?;
    // a box that is away takes the list from the others; more than half of
    // them away may be the ones with the newest
    let most = |silent: &[String]| silent.len() * 2 < boxes.len();
    let sign = |b: &[u8]| ssh_sign(&key, b);
    let away = public::change_suspended(site, on, &device.cfg.admins, &boxes, commonty_app_device::device::now(), &most, &sign)?;
    Ok(json!({ "away": away.len() }))
}

// an admin's key of the fleet that is on this computer: the public half of
// one ssh keeps in its folder, or of one its agent holds
fn admin_key(device: &Device) -> Result<Option<PathBuf>, String> {
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else { return Ok(None) };
    let ssh = Path::new(&home).join(".ssh");
    if let Some(key) = in_folder(&ssh, &device.cfg.admins).map_err(|e| format!("{}: {e}", ssh.display()))? {
        return Ok(Some(key));
    }
    // no agent, or no ssh: no key there
    let Ok(out) = quiet("ssh-add").arg("-L").stdin(Stdio::null()).stderr(Stdio::null()).output() else { return Ok(None) };
    let held = String::from_utf8_lossy(&out.stdout);
    let Some(line) = held.lines().find(|l| is_admin(l, &device.cfg.admins)) else { return Ok(None) };
    let to = device.dir.join("admin-key.pub");
    std::fs::write(&to, format!("{line}\n")).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(Some(to))
}

fn is_admin(line: &str, admins: &[String]) -> bool {
    let key = |l: &str| l.split_whitespace().take(2).map(str::to_string).collect::<Vec<_>>();
    let one = key(line);
    one.len() == 2 && admins.iter().any(|a| key(a) == one)
}

fn in_folder(dir: &Path, admins: &[String]) -> std::io::Result<Option<PathBuf>> {
    let there = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        there => there?,
    };
    let mut found = Vec::new();
    for f in there {
        let at = f?.path();
        if at.extension().is_some_and(|e| e == "pub") && at.is_file() {
            let line = commonty_storage::kept::read(&at)?.unwrap_or_default();
            if is_admin(&String::from_utf8_lossy(&line), admins) {
                found.push(at);
            }
        }
    }
    found.sort();
    Ok(found.into_iter().next())
}

// no console window of its own on Windows
fn quiet(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

// signed by ssh, which asks for a touch or a passphrase itself
fn ssh_sign(key: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut child = quiet("ssh-keygen").args(["-q", "-Y", "sign", "-n", SUSPENDED_NAMESPACE, "-f"]).arg(key)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("ssh-keygen: {e}"))?;
    child.stdin.take().ok_or("ssh-keygen: no stdin")?.write_all(bytes).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("your admin key did not sign: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage_net::site_list::Site;

    fn site(label: &str, built: u64, bytes: u64, visits: &[(u64, u64)]) -> Site {
        Site { label: label.into(), built, bytes, files: 1, visits: visits.iter().copied().collect() }
    }

    #[test]
    fn what_boxes_say_is_one_list_and_what_is_suspended_stays_on_it() {
        let here = |sites| Here { readers: vec![], sites };
        let heard = [
            ("b1".to_string(), here(vec![site("blog--ann", 5, 100, &[(99, 3), (100, 4), (70, 9)]), site("not a site", 1, 1, &[])])),
            ("b2".to_string(), here(vec![site("blog--ann", 7, 250, &[(100, 2)]), site("shop--bob", 2, 10, &[(100, 50)]), site("shop--bob", 2, 10, &[(100, 50)])])),
        ];
        let mut suspended = Suspended::default();
        suspended.set("shop--bob", true);
        suspended.set("gone--eve", true);
        let all = merged(&heard, &suspended, 100);
        let short: Vec<String> = all.iter().map(|r| format!("{} {} {} {} {} {}", r["site"], r["member"], r["boxes"], r["visits"], r["bytes"], r["suspended"]).replace('"', "")).collect();
        assert_eq!(short, ["shop--bob bob [b2] 50 10 true", "blog--ann ann [b1,b2] 9 250 false", "gone--eve eve [] 0 0 true"]);
    }

    // the device stand-in's keys are made by ssh-keygen
    #[cfg(unix)]
    #[test]
    fn a_key_in_sshs_folder_signs_what_every_box_then_takes() {
        let tmp = tempfile::tempdir().unwrap();
        let made = |name: &str| {
            let at = tmp.path().join(name);
            assert!(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "a computer", "-f"]).arg(&at).status().unwrap().success());
            std::fs::read_to_string(at.with_extension("pub")).unwrap()
        };
        made("another");
        let admins = vec![made("mine").replace("a computer", "in fleet.json")];
        let key = in_folder(tmp.path(), &admins).unwrap().unwrap();
        assert!(key.ends_with("mine.pub"));
        assert_eq!(in_folder(tmp.path(), &[]).unwrap(), None);
        assert_eq!(in_folder(&tmp.path().join("none"), &admins).unwrap(), None);

        let store = |n: &str| Arc::new(commonty_storage::boxes::DirStore::create(&tmp.path().join(n)).unwrap()) as Arc<dyn PieceStore>;
        let boxes: Boxes = vec![("b1".into(), store("b1")), ("b2".into(), store("b2"))];
        let change = |on| public::change_suspended("blog--ann", on, &admins, &boxes, 9, &|_| false, &|b| ssh_sign(&key, b));
        assert_eq!(change(true).unwrap(), Vec::<String>::new());
        assert!(change(true).unwrap_err().contains("already"));
        for (_, b) in &boxes {
            assert!(public::suspended_at(b.as_ref(), &admins).unwrap().unwrap().1.sites.contains("blog--ann"));
        }
        change(false).unwrap();
        assert!(public::suspended(&admins, &boxes).0.unwrap().1.sites.is_empty());
    }
}
