//! What the `commonty` command asks with a key (docs/design/git.md, Programs):
//! its own requests, framed as to the app, each let through only by the right
//! it needs. Whatever is not named here no key does: merging and approving,
//! secrets, deleting or showing a repository, another member's.

use crate::server::{answer, aside, said, scratch, taken, Call, No, Owner, Served};
use axum::body::Body;
use axum::http::{header::CONTENT_LENGTH, StatusCode};
use axum::response::Response;
use commonty_accounts_limited::services::Repository as Action;
use commonty_agent::frame::{self, Frame};
use commonty_agent::keyed::Answered;
use commonty_agent::proto::{Answer, Request, Risk, MOST_JSON};
use commonty_agent::server::Reply;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::Arc;

/// The repository a request names, the right it needs, and the branch.
fn needs(req: &Request) -> Option<(String, Action, String)> {
    use Request::*;
    let (repo, action) = match req {
        GitReleases { repo } | GitReleaseDownload { repo, .. } | GitPackages { repo } | GitPackageDownload { repo, .. }
        | GitRuns { repo } | GitChecks { repo, .. } | GitWorkflows { repo, .. } | GitRunOutput { repo, .. } => (repo, Action::Fetch),
        // a release's files go up first, as objects of the repository
        GitLfsUpload { repo, .. } | GitReleasePublish { repo, .. } | GitReleaseDelete { repo, .. } => (repo, Action::Release),
        GitPackagePublish { repo, .. } | GitPackageDelete { repo, .. } => (repo, Action::Package),
        GitRunWorkflow { repo, .. } | GitRerun { repo, .. } => (repo, Action::Workflow),
        GitTalk { action } => return talk(action),
        _ => return None,
    };
    Some((repo.clone(), action, String::new()))
}

// an issue's or pull request's request, as the app's own screens word it
fn talk(a: &serde_json::Value) -> Option<(String, Action, String)> {
    let s = |k: &str| a.get(k).and_then(serde_json::Value::as_str);
    // the key's repositories are this account's own
    if a.get("owner").is_some() {
        return None;
    }
    let mut part = String::new();
    let action = match s("do")? {
        "issues" | "issue" | "pullDiff" => Action::Fetch,
        "newIssue" | "comment" | "lineComment" => Action::Comment,
        "review" if matches!(s("verdict"), Some("comment" | "changes")) => Action::Comment,
        "newPull" => {
            part = s("head")?.to_string();
            Action::OpenPull
        }
        "setIssue" => Action::Edit,
        _ => return None,
    };
    Some((s("repo")?.to_string(), action, part))
}

// the answer as the command reads it: an answer frame, then the bytes
fn framed(owner: &dyn Owner, answer_: Answer, streams: Vec<Box<dyn Read + Send>>) -> Result<Response, No> {
    let out = scratch(owner)?;
    let e = |e: std::io::Error| e.to_string();
    let mut file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(out.path()).map_err(e)?;
    frame::answer(&mut file, &answer_).map_err(e)?;
    for mut s in streams {
        frame::send_data(&mut file, &mut s).map_err(e)?;
    }
    let length = file.metadata().map_err(e)?.len();
    file.rewind().map_err(e)?;
    let mut r = answer(Answered::KIND, out.sent(file));
    r.headers_mut().insert(CONTENT_LENGTH, length.into());
    Ok(r)
}

fn run(served: Arc<Served>, id: String, body: &Path) -> Result<Response, No> {
    let owner = served.owner();
    let e = |e: std::io::Error| e.to_string();
    let bad = |what: &str| said(StatusCode::BAD_REQUEST, what);
    let mut r = std::fs::File::open(body).map_err(e)?;
    let req: Request = match frame::read(&mut r, MOST_JSON) {
        Ok(Frame::Json(b)) => serde_json::from_slice(&b).map_err(|_| bad("not a request"))?,
        _ => return Err(bad("not a request")),
    };
    let refuse = |why: String| framed(owner.as_ref(), Answer::Error(why), Vec::new());
    if let Err(why) = req.check() {
        return refuse(why);
    }
    let Some((repo, action, part)) = needs(&req) else { return refuse("a key cannot do this".into()) };
    let input = match req.input() {
        Some(size) => {
            let file = scratch(owner.as_ref())?;
            let mut to = std::fs::File::create(file.path()).map_err(e)?;
            if !matches!(frame::take_data(&mut r, &mut to, size), Ok(n) if n == size) {
                return Err(bad("the input ended early"));
            }
            Some(file)
        }
        None => None,
    };
    let call = Call::new(served.clone(), id, repo)?;
    let size = req.input().unwrap_or(0);
    if !call.may(Action::Fetch, "", 0) || !call.may(action, &part, size) {
        return refuse(format!("this key may not: {}", commonty_accounts_limited::services::Actions::def(action).label));
    }
    // the one thing asked about that a key's right answers
    let mut confirm = |risk: Risk| Ok(matches!(risk, Risk::DeleteRelease { .. } | Risk::DeletePackage { .. }));
    match owner.handle(req, input.as_ref().map(|f| f.path()), &mut confirm) {
        Ok(Reply::Json(v)) => framed(owner.as_ref(), Answer::Ok(v), Vec::new()),
        Ok(Reply::Then(v, streams)) => framed(owner.as_ref(), Answer::Ok(v), streams),
        Ok(Reply::Pipe(..)) => refuse("a key cannot do this".into()),
        Err(why) => refuse(why),
    }
}

/// One request of the command's with the key `id`
pub(crate) async fn asked(served: Arc<Served>, id: String, body: Body) -> Result<Response, No> {
    let sent = scratch(served.owner().as_ref())?;
    taken(body, sent.path()).await?;
    aside(move || run(served, id, sent.path())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_key_does_only_what_is_named_for_a_right() {
        let right = |v: serde_json::Value| needs(&Request::GitTalk { action: v }).map(|n| n.1);
        assert_eq!(right(json!({ "do": "comment", "repo": "a", "number": 1, "text": "x" })), Some(Action::Comment));
        assert_eq!(right(json!({ "do": "review", "repo": "a", "number": 1, "verdict": "changes" })), Some(Action::Comment));
        for refused in [
            json!({ "do": "review", "repo": "a", "number": 1, "verdict": "approve" }),
            json!({ "do": "merge", "repo": "a", "number": 1, "method": "merge" }),
            json!({ "do": "queue", "repo": "a", "number": 1, "on": true }),
            json!({ "do": "comment", "repo": "a", "number": 1, "text": "x", "owner": "bob" }),
        ] {
            assert_eq!(right(refused.clone()), None, "{refused}");
        }
        for refused in [Request::GitRepos, Request::GitDelete { repo: "a".into() }, Request::GitPublic { repo: "a".into() },
            Request::GitSecrets { repo: "a".into() }, Request::GitRunDelete { repo: "a".into(), run: "1f".into() }] {
            assert!(needs(&refused).is_none(), "{refused:?}");
        }
    }
}
