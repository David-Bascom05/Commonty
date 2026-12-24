// What a CI job's token may be asked to do (docs/design/git.md, Job tokens):
// the job's `permissions:`, held down for code that is not the owner's.

use crate::app::Local;
use crate::dispatch::JobSpec;
use crate::gitcli::Git;
use crate::storage::Storage;
use commonty_ci_workflow::secrets::{permissions as parse, Permissions};

/// None: no token at all (a fork's pull request)
pub fn permissions(c: &mut dyn Storage, local: &Local, spec: &JobSpec) -> Result<Option<Permissions>, String> {
    if spec.fork {
        return Ok(None);
    }
    let bare = local.bare(&spec.repo);
    let of = |commit: &str| -> Result<Permissions, String> {
        let (folder, name) = spec.workflow.rsplit_once("/workflows/").ok_or("not a workflow's path")?;
        let files = crate::dispatch::workflow_files(&bare, commit, folder)?;
        let found = files.iter().find(|(f, _)| f.rsplit('/').next() == Some(name));
        // a file or job that is not there reads
        Ok(found.and_then(|(_, source)| parse(source, &spec.job_name).ok()).unwrap_or(Permissions::READ))
    };
    let Some(number) = spec.pull else {
        return match spec.event.as_str() {
            "push" | "workflow_dispatch" | "schedule" | "release" => of(&spec.commit).map(Some),
            _ => Ok(Some(Permissions::READ)),
        };
    };
    // a pull request: the rules of the branch it asks into, and writing only
    // for one the owner opened
    let h = crate::collabapp::held(c, local, &local.username, &spec.repo, false)?.ok_or("no such repository")?;
    let me = c.owner();
    let thread = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
    let base = thread.head.as_ref().map(|p| String::from_utf8_lossy(&p.base).into_owned()).ok_or("not a pull request")?;
    let tip = Git::at(&bare).rev_parse(&format!("refs/heads/{base}"))?;
    let asked = of(&tip)?;
    Ok(Some(if thread.author == me { asked } else { Permissions { contents_read: asked.contents_read, contents_write: false, pull_requests: false, issues: false, checks: false } }))
}
