//! Whether this machine runs on its battery, from /sys/class/power_supply: one
//! rule for the update agent and the controller's box agent (the box report says
//! the same in shell, os/base/alerts/report.sh)
// (the box report says the same of /sys/class/power_supply,
// os/base/alerts/report.sh)
#[derive(Debug, PartialEq, Eq)]
pub struct OnBattery {
    /// what is left, where the kernel says
    pub percent: Option<u8>,
}

/// Whether a box with a battery runs on it: no mains or USB-C supply online. A
/// mouse's or a phone's battery (scope Device) is not the box's; where the
/// kernel lists no supply, the battery says which way it goes
pub fn on_battery(supplies: &std::path::Path) -> Option<OnBattery> {
    let (mut battery, mut percent, mut discharging, mut listed, mut online) = (false, None, false, false, false);
    // the kernel's answers under /sys, not files kept: what is not there says
    // nothing, and a kernel without the class has no battery
    let entries = match std::fs::read_dir(supplies) {
        Ok(entries) => entries,
        Err(_) => return None,
    };
    for at in entries.flatten() {
        let say = |name: &str| match std::fs::read_to_string(at.path().join(name)) {
            Ok(said) => said.trim().to_string(),
            Err(_) => String::new(),
        };
        if say("scope") == "Device" {
            continue;
        }
        let kind = say("type");
        if kind == "Battery" {
            if say("present") != "0" {
                battery = true;
                percent = say("capacity").parse().ok().filter(|p| *p <= 100);
                discharging |= say("status") == "Discharging";
            }
        } else if kind == "Mains" || kind.starts_with("USB") {
            listed = true;
            online |= say("online") != "0";
        }
    }
    (battery && !online && (listed || discharging)).then_some(OnBattery { percent })
}

#[cfg(test)]
mod power_tests {
    use super::{on_battery, OnBattery};

    // as tests/alerts/power.sh, which the report is tried with
    #[test]
    fn only_a_box_with_a_battery_and_no_supply_online_is_on_battery() {
        let on = |supplies: &[(&str, &[(&str, &str)])]| {
            let dir = std::env::temp_dir().join(format!("commonty-power-{}-{:?}", std::process::id(), std::thread::current().id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, files) in supplies {
                std::fs::create_dir_all(dir.join(name)).unwrap();
                for (file, value) in *files {
                    std::fs::write(dir.join(name).join(file), format!("{value}\n")).unwrap();
                }
            }
            let said = on_battery(&dir);
            std::fs::remove_dir_all(&dir).unwrap();
            said.is_some()
        };
        let ac = |online| ("AC", vec![("type", "Mains"), ("online", online)]);
        let (out, in_) = (ac("0"), ac("1"));
        let bat: (&str, &[(&str, &str)]) = ("BAT0", &[("type", "Battery"), ("status", "Discharging")]);
        let mouse: (&str, &[(&str, &str)]) = ("mouse", &[("type", "Battery"), ("scope", "Device"), ("status", "Discharging")]);
        let dir = std::env::temp_dir().join(format!("commonty-percent-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("BAT0")).unwrap();
        for (file, value) in [("type", "Battery"), ("status", "Discharging"), ("capacity", "55")] {
            std::fs::write(dir.join("BAT0").join(file), format!("{value}\n")).unwrap();
        }
        assert_eq!(on_battery(&dir), Some(OnBattery { percent: Some(55) }));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!on(&[]));
        assert!(!on(&[(out.0, &out.1)]));
        assert!(!on(&[(out.0, &out.1), mouse]));
        assert!(!on(&[(in_.0, &in_.1), bat]));
        assert!(on(&[(out.0, &out.1), bat]));
        assert!(!on(&[(out.0, &out.1), bat, ("usbc", &[("type", "USB"), ("online", "1")])]));
        assert!(on(&[bat]));
        assert!(!on(&[("BAT0", &[("type", "Battery"), ("status", "Full")])]));
    }
}
