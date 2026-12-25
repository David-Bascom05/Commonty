//! The command line's reference (docs/guide/developers/cli) is what the
//! command's own table says (src/commands.rs; tests/commands.rs holds the
//! table to what the command does). After a change to the table, write the
//! pages again:
//!   COMMONTY_WRITE_DOCS=1 cargo test -p commonty-agent --test reference
use commonty_agent::commands::{self, COMMANDS, GROUPS};
use std::path::PathBuf;

#[test]
fn the_reference_pages_are_the_commands_own() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/developers/cli");
    let write = std::env::var_os("COMMONTY_WRITE_DOCS").is_some();
    for (n, g) in GROUPS.iter().enumerate() {
        let file = folder.join(format!("{}.md", g.name));
        // the index, install, examples and errors come first
        let want = commands::page(g, 220 + n);
        if write {
            std::fs::write(&file, &want).unwrap();
        }
        let is = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display())).replace("\r\n", "\n");
        assert_eq!(is, want, "{} is not what src/commands.rs says: write it again with COMMONTY_WRITE_DOCS=1", file.display());
    }
}

#[test]
fn every_command_is_on_a_page() {
    for c in COMMANDS {
        assert!(GROUPS.iter().any(|g| g.name == c.group), "{}: no such group", c.group);
    }
}
