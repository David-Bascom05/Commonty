//! Whether this computer is on mains power, and how full its battery is
//! (docs/design/dictation.md, Recordings in Files, Offloading): automatic
//! transcription runs only while plugged in, and a helper refuses below 20%.
//! Read from the system's own power files; where there are none (a desktop
//! without a battery, a system this does not know), the answer is that it is
//! on mains with no battery, so nothing is held back.
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Power {
    /// percent, if there is a battery
    pub battery: Option<u8>,
    /// on mains power (or no battery to run down)
    pub charging: bool,
}

impl Power {
    /// Plugged in, or nothing to run down: long work may run
    pub fn plugged_in(&self) -> bool {
        self.charging || self.battery.is_none()
    }
}

/// Reads `/sys/class/power_supply`-shaped folders: a `Mains` or `USB` supply that
/// is `online`, and a `Battery` with `capacity` and `status`.
pub fn read(root: &Path) -> Power {
    let mut battery: Option<u8> = None;
    let mut mains = false;
    let mut charging_status = false;
    let Ok(rd) = std::fs::read_dir(root) else { return Power { battery: None, charging: true } };
    for e in rd.flatten() {
        let p = e.path();
        let get = |f: &str| std::fs::read_to_string(p.join(f)).ok().map(|s| s.trim().to_string());
        match get("type").as_deref() {
            Some("Battery") if get("scope").as_deref() != Some("Device") => {
                let cap = get("capacity").and_then(|c| c.parse::<u8>().ok()).filter(|c| *c <= 100);
                // the fullest of several batteries counts
                battery = match (battery, cap) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                if matches!(get("status").as_deref(), Some("Charging" | "Full")) {
                    charging_status = true;
                }
            }
            Some("Mains" | "USB" | "USB_C" | "USB_PD") => {
                if get("online").as_deref() == Some("1") {
                    mains = true;
                }
            }
            _ => {}
        }
    }
    Power { battery, charging: mains || charging_status }
}

/// This computer's, from the system's own files.
pub fn now() -> Power {
    read(Path::new("/sys/class/power_supply"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn supply(root: &Path, name: &str, files: &[(&str, &str)]) {
        let d = root.join(name);
        fs::create_dir_all(&d).unwrap();
        for (f, v) in files {
            fs::write(d.join(f), format!("{v}\n")).unwrap();
        }
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("voice-power-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_laptop_on_battery_is_not_plugged_in_and_on_mains_it_is() {
        let d = tmp("laptop");
        supply(&d, "BAT0", &[("type", "Battery"), ("capacity", "63"), ("status", "Discharging")]);
        supply(&d, "AC", &[("type", "Mains"), ("online", "0")]);
        assert_eq!(read(&d), Power { battery: Some(63), charging: false });
        assert!(!read(&d).plugged_in());
        supply(&d, "AC", &[("type", "Mains"), ("online", "1")]);
        assert!(read(&d).plugged_in());
        // a full battery with the charger reported by the battery alone
        supply(&d, "AC", &[("type", "Mains"), ("online", "0")]);
        supply(&d, "BAT0", &[("type", "Battery"), ("capacity", "100"), ("status", "Full")]);
        assert!(read(&d).plugged_in());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_desktop_with_no_battery_and_a_system_with_no_files_hold_nothing_back() {
        let d = tmp("desktop");
        supply(&d, "AC", &[("type", "Mains"), ("online", "1")]);
        assert_eq!(read(&d), Power { battery: None, charging: true });
        assert!(read(&tmp("empty")).plugged_in());
        assert!(read(Path::new("/nonexistent/power")).plugged_in());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_device_battery_such_as_a_mouse_is_not_this_computers() {
        let d = tmp("mouse");
        supply(&d, "hid-1", &[("type", "Battery"), ("scope", "Device"), ("capacity", "5"), ("status", "Discharging")]);
        assert_eq!(read(&d).battery, None);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn nonsense_is_not_believed() {
        let d = tmp("junk");
        supply(&d, "BAT0", &[("type", "Battery"), ("capacity", "250"), ("status", "Discharging")]);
        assert_eq!(read(&d).battery, None);
        supply(&d, "BAT0", &[("type", "Battery"), ("capacity", "-3"), ("status", "Discharging")]);
        assert_eq!(read(&d).battery, None);
        let _ = fs::remove_dir_all(d);
    }
}
