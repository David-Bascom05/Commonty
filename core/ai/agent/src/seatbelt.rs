//! The profile `sandbox-exec` runs a command under on macOS (docs/design/ai.md, Local sessions), as
//! text, made and tested anywhere. Nothing here runs a command: until a Mac has run this and the
//! sandbox has its own tests there, a command does not run on macOS at all (`runtool::NoSandbox`).
//! Deny by default; the command reads the system and the folders its PATH names, writes the
//! session's folder and a private temporary one, and has no network.
use std::path::Path;

/// A path as a Seatbelt string: quoted, with `\` and `"` escaped, and nothing that could end the
/// string or the rule (a control character is refused)
pub fn quoted(p: &Path) -> Result<String, String> {
    let s = p.to_str().ok_or("a path that is not text")?;
    if !s.starts_with('/') || s.chars().any(|c| c.is_control()) {
        return Err(format!("not a path a profile can name: {s:?}"));
    }
    Ok(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// The profile: every right denied, then given back where `read` and `write` say. `write` is the
/// session's folder and its private temporary folder; `read` the system's and the PATH's folders
pub fn profile(read: &[&Path], write: &[&Path]) -> Result<String, String> {
    let mut p = String::from("(version 1)\n(deny default)\n");
    // what any program needs to start and run: its own process, the signals to its children
    p.push_str("(allow process-fork)\n(allow process-exec)\n(allow signal (target self))\n(allow sysctl-read)\n");
    // no network of any kind: the Net tool and the rules are the only way out
    p.push_str("(deny network*)\n");
    for r in read {
        p.push_str(&format!("(allow file-read* (subpath {}))\n", quoted(r)?));
    }
    for w in write {
        let q = quoted(w)?;
        p.push_str(&format!("(allow file-read* file-write* (subpath {q}))\n"));
    }
    // the devices a shell writes to
    p.push_str("(allow file-read* file-write* (literal \"/dev/null\") (literal \"/dev/dtracehelper\"))\n(allow file-read* (literal \"/dev/urandom\") (literal \"/dev/random\"))\n");
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_by_default_and_names_only_what_it_is_given() {
        let p = profile(&[Path::new("/usr"), Path::new("/bin")], &[Path::new("/Users/a/work"), Path::new("/tmp/run-1")]).unwrap();
        assert!(p.starts_with("(version 1)\n(deny default)\n"));
        assert!(p.contains("(deny network*)"));
        assert!(p.contains("(allow file-read* (subpath \"/usr\"))") && p.contains("(allow file-read* file-write* (subpath \"/Users/a/work\"))"));
        // nothing writable but what was named, and no read of a home folder that was not
        assert_eq!(p.matches("file-write*").count(), 3, "the two folders and the null device");
        assert!(!p.contains("/Users/a\""));
    }

    // a path with a quote or a newline in it cannot end its string and add a rule of its own
    #[test]
    fn a_path_cannot_write_a_rule() {
        assert_eq!(quoted(Path::new("/a\"b")).unwrap(), "\"/a\\\"b\"");
        assert_eq!(quoted(Path::new("/a\\b")).unwrap(), "\"/a\\\\b\"");
        for bad in ["/a\nb", "/a\0b", "relative/path", ""] {
            assert!(quoted(Path::new(bad)).is_err(), "{bad:?}");
        }
        let evil = "/x\") (allow file-write* (subpath \"/";
        let p = profile(&[], &[Path::new(evil)]).unwrap();
        // the quote that would have ended the string is escaped: the whole path stays inside one string
        assert!(p.contains("(subpath \"/x\\\") (allow file-write* (subpath \\\"/\")"), "{p}");
    }
}
