//! What the app's device and its drive (app/device recent.rs, app/tauri
//! drive.rs) build on: the budget's default, the names never shown, and the
//! files that never leave the device
use commonty_drive::cache::{default_budget, MB};
use commonty_drive::stage::litter;
use commonty_drive::tree::{shows, HIDDEN};

#[test]
fn the_budget_is_five_gb_or_a_tenth_of_the_disk_whichever_is_smaller() {
    assert_eq!(default_budget(2_000_000 * MB), 5000 * MB);
    assert_eq!(default_budget(20_000 * MB), 2000 * MB);
    assert_eq!(default_budget(0), 0);
}

#[test]
fn the_inbox_and_the_apps_settings_are_never_shown() {
    for h in HIDDEN {
        assert!(!shows(&format!("{h}x")), "{h}");
    }
    assert!(!shows("mail/inbox/1.eml") && !shows(".commonty/apps.json"));
    assert!(shows("notes.txt") && shows("photos/a.jpg") && shows("mailbox.txt"));
}

#[test]
fn system_and_editor_litter_never_leaves_the_device() {
    for name in ["desktop.ini", "Thumbs.db", ".DS_Store", "._notes.txt", "~$report.docx", ".~lock.a.odt#", "a.swp"] {
        assert!(litter(name, false), "{name}");
    }
    assert!(litter("draft.tmp", true) && !litter("draft.tmp", false), "a .tmp only while it is open");
    assert!(!litter("notes.txt", false));
}

#[test]
fn a_name_is_compared_as_ntfs_compares_it() {
    use commonty_drive::names::upcase;
    assert_eq!(upcase('a'), 'A');
    assert_eq!(upcase('A'), 'A');
    assert_eq!(upcase('é'), 'É');
    assert_eq!(upcase('1'), '1');
    // one character to one: a capital that grows keeps the letter itself
    assert_eq!(upcase('ß'), 'ß');
    assert_eq!(upcase('\u{1FB3}'), '\u{1FBC}');
}
