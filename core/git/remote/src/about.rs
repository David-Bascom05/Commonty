//! What a repository's front page says beside its files (docs/design/git.md,
//! Pages): languages, contributors and the days it was worked on. The count of a history is kept beside
//! the local copy and carried on behind the page, which never waits for it

use commonty_git_view::{Counted, ObjectId, Repo};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

// the newest commits counted; the page says when a history is longer
const MOST: usize = 200_000;

// the days said: a calendar of 53 weeks, and what a time zone may add
const DAYS: i64 = 53 * 7 + 2;

/// The days of `days` a year's calendar shows, up to `now` in seconds
pub fn last_year(days: &[(i64, usize)], now: i64) -> Vec<(i64, usize)> {
    let today = now.div_euclid(86_400);
    days.iter().copied().filter(|(d, _)| *d > today - DAYS && *d <= today + 1).collect()
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// the commit `reference` is at, the file its count is kept in, and the count
// kept there
fn kept_count(bare: &Path, kept: &Path, reference: Option<&str>, default_branch: &str) -> Result<(ObjectId, PathBuf, Option<Counted>), String> {
    let repo = Repo::open(bare).map_err(|e| e.to_string())?;
    let (name, tip) = repo.resolve(reference, default_branch).map_err(|e| e.to_string())?;
    let hash: String = Sha256::digest(name.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    let file = kept.join(format!("about-{hash}.json"));
    // one that does not parse (an older app's) is counted again
    let bytes = commonty_storage::kept::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((tip, file, bytes.and_then(|b| serde_json::from_slice(&b).ok())))
}

/// What is kept of `reference`, at once: `counting` true while there is a
/// newer commit to count (`count` does it, behind the page)
pub(crate) fn about(bare: &Path, kept: &Path, reference: Option<&str>, default_branch: &str) -> Result<Value, String> {
    let (tip, _, before) = kept_count(bare, kept, reference, default_branch)?;
    let tip = tip.to_string();
    let counting = before.as_ref().is_none_or(|c| c.tip != tip);
    let mut said = before.as_ref().map(Counted::about).unwrap_or_else(|| Counted::default().about());
    said.days = last_year(&said.days, now());
    let mut answer = serde_json::to_value(said).map_err(|e| e.to_string())?;
    answer["commit"] = json!(before.map(|c| c.tip));
    answer["counting"] = json!(counting);
    Ok(answer)
}

/// Counts `reference` on from what is kept, and keeps that
pub(crate) fn count(bare: &Path, kept: &Path, reference: Option<&str>, default_branch: &str) -> Result<(), String> {
    // the copy stays while it is read
    let _use = crate::mirrors::using();
    let held = crate::whole::held(kept)?;
    let (tip, file, before) = kept_count(bare, kept, reference, default_branch)?;
    let hex = tip.to_string();
    if before.as_ref().is_some_and(|c| c.tip == hex) {
        return Ok(());
    }
    let repo = Repo::open(bare).map_err(|e| e.to_string())?;
    let counted = repo.count(tip, before, MOST).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(&counted).map_err(|e| e.to_string())?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // more came in meanwhile: this is not a count of it, and the next asks again
    if crate::whole::held(kept)? != held {
        return Ok(());
    }
    let new = file.with_extension("new");
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, &file)).map_err(|e| format!("{}: {e}", file.display()))?;
    if crate::whole::held(kept)? != held {
        std::fs::remove_file(&file).or_else(gone).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(())
}

fn gone(e: std::io::Error) -> std::io::Result<()> {
    if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }
}

/// Every count kept is made again
pub(crate) fn forget(kept: &Path) -> Result<(), String> {
    let said = |e: std::io::Error| format!("{}: {e}", kept.display());
    for e in std::fs::read_dir(kept).map_err(said)? {
        let e = e.map_err(said)?;
        if e.file_name().to_str().is_some_and(|n| n.starts_with("about-") && n.ends_with(".json")) {
            std::fs::remove_file(e.path()).or_else(gone).map_err(said)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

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
            count(&work.join(".git"), &kept, None, "main").unwrap();
            let a = ask();
            assert_eq!(a["counting"], false);
            a
        };
        // nothing kept: nothing to show yet, and it says it is counting
        let first = ask();
        assert_eq!((&first["commits"], &first["counting"]), (&json!(0), &json!(true)));
        assert_eq!(counted()["commits"], 1);
        assert_eq!(ask()["days"], json!([[now().div_euclid(86_400), 1]]));
        // a new commit: the kept count shows while the new one is counted
        git(&work, &["commit", "-qm", "two", "--allow-empty"]);
        let meanwhile = ask();
        assert_eq!((&meanwhile["commits"], &meanwhile["counting"]), (&json!(1), &json!(true)));
        assert_eq!(counted()["commits"], 2);
        assert_eq!(ask()["days"][0][1], 2);
        // a count an older app kept says no days: counted again
        let file = std::fs::read_dir(&kept).unwrap().next().unwrap().unwrap().path();
        let mut old: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("days").unwrap();
        std::fs::write(&file, old.to_string()).unwrap();
        assert_eq!(ask()["counting"], true);
        assert_eq!(counted()["days"][0][1], 2);
    }

    #[test]
    fn a_year_of_days_is_said() {
        let today = 20_000;
        let days = [(1, 9), (today - DAYS, 1), (today - DAYS + 1, 2), (today, 3), (today + 1, 4), (today + 2, 5)];
        assert_eq!(last_year(&days, today * 86_400 + 5), [(today - DAYS + 1, 2), (today, 3), (today + 1, 4)]);
    }
}
