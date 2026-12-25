//! What a repository's front page says beside its files (docs/design/git.md,
//! Pages): languages and contributors. The count of a history is kept beside
//! the local copy and carried on behind the page, which never waits for it

use commonty_git_view::{Counted, Repo};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// the newest commits counted; the page says when a history is longer
const MOST: usize = 200_000;

// the counts going on, by the file each writes
static COUNTING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// The about of `reference` in the copy at `bare`, from what is kept under
/// `kept`: at once, `counting` true while a newer commit is still counted
pub(crate) fn about(bare: &Path, kept: &Path, reference: Option<&str>, default_branch: &str) -> Result<Value, String> {
    let repo = Repo::open(bare).map_err(|e| e.to_string())?;
    let (name, tip) = repo.resolve(reference, default_branch).map_err(|e| e.to_string())?;
    let hash: String = Sha256::digest(name.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    let file = kept.join(format!("about-{hash}.json"));
    // one that does not parse (an older app's) is counted again
    let kept_bytes = commonty_storage::kept::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let before: Option<Counted> = kept_bytes.and_then(|b| serde_json::from_slice(&b).ok());
    let counting = before.as_ref().is_none_or(|c| c.tip != tip.to_string());
    let mut answer = serde_json::to_value(before.as_ref().map(Counted::about).unwrap_or_else(|| Counted::default().about())).map_err(|e| e.to_string())?;
    answer["commit"] = json!(before.as_ref().map(|c| c.tip.as_str()));
    answer["counting"] = json!(counting);
    if counting && COUNTING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(file.clone()) {
        let bare = bare.to_path_buf();
        std::thread::spawn(move || {
            if let Err(e) = count(&bare, tip, before, &file) {
                eprintln!("git: not counted: {e}");
            }
            if let Some(going) = COUNTING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                going.remove(&file);
            }
        });
    }
    Ok(answer)
}

fn count(bare: &Path, tip: commonty_git_view::ObjectId, before: Option<Counted>, file: &Path) -> Result<(), String> {
    // the copy stays while it is read
    let _use = crate::mirrors::using();
    let repo = Repo::open(bare).map_err(|e| e.to_string())?;
    let counted = repo.count(tip, before, MOST).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(&counted).map_err(|e| e.to_string())?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let new = file.with_extension("new");
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, file)).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn git(dir: &Path, args: &[&str]) {
        let o = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=Ann", "-c", "user.email=ann@example.invalid"]).args(args).env("HOME", dir).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }

    #[test]
    fn a_page_is_answered_at_once_and_the_count_follows() {
        let t = tempfile::tempdir().unwrap();
        let (work, kept) = (t.path().join("work"), t.path().join("kept"));
        std::fs::create_dir(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("a.rs"), "fn a() {}\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "one"]);
        let ask = || about(&work.join(".git"), &kept, None, "main").unwrap();
        let counted = || {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                let a = ask();
                if a["counting"] == false {
                    return a;
                }
                assert!(Instant::now() < until, "never counted: {a}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // nothing kept: nothing to show yet, and it says it is counting
        let first = ask();
        assert_eq!((&first["commits"], &first["counting"]), (&json!(0), &json!(true)));
        assert_eq!(counted()["commits"], 1);
        // a new commit: the kept count shows while the new one is counted
        git(&work, &["commit", "-qm", "two", "--allow-empty"]);
        let meanwhile = ask();
        assert_eq!((&meanwhile["commits"], &meanwhile["counting"]), (&json!(1), &json!(true)));
        assert_eq!(counted()["commits"], 2);
    }
}
