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
    // whose key this is (the storage key), as the same log says
    fn name_of(&self, key: &Key) -> Option<String>;
    // the key the counter of issue numbers signs with (None: not known here,
    // and then no issue's number can be checked and none is shown)
    fn names_key(&self) -> Option<Key> {
        self.log().and_then(|l| l.names_key)
    }
    // the names log as checked, for access records (None: not known here)
    fn log(&self) -> Option<&Checked> {
        None
    }
}

// the names log as the box checked it: the fleet's key and admin keys, its
// records, and the state they make
pub struct Checked {
    pub fleet: Key,
    // the users Worker's names key (fleet.json usersNamesKey): access record
    // changes count only with its signature on their place
    pub names_key: Option<Key>,
    pub admins: Vec<String>,
    pub records: Vec<commonty_accounts::worker::wire::Record>,
    pub state: commonty_accounts::worker::service::State,
}

// The users Worker's log, checked here whole (the client's check_log), so a
// lying Worker cannot give a name to another key.
pub struct Log {
    users: commonty_accounts::users::Users,
    roots: BTreeMap<String, Key>,
    names: BTreeMap<Key, String>,
    admins: Vec<String>,
    names_key: Option<Key>,
    checked: Option<Checked>,
}

impl Log {
    pub fn new(url: &str, owner: Key, admins: Vec<String>, names_key: Option<Key>) -> Log {
        Log {
            users: commonty_accounts::users::Users::http(url, owner, admins.clone()),
            roots: BTreeMap::new(),
            names: BTreeMap::new(),
            admins,
            names_key,
            checked: None,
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
                self.names = roots.iter().map(|(n, k)| (*k, n.clone())).collect();
                self.roots = roots;
                self.checked = Some(Checked {
                    fleet: self.users.owner(),
                    names_key: self.names_key,
                    admins: self.admins.clone(),
                    records: self.users.records(),
                    state: st,
                });
            }
            Err(e) => eprintln!("commonty-git-box: the names log: {e}"),
        }
    }
    fn root_of(&self, username: &str) -> Option<Key> {
        self.roots.get(username).copied()
    }
    fn name_of(&self, key: &Key) -> Option<String> {
        self.names.get(key).cloned()
    }
    fn log(&self) -> Option<&Checked> {
        self.checked.as_ref()
    }
}

// A file of "username owner-key" lines: tests, and a fleet without the
// users Worker. A line "names-key: <key>" gives the counter's key.
pub struct File {
    pub path: PathBuf,
    roots: BTreeMap<String, Key>,
}

// never a username: those have no ':'
const NAMES_KEY: &str = "names-key:";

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
    fn name_of(&self, key: &Key) -> Option<String> {
        self.roots.iter().find(|(n, k)| *k == key && *n != NAMES_KEY).map(|(n, _)| n.clone())
    }
    fn names_key(&self) -> Option<Key> {
        self.roots.get(NAMES_KEY).copied()
    }
}
