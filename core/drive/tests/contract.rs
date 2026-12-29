//! What the app builds on: the names never shown, and the files that never
//! leave the device
use commonty_drive::stage::litter;
use commonty_drive::tree::{shows, HIDDEN};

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
