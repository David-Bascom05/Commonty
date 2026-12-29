//! The environment of a program the app starts for the person, or to go on
//! without it: the desktop's, not the app's own

/// What an AppImage's own launcher sets for the app's libraries, Python,
/// Perl, GTK and GStreamer, and which would break any program started from
/// it: Ubuntu's gnome-terminal is a Python script, and with the AppImage's
/// PYTHONHOME it dies before it draws (2026-12-19, Open terminal did
/// nothing). Path lists keep their entries outside the AppImage
const APPIMAGE_ONLY: &[&str] = &[
    "APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME", "GTK_MODULES", "GDK_BACKEND", "GST_REGISTRY_REUSE_PLUGIN_SCANNER", "PYTHONDONTWRITEBYTECODE",
];

/// The environment for a program the app starts for the person, as the
/// desktop would give it: without what an AppImage set for the app alone
pub fn desktop_env(vars: impl IntoIterator<Item = (String, String)>) -> (Vec<(String, String)>, Vec<String>) {
    let vars: Vec<(String, String)> = vars.into_iter().collect();
    let Some(dir) = vars.iter().find(|(k, _)| k == "APPDIR").map(|(_, v)| v.trim_end_matches('/').to_string()).filter(|d| d.len() > 1) else {
        return (vars, vec![]);
    };
    let (mut keep, mut drop) = (vec![], vec![]);
    for (k, v) in vars {
        if APPIMAGE_ONLY.contains(&k.as_str()) {
            drop.push(k);
        } else if v.contains(&dir) {
            let rest: Vec<&str> = v.split(':').filter(|p| !p.is_empty() && !p.starts_with(&dir)).collect();
            // a list, of which some was the system's
            if v.contains(':') && !rest.is_empty() {
                keep.push((k, rest.join(":")));
            } else {
                drop.push(k);
            }
        } else {
            keep.push((k, v));
        }
    }
    (keep, drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    // from an AppImage: what it set for the app alone is not the terminal's
    #[test]
    fn a_terminal_gets_the_desktops_environment() {
        let v = |l: &[(&str, &str)]| l.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        let (keep, drop) = desktop_env(v(&[
            ("APPDIR", "/tmp/.mount_Commo1"), ("APPIMAGE", "/home/d/Commonty.AppImage"), ("HOME", "/home/d"),
            ("PYTHONHOME", "/tmp/.mount_Commo1/usr/"), ("LD_LIBRARY_PATH", "/tmp/.mount_Commo1/usr/lib/:/tmp/.mount_Commo1/lib/"),
            ("PATH", "/tmp/.mount_Commo1/usr/bin/:/home/d/.local/bin:/usr/bin"), ("XDG_DATA_DIRS", "/tmp/.mount_Commo1/usr/share/:/usr/share"),
            ("GTK_MODULES", "gail:atk-bridge"), ("DISPLAY", ":0"),
        ]));
        assert_eq!(keep, v(&[("HOME", "/home/d"), ("PATH", "/home/d/.local/bin:/usr/bin"), ("XDG_DATA_DIRS", "/usr/share"), ("DISPLAY", ":0")]));
        assert_eq!(drop, ["APPDIR", "APPIMAGE", "PYTHONHOME", "LD_LIBRARY_PATH", "GTK_MODULES"]);
        // not from an AppImage: as it is
        let plain = v(&[("PATH", "/usr/bin"), ("GTK_THEME", "Adwaita:dark")]);
        assert_eq!(desktop_env(plain.clone()), (plain, vec![]));
    }
}
