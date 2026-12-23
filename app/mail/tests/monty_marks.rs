// The controls Mail publishes to Monty (docs/design/monty.md, Registration:
// "controls are the ids the app marks in its own screens, checked at build
// time against the manifest"): every control of Mail's manifest is marked
// `data-monty` in its screen, and nothing is marked that the manifest does not
// publish.

use commonty_mail::monty::manifest;
use std::{fs, path::PathBuf};

fn web() -> PathBuf {
    std::env::var_os("COMMONTY_APP_WEB").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web"))
}

fn marks(src: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = src;
    while let Some(i) = rest.find("monty:") {
        rest = &rest[i + 6..];
        let t = rest.trim_start();
        if let Some(q) = t.strip_prefix('"') {
            if let Some(end) = q.find('"') {
                out.push(q[..end].to_string());
            }
        }
    }
    out
}

#[test]
fn every_mail_control_is_marked_and_nothing_else_is() {
    let src = fs::read_to_string(web().join("screens/mail/mail.js")).expect("the Mail screen");
    let marked = marks(&src);
    let m = manifest();
    for c in &m.controls {
        assert!(marked.contains(&c.id), "control {} is not marked data-monty in the Mail screen", c.id);
    }
    for id in &marked {
        assert!(m.controls.iter().any(|c| &c.id == id), "the Mail screen marks {id}, which its manifest does not publish");
    }
}

#[test]
fn the_marks_reader_reads_marks() {
    assert_eq!(marks(r#"el("a", { dataset: { monty: "mail.x" } }) monty: 'no' monty:"mail.y""#), vec!["mail.x", "mail.y"]);
}
