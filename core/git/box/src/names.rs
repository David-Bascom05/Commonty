// Whose a username is: the account the names log gives it, and that
// account's storage name, its first root, which names its space on the boxes
// and stays when the recovery key is replaced (accounts.md). A box serves
// owner/repo only when the repository's own record, signed by the owner's
// device, names a username whose storage name is that owner.

use commonty_git::record::{unhex32, Key};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub trait Names {
    // fetch again what may have changed; errors leave the last answer
    fn refresh(&mut self);
    fn root_of(&self, username: &str) -> Option<Key>;
}

// The users Worker's log, checked here whole (the client's check_log), so a
// lying Worker cannot give a name to another key.
pub struct Log {
    users: commonty_accounts::users::Users,
    roots: BTreeMap<String, Key>,
}

impl Log {
    pub fn new(url: &str, owner: Key, admins: Vec<String>) -> Log {
        Log {
            users: commonty_accounts::users::Users::http(url, owner, admins),
            roots: BTreeMap::new(),
        }
    }
}

impl Names for Log {
    fn refresh(&mut self) {
        match self.users.state() {
            Ok(st) => {
                let mut roots = BTreeMap::new();
                for a in &st.names.accounts {
                    let name = String::from_utf8_lossy(a.name.bytes()).into_owned();
                    // a member now (not removed), and the name its own
                    if st.member_named(&name) != Some(a.key) {
                        continue;
                    }
                    if let Some(i) = commonty_accounts_core::signin::find(&st.signin, &a.key) {
                        roots.insert(name, st.signin.accounts[i].storage);
                    }
                }
                self.roots = roots;
            }
            Err(e) => eprintln!("commonty-git-box: the names log: {e}"),
        }
    }
    fn root_of(&self, username: &str) -> Option<Key> {
        self.roots.get(username).copied()
    }
}

// A file of "username owner-key" lines: tests, and a fleet without the
// users Worker.
pub struct File {
    pub path: PathBuf,
    roots: BTreeMap<String, Key>,
}

impl File {
    pub fn new(path: PathBuf) -> File {
        File {
            path,
            roots: BTreeMap::new(),
        }
    }
}

impl Names for File {
    fn refresh(&mut self) {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        self.roots = text
            .lines()
            .filter_map(|l| {
                let (u, k) = l.trim().split_once(' ')?;
                Some((u.to_string(), unhex32(k.trim())?))
            })
            .collect();
    }
    fn root_of(&self, username: &str) -> Option<Key> {
        self.roots.get(username).copied()
    }
}
