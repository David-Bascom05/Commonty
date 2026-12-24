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
// random, kept with the repository: in a run's name, so only the owner's
// devices can name it (control keeps public jobs by name, for everyone)
const KEY: &str = "ci-settings/schedule-key";

fn ran(c: &mut dyn Storage, repo: &str) -> Option<u64> {
    std::str::from_utf8(&Private::new(c, repo).get(AT).ok()?).ok()?.parse().ok()
}

fn key(c: &mut dyn Storage, repo: &str) -> Option<String> {
    String::from_utf8(Private::new(c, repo).get(KEY).ok()?).ok()
}

fn keep(c: &mut dyn Storage, repo: &str, now: u64) -> Result<(), String> {
    let mut records = vec![(AT.into(), now.to_string().into_bytes())];
    if key(c, repo).is_none() {
        let mut new = [0u8; 32];
        getrandom::getrandom(&mut new).map_err(|e| e.to_string())?;
        records.push((KEY.into(), crate::record::hex(&new).into_bytes()));
    }
    Private::new(c, repo).put_all(None, &records)?;
    c.sync()
}

// the run a cron line's due minute makes, the same whichever device names it
fn name(key: &str, repo: &str, cron: &str, minute: u64) -> String {
    crate::dispatch::job_id(repo, key, "", cron, "schedule", minute)
}

/// Queues what came due by `now`; how many jobs that made
pub fn tick(c: &mut dyn Storage, local: &Local, repo_name: &str, now: u64) -> Result<usize, String> {
    let meta = repo::locate(c, repo_name).0.map(|(_, m)| m).ok_or("no such repository")?;
    let (l, _) = local.fill(c, repo_name)?;
    let Some(target) = l.target(&format!("refs/heads/{}", meta.default_branch)) else { return Ok(0) };
    let bare = local.bare(repo_name);
    let head = Git::at(&bare).rev_parse(&format!("{target}^{{commit}}"))?;
    let folder = commonty_ci_workflow::Settings::default().folder;
    let files = workflow_files(&bare, &head, &folder)?;
    let scheduled = files.iter().any(|(path, bytes)| commonty_ci_workflow::workflow::parse(path, bytes).is_ok_and(|w| w.trigger("schedule").is_some()));
    if !scheduled {
        return Ok(0);
    }
    let r = Repo { owner: local.username.clone(), name: repo_name.into(), default_branch: meta.default_branch.clone(), public: meta.public };
    let due = |since: u64| due_schedules(&r, &head, &files, since, now);
    match ran(c, repo_name) {
        // a schedule seen for the first time runs from now on
        None => return keep(c, repo_name, now).map(|_| 0),
        Some(since) if due(since).is_empty() => return Ok(0),
        Some(_) => {}
    }
    // another device may have run them: asked again of a fresh look, and
    // said before anything is queued
    c.sync()?;
    let events = ran(c, repo_name).map(due).unwrap_or_default();
    if events.is_empty() {
        return Ok(0);
    }
    let since = ran(c, repo_name).unwrap_or(now);
    keep(c, repo_name, now)?;
    let secret = key(c, repo_name).ok_or("the schedule's key is missing")?;
    let id = format!("{}/{}", local.username, meta.rid.as_ref().map_or_else(|| repo_name.to_string(), |r| format!("{r:?}")));
    // a new failure of this commit is said again
    crate::dispatch::Queue::at(&local.dir).runs().forget(repo_name, &head)?;
    let mut jobs = 0;
    for event in events {
        let line = event.cron.clone().unwrap_or_default();
        // the latest time it came due, which two devices looking now agree on
        let minute = commonty_ci_workflow::cron::Cron::parse(&line).ok().and_then(|c| c.last(since, now)).unwrap_or(now / 60 * 60);
        let once = self::name(&secret, &id, &line, minute);
        jobs += crate::queue::raise_events(c, local, repo_name, &r, &bare, vec![event], None, Some(&once))?;
    }
    Ok(jobs)
}
