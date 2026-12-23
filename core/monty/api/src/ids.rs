//! Ids are `app.rest`, lowercase words joined by `-` and `.`, and an app may
//! publish only ids that start with its own name.

/// Namespaces no action may be published under, and request names no action
/// may map to: account actions are places only ("go to Devices"), never
/// actions (agent.md, What a program may ask; monty.md, Registration).
pub const FORBIDDEN_ACTION_NAMESPACES: &[&str] = &[
    "account",
    "manage",
    "devices",
    "passwords",
    "passkeys",
    "members",
    "invites",
    "boxes",
    "pin",
    "recovery",
];

/// App names that are not apps: connector tools are the one runtime addition
/// (`connector.<name>.<tool>`) and are not in a manifest.
pub const RESERVED_APPS: &[&str] = &["connector"];

fn word_ok(w: &str) -> bool {
    !w.is_empty()
        && w.split('-').all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

pub fn app_name_ok(app: &str, max: usize) -> bool {
    app.len() <= max.min(24)
        && app
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_lowercase())
        && word_ok(app)
}

/// `files.trash`, `git.add-repo-tour`, `settings.apps.games`.
pub fn id_ok(id: &str, max: usize) -> bool {
    id.len() <= max && id.contains('.') && id.split('.').all(word_ok)
}

/// The app part of an id.
pub fn namespace(id: &str) -> &str {
    id.split('.').next().unwrap_or("")
}

pub fn in_namespace(id: &str, app: &str) -> bool {
    id.len() > app.len() + 1 && id.starts_with(app) && id.as_bytes()[app.len()] == b'.'
}

pub fn forbidden_action(id_or_request: &str) -> bool {
    FORBIDDEN_ACTION_NAMESPACES.contains(&namespace(id_or_request))
}

/// A screen route: lowercase path segments, nothing that is a URL or climbs.
pub fn route_ok(screen: &str) -> bool {
    !screen.is_empty() && screen.len() <= 128 && screen.split('/').all(word_ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(id_ok("files.trash", 64));
        assert!(id_ok("settings.apps.games", 64));
        assert!(!id_ok("files", 64));
        assert!(!id_ok("Files.trash", 64));
        assert!(!id_ok("files..trash", 64));
        assert!(!id_ok("files.-x", 64));
        assert!(!id_ok("files.tr ash", 64));
        assert!(!id_ok(&format!("files.{}", "a".repeat(80)), 64));
        assert!(in_namespace("files.trash", "files"));
        assert!(!in_namespace("filesx.trash", "files"));
        assert!(!in_namespace("files.", "files"));
    }

    #[test]
    fn routes() {
        assert!(route_ok("files/trash"));
        assert!(!route_ok("https://evil/x"));
        assert!(!route_ok("../x"));
        assert!(!route_ok("/x"));
        assert!(!route_ok("a//b"));
    }
}
