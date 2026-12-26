//! A change is taken however little this device knows of how new its view is
use crate::prelude::*;
use commonty_app_device::testing::{that_knows, KNOWN};
use serde_json::json;

// an mp4 as far as Movies looks at one here: its type box and some bytes
pub(crate) fn film(at: &std::path::Path) -> std::path::PathBuf {
    let film = at.join("Quiet Test (2024).mp4");
    let mut b = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    b.extend([7; 4096]);
    std::fs::write(&film, b).unwrap();
    film
}

#[test]
fn a_change_is_taken_however_old_the_view_is() {
    crate::register();
    let mut refused = Vec::new();
    for how in KNOWN {
        let tmp = tempfile::tempdir().unwrap();
        let d = that_knows(tmp.path(), how);
        d.movies_import_picked(vec![film(tmp.path())], false).unwrap();
        d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
        let home = d.movies(&json!({ "do": "open" })).unwrap();
        let Some(title) = home["films"][0].as_str().map(str::to_string) else {
            refused.push(format!("{how:?}, film: {}", d.movies_import_state()["errors"]));
            continue;
        };
        for a in [json!({ "do": "list", "id": title, "on": true }), json!({ "do": "rename", "id": title, "name": "Another" }), json!({ "do": "trash", "id": title }), json!({ "do": "restore", "id": title })] {
            if let Err(e) = d.movies(&a) {
                refused.push(format!("{how:?}, {}: {e}", a["do"]));
            }
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}
