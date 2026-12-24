//! Git for programs that hold a limited key (docs/design/git.md, Programs):
//! stock git over HTTP on this computer's loopback. A key names its
//! repositories and what it may do with them; this computer checks it and
//! writes with its own key, as for the `git` command.

pub mod server;

pub use commonty_git::limited::{door, give_id, grant, id_of, may, part, thing, May, MOST_PUSH};
