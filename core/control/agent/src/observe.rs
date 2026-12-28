//! What the box sees on itself, for placement (protocol::Observed), read from
//! sysfs alone: the agent runs without devices (PrivateDevices) and runs no
//! tool. KVM loaded, GPU vendors, a Windows OEM licence in the firmware's MSDM
//! table (its presence; the key is never read), its edition once the CI
//! executor activated a guest with it, and phones attached with USB
//! debugging on, each named by a digest of the box key and its serial.
use commonty_control_worker::protocol::{Edition, ImageBuild, Observed, MOST_IMAGE_BUILDS};
use std::{fs, path::Path, sync::Mutex, time::{Duration, Instant}};

/// Where the box's image builders write each build's state, one
/// `<use>-<name>.json` each (os/services/ci/images.nix, compute/images.nix)
pub const IMAGE_BUILDS: &str = "/var/lib/commonty-image-builds";

/// The builds' states the builders wrote: well formed ones only, at most
/// MOST_IMAGE_BUILDS, sorted
pub fn image_builds(dir: &Path) -> Vec<ImageBuild> {
    let mut out: Vec<ImageBuild> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
        .filter(|e| e.metadata().is_ok_and(|m| m.len() <= 4096))
        .filter_map(|e| serde_json::from_slice::<ImageBuild>(&fs::read(e.path()).ok()?).ok())
        .filter(ImageBuild::ok)
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.image == b.image && a.use_ == b.use_);
    out.truncate(MOST_IMAGE_BUILDS);
    out
}

/// The compute service's list of running computers whose image is behind
pub const COMPUTE_BEHIND: &str = "/run/commonty-compute/behind.json";

