//! What the controller says of Git and of computers (docs/design/uptime.md):
//! whether its state loads, and whether any instance is ready to serve the
//! public Git site. No box, count or address is in the answer

use commonty_status::{computers, git, Error, ErrorOf};

/// The Git operation a visit to the site is, or none
pub fn git_op(path_and_query: &str) -> Option<git::Op> {
    if path_and_query.contains("git-receive-pack") {
        Some(git::Op::Push)
    } else if path_and_query.contains("git-upload-pack") {
        Some(git::Op::Fetch)
    } else {
        None
    }
}

/// What the controller's object found. `ready` is whether an instance can
/// serve the Git site, or `None` with no such site declared
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub ready: Option<bool>,
}

/// The errors of each, from what the object found; `None`: its state did not
/// load
pub fn errors(found: Option<Found>) -> (Vec<ErrorOf<git::Svc>>, Vec<ErrorOf<computers::Svc>>) {
    match found {
        None => (
            vec![Error::Own(git::Own::DatabaseUnreachable)],
            vec![Error::Own(computers::Own::DatabaseUnreachable)],
        ),
        Some(Found { ready: Some(false) }) => (vec![Error::Own(git::Own::RepositoryUnreachable)], Vec::new()),
        Some(_) => (Vec::new(), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_is_down_with_no_instance_to_serve_it_and_both_with_no_state() {
        assert_eq!(errors(Some(Found { ready: Some(true) })), (vec![], vec![]));
        assert_eq!(errors(Some(Found { ready: None })), (vec![], vec![]));
        assert_eq!(errors(Some(Found { ready: Some(false) })).0, [Error::Own(git::Own::RepositoryUnreachable)]);
        let (g, c) = errors(None);
        assert_eq!((g.len(), c.len()), (1, 1));
        assert_eq!(git_op("/david/x.git/info/refs?service=git-receive-pack"), Some(git::Op::Push));
        assert_eq!(git_op("/david/x.git/git-upload-pack"), Some(git::Op::Fetch));
        assert_eq!(git_op("/david/x"), None);
    }
}
