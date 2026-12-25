//! The AppImage's GStreamer plugins, named by a path that stays the same.
//! An AppImage is mounted at a new place on every start, and GStreamer reads
//! every plugin again when their paths are new: seconds before the first
//! screen with a picture on it, as the web view starts GStreamer for one.
//! A link in the app's own folder is what GStreamer is told instead, with a
//! list of its own (`registry`), which other programs then leave alone.

use std::path::{Path, PathBuf};

/// The link and GStreamer's variables for it, for an app mounted at
/// `appdir` whose start script named `plugins`; None for any other app, or
/// while another copy holds the link (its plugins would go with this one)
fn settle(appdir: &Path, plugins: &Path, data: &Path) -> Option<Vec<(&'static str, PathBuf)>> {
    let real = appdir.join("usr/lib/gstreamer-1.0");
    if plugins != real || !real.is_dir() {
        return None;
    }
    std::fs::create_dir_all(data).ok()?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(data.join("gstreamer.lock")).ok()?;
    lock.try_lock().ok()?;
    let link = data.join("gstreamer-plugins");
    if std::fs::read_link(&link).ok().as_deref() != Some(real.as_path()) {
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).ok()?;
    }
    // held while this copy runs
    std::mem::forget(lock);
    Some(vec![("GST_PLUGIN_SYSTEM_PATH_1_0", link.clone()), ("GST_PLUGIN_PATH_1_0", link), ("GST_REGISTRY_1_0", data.join("gstreamer.registry"))])
}

/// Before anything starts GStreamer
pub fn stable_plugins(identifier: &str) {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let (Some(appdir), Some(plugins), Some(data)) = (var("APPDIR"), var("GST_PLUGIN_SYSTEM_PATH_1_0"), crate::webdata::folder(identifier)) else { return };
    for (name, value) in settle(&appdir, &plugins, &data).unwrap_or_default() {
        std::env::set_var(name, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mount(root: &Path, name: &str) -> (PathBuf, PathBuf) {
        let appdir = root.join(name);
        let plugins = appdir.join("usr/lib/gstreamer-1.0");
        std::fs::create_dir_all(&plugins).unwrap();
        (appdir, plugins)
    }

    fn told(vars: &[(&str, PathBuf)]) -> Vec<PathBuf> {
        vars.iter().map(|(_, v)| v.clone()).collect()
    }

    // one app at a time holds the lock: each start here is its own folder's
    #[test]
    fn a_new_mount_is_named_by_the_same_path_and_a_second_copy_leaves_it() {
        let d = tempfile::tempdir().unwrap();
        let (a, ap) = mount(d.path(), ".mount_a");
        let (b, bp) = mount(d.path(), ".mount_b");
        let data = d.path().join("data");
        // the last start's link, to a mount that has gone
        std::fs::create_dir_all(&data).unwrap();
        std::os::unix::fs::symlink(d.path().join("gone"), data.join("gstreamer-plugins")).unwrap();
        let first = told(&settle(&a, &ap, &data).unwrap());
        assert_eq!(first, [data.join("gstreamer-plugins"), data.join("gstreamer-plugins"), data.join("gstreamer.registry")]);
        assert_eq!(std::fs::read_link(data.join("gstreamer-plugins")).unwrap(), ap);
        // a second copy while the first runs: the link stays the first's
        assert_eq!(settle(&b, &bp, &data), None);
        assert_eq!(std::fs::read_link(data.join("gstreamer-plugins")).unwrap(), ap);
    }

    #[test]
    fn an_installed_app_or_a_persons_own_plugin_path_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let (a, _) = mount(d.path(), ".mount_a");
        let data = d.path().join("data");
        assert_eq!(settle(&a, Path::new("/usr/lib/x86_64-linux-gnu/gstreamer-1.0"), &data), None);
        assert!(!data.exists());
    }
}
