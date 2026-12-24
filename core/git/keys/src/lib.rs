//! Git for programs that hold a limited key (docs/design/git.md, Programs):
//! stock git over HTTP on this computer's loopback. A key names its
//! repositories and what it may do with them; this computer checks it and
//! writes with its own key, as for the `git` command.

mod api;
pub mod server;

pub use commonty_git::limited::{door, give_id, grant, id_of, may, part, thing, May, MOST_PUSH};
use std::path::Path;

// where a repository's workflows are
const WORKFLOWS: [&str; 2] = [".commonty/workflows", ".github/workflows"];

/// Whether `tip`'s workflow files are ones a branch or tag already has, among
/// `tips`: so a push of it changes no workflow. A new ref may also have none.
/// `dir` holds the objects of all of them
pub fn workflows_kept(dir: &Path, tip: &str, tips: &[String], new_ref: bool) -> Result<bool, String> {
    let object = |name: String| -> Result<Option<String>, String> {
        let o = std::process::Command::new("git")
            .env_remove("GIT_DIR")
            .arg("--git-dir")
            .arg(dir)
            .args(["rev-parse", "--verify", "-q", &name])
            .output()
            .map_err(|e| e.to_string())?;
        Ok(o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string()))
    };
    let files = |tip: &str| -> Result<[Option<String>; 2], String> {
        object(format!("{tip}^{{tree}}"))?.ok_or("its files cannot be read, to see its workflows")?;
        Ok([object(format!("{tip}:{}", WORKFLOWS[0]))?, object(format!("{tip}:{}", WORKFLOWS[1]))?])
    };
    let new = files(tip)?;
    if new_ref && new == [None, None] {
        return Ok(true);
    }
    for have in tips {
        if files(have)? == new {
            return Ok(true);
        }
    }
    Ok(false)
}