/// That list, when it reads and is well formed
pub fn behind(file: &Path) -> Vec<String> {
    let mut ids: Vec<String> = fs::read(file)
        .ok()
        .filter(|b| b.len() <= 4096)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    ids.retain(|i| i.len() == 16 && i.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    ids.sort();
    ids.dedup();
    ids.truncate(64);
    ids
}

/// Where the compute service keeps its computers' disks: there on a box that
/// hosts computers alone
pub const COMPUTE_STATE: &str = "/var/lib/commonty-compute";
/// Its free space is looked at this often at most: a busy box's changes all
/// the time, and each change is a write at the controller
const FREE_EVERY: Duration = Duration::from_secs(3600);
static FREE: Mutex<Option<(Instant, Option<u64>)>> = Mutex::new(None);

/// Bytes free on the disk `dir` is on; none where it is not there
fn free(dir: &Path) -> Option<u64> {
    let s = rustix::fs::statvfs(dir).ok()?;
    Some(s.f_bavail.saturating_mul(s.f_frsize))
}

/// What `look` said last, asked again once `FREE_EVERY` has passed. One that
/// said nothing is asked again at once: computers may be new on this box
fn hourly(last: &mut Option<(Instant, Option<u64>)>, now: Instant, look: impl FnOnce() -> Option<u64>) -> Option<u64> {
    match *last {
        Some((at, Some(said))) if now.duration_since(at) < FREE_EVERY => Some(said),
        _ => {
            let said = look();
            *last = Some((now, said));
            said
        }
    }
}

/// GiB free for this box's computers' disks, as it is reported
pub fn compute_free() -> Option<u64> {
    let mut last = FREE.lock().unwrap_or_else(|p| p.into_inner());
    hourly(&mut last, Instant::now(), || free(Path::new(COMPUTE_STATE)).map(commonty_control_worker::protocol::free_said))
}

/// Where the CI executor writes the edition its Windows guest activated as
pub const WINDOWS_EDITION: &str = "/var/lib/commonty-ci/windows-edition";

pub fn observe(root: &Path, box_key: &str) -> Observed {
    let at = |p: &str| root.join(p.trim_start_matches('/'));
    let mut gpus: Vec<String> = fs::read_dir(at("/sys/class/drm"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("card") && !n.contains('-')
        })
        .filter_map(|e| fs::read_to_string(e.path().join("device/vendor")).ok())
        .map(|v| match v.trim() {
            "0x1002" => "amd",
            "0x8086" => "intel",
            "0x10de" => "nvidia",
            _ => "other",
        }
        .to_string())
        .collect();
    gpus.sort();
    gpus.dedup();
    let msdm = at("/sys/firmware/acpi/tables/MSDM").exists();
    let windows_edition = msdm
        .then(|| fs::read_to_string(at(WINDOWS_EDITION)).ok())
        .flatten()
        .and_then(|e| match e.trim() {
            "home" => Some(Edition::Home),
            "pro" => Some(Edition::Pro),
            "education" => Some(Edition::Education),
            "enterprise" => Some(Edition::Enterprise),
            _ => None,
        });
    let mut android: Vec<String> = Vec::new();
    for e in fs::read_dir(at("/sys/bus/usb/devices")).into_iter().flatten().flatten() {
        let p = e.path();
        // an interface with adb's class, subclass and protocol (ff/42/01)
        let read = |f: &str| fs::read_to_string(p.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        if read("bInterfaceClass") != "ff" || read("bInterfaceSubClass") != "42" || read("bInterfaceProtocol") != "01" {
            continue;
        }
        let Some(device) = p.parent().map(|d| d.to_path_buf()) else { continue };
        let device = fs::canonicalize(&p).ok().and_then(|c| c.parent().map(|d| d.to_path_buf())).unwrap_or(device);
        let Ok(serial) = fs::read_to_string(device.join("serial")) else { continue };
        let id = commonty_control_worker::wire::digest(format!("commonty-control/android/v1\0{box_key}\0{}", serial.trim()).as_bytes());
        android.push(id);
    }
    android.sort();
    android.dedup();
    android.truncate(8);
    let battery = commonty_power::on_battery(&at("/sys/class/power_supply"));
    Observed {
        on_battery: battery.is_some(),
        // in steps of 5: each change is a write at the controller
        battery_percent: battery.and_then(|b| b.percent).map(|p| p / 5 * 5),
        kvm: at("/sys/class/misc/kvm").exists() || at("/sys/module/kvm").exists(),
        gpus,
        msdm,
        windows_edition,
        android,
        compute_images: crate::compute::images(&at(crate::compute::IMAGES)),
        image_builds: image_builds(&at(IMAGE_BUILDS)),
        compute_behind: behind(&at(COMPUTE_BEHIND)),
        // `compute_free`, beside this: its look is not made each time
        compute_free: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, p: &str, text: &str) {
        let f = root.join(p);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }

    #[test]
    fn free_space_is_looked_at_hourly_and_only_where_computers_are() {
        assert!(free(&std::env::temp_dir()).is_some());
        assert_eq!(free(Path::new("/nonexistent/commonty-compute")), None);
        let (mut last, t) = (None, Instant::now());
        let later = |s| t + Duration::from_secs(s);
        assert_eq!(hourly(&mut last, t, || None), None);
        assert_eq!(hourly(&mut last, later(1), || Some(430)), Some(430), "nothing said is asked again");
        assert_eq!(hourly(&mut last, later(3600), || panic!("within the hour")), Some(430));
        assert_eq!(hourly(&mut last, later(3601), || Some(420)), Some(420));
    }

    #[test]
    fn sysfs_gives_kvm_gpus_the_licence_and_phones() {
        let dir = std::env::temp_dir().join(format!("observe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(observe(&dir, "k"), Observed::default());
        write(&dir, "sys/module/kvm/x", "");
        write(&dir, "sys/class/drm/card0/device/vendor", "0x10de\n");
        write(&dir, "sys/class/drm/card1/device/vendor", "0x8086\n");
        write(&dir, "sys/class/drm/card0-HDMI-A-1/device/vendor", "0x1002\n");
        write(&dir, "sys/firmware/acpi/tables/MSDM", "x");
        write(&dir, "var/lib/commonty-ci/windows-edition", "pro\n");
        // a phone with adb on (interface 1-1:1.1 of device 1-1), and a
        // keyboard that is not one
        write(&dir, "sys/bus/usb/devices/1-1/serial", "ABC123\n");
        for (f, v) in [("bInterfaceClass", "ff"), ("bInterfaceSubClass", "42"), ("bInterfaceProtocol", "01")] {
            write(&dir, &format!("sys/bus/usb/devices/1-1/1-1:1.1/{f}"), v);
        }
        write(&dir, "sys/bus/usb/devices/1-2/serial", "KEY\n");
        write(&dir, "sys/bus/usb/devices/1-2/1-2:1.0/bInterfaceClass", "03");
        // as sysfs lists them: each interface beside the devices, a link into its device
        for i in ["1-1/1-1:1.1", "1-2/1-2:1.0"] {
            let name = i.split('/').nth(1).unwrap();
            std::os::unix::fs::symlink(dir.join("sys/bus/usb/devices").join(i), dir.join("sys/bus/usb/devices").join(name)).unwrap();
        }
        let o = observe(&dir, "k");
        o.validate().unwrap();
        assert!(o.kvm && o.msdm);
        assert_eq!(o.gpus, vec!["intel", "nvidia"]);
        assert_eq!(o.windows_edition, Some(Edition::Pro));
        assert_eq!(o.android.len(), 1);
        assert_ne!(o.android[0], "ABC123");
        assert_eq!(o.capabilities(), vec!["kvm", "gpu", "gpu:intel", "gpu:nvidia", "windows-licence"]);
        assert!(o.image_builds.is_empty());
        write(&dir, "var/lib/commonty-image-builds/computers-nixos.json", r#"{"image":"commonty/nixos","use":"computers","state":"ready","at":5}"#);
        write(&dir, "var/lib/commonty-image-builds/ci-windows-lean.json",
            r#"{"image":"commonty/windows-lean","use":"ci","state":"cannot","reason":"the box has no Windows licence of its own","at":6}"#);
        write(&dir, "var/lib/commonty-image-builds/ci-bad.json", r#"{"image":"commonty/x","use":"ci","state":"done","at":1}"#);
        write(&dir, "var/lib/commonty-image-builds/ci-junk.json", "not json");
        let o = observe(&dir, "k");
        o.validate().unwrap();
        assert_eq!(o.image_builds.iter().map(|b| (b.image.as_str(), b.state.as_str())).collect::<Vec<_>>(),
            vec![("commonty/nixos", "ready"), ("commonty/windows-lean", "cannot")]);
        assert!(o.compute_behind.is_empty());
        write(&dir, "run/commonty-compute/behind.json", r#"["fedcba9876543210","0123456789abcdef","nope"]"#);
        let o = observe(&dir, "k");
        o.validate().unwrap();
        assert_eq!(o.compute_behind, vec!["0123456789abcdef", "fedcba9876543210"]);
        assert!(!o.on_battery && !serde_json::to_string(&o).unwrap().contains("battery"));
        write(&dir, "sys/class/power_supply/BAT0/type", "Battery\n");
        write(&dir, "sys/class/power_supply/BAT0/capacity", "43\n");
        write(&dir, "sys/class/power_supply/AC/type", "Mains\n");
        write(&dir, "sys/class/power_supply/AC/online", "0\n");
        let o = observe(&dir, "k");
        o.validate().unwrap();
        assert!(o.on_battery);
        assert_eq!(o.battery_percent, Some(40));
        fs::remove_dir_all(&dir).unwrap();
    }
}
