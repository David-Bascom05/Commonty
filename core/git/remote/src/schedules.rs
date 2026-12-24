// The default branch's `on: schedule` lines (git.md, Programs), run by
// whichever of the owner's devices is looking when one comes due. When the
// last ones ran is kept with the repository, so another device does not run
// them again. A time no device saw is run once, late, not once per time missed

use crate::app::Local;
use crate::area::{Area, Private};
use crate::dispatch::{due_schedules, workflow_files};
use crate::gitcli::Git;
use crate::repo;
use crate::storage::Storage;
use commonty_ci_workflow::event::Repo;

const AT: &str = "ci-settings/schedule-at";

fn ran(c: &mut dyn Storage, repo: &str) -> Option<u64> {
    std::str::from_utf8(&Private::new(c, repo).get(AT).ok()?).ok()?.parse().ok()
}

fn keep(c: &mut dyn Storage, repo: &str, now: u64) -> Result<(), String> {
    Private::new(c, repo).put_all(None, &[(AT.into(), now.to_string().into_bytes())])?;
    c.sync()
}

/// Queues what came due by `now`; how many jobs that made
pub fn tick(c: &mut dyn Storage, local: &Local, name: &str, now: u64) -> Result<usize, String> {
    let meta = repo::locate(c, name).0.map(|(_, m)| m).ok_or("no such repository")?;
    let (l, _) = local.fill(c, name)?;
    let Some(target) = l.target(&format!("refs/heads/{}", meta.default_branch)) else { return Ok(0) };
    let bare = local.bare(name);
    let head = Git::at(&bare).rev_parse(&format!("{target}^{{commit}}"))?;
    let folder = commonty_ci_workflow::Settings::default().folder;
    let files = workflow_files(&bare, &head, &folder)?;
    let scheduled = files.iter().any(|(path, bytes)| commonty_ci_workflow::workflow::parse(path, bytes).is_ok_and(|w| w.trigger("schedule").is_some()));
    if !scheduled {
        return Ok(0);
    }
    let r = Repo { owner: local.username.clone(), name: name.into(), default_branch: meta.default_branch.clone(), public: meta.public };
    let due = |since: u64| due_schedules(&r, &head, &files, since, now);
    match ran(c, name) {
        // a schedule seen for the first time runs from now on
        None => return keep(c, name, now).map(|_| 0),
        Some(since) if due(since).is_empty() => return Ok(0),
        Some(_) => {}
    }
    // another device may have run them: asked again of a fresh look, and
    // said before anything is queued
    c.sync()?;
    let events = ran(c, name).map(due).unwrap_or_default();
    if events.is_empty() {
        return Ok(0);
    }
    keep(c, name, now)?;
    // a new failure of this commit is said again
    crate::dispatch::Queue::at(&local.dir).runs().forget(name, &head)?;
    crate::queue::raise_events(c, local, name, &r, &bare, events, None)
}
