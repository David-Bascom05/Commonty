//! What the app's updater promises: the release list it asks is the
//! fleet's first GitHub release source, owner/repo and nothing else
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
#[test]
fn the_release_list_is_the_fleets_github_repository() {
    // the built file's own release source is what is checked: only read
    commonty_app_device::signin::use_pinned();
    let repo = commonty_app_updater::updater::repo().expect("fleet.json names a GitHub release source");
    let (owner, name) = repo.split_once('/').expect("owner/repo");
    assert!(!owner.is_empty() && !name.is_empty() && !name.contains('/'), "{repo}");
}

#[test]
fn the_updater_registers_with_the_device() {
    commonty_app_updater::register();
    commonty_app_updater::register();
    let n = commonty_app_device::hooks::services().into_iter().filter(|(n, _)| *n == "updater").count();
    assert!(n <= 1);
    assert_eq!(n == 1, cfg!(any(target_os = "linux", windows, target_os = "macos")));
}
