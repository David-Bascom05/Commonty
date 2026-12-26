//! A box's git service (docs/design/git.md): public repositories, which
//! owners' devices put in their spaces in the clear, served read-only to
//! anyone: git's smart HTTP for cloning, the pages' JSON API, and search.
//! Only tips the owner's devices signed are served, and never an older one
//! than the box has served.

pub mod access;
pub mod bundle;
pub mod http;
pub mod registry;
pub mod names;
pub mod pages;
pub mod public;
pub mod scan;
pub mod talk;

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    // the piece store the storage server keeps
    pub data: PathBuf,
    // this service's own folder: records kept, repositories, the index
    pub state: PathBuf,
    pub listen: String,
    // how its clone addresses start
    #[serde(default = "default_url")]
    pub public_url: String,
    // seconds between looks at the piece store
    #[serde(default = "default_every")]
    pub every: u64,
    // whose usernames are whose: the users Worker's log, or a file
    pub users_url: Option<String>,
    pub users_owner: Option<String>,
    #[serde(default)]
    pub admin_keys: Vec<String>,
    pub names_file: Option<PathBuf>,
    // the users Worker's names key (fleet.json usersNamesKey), hex: access
    // records of organisations' repositories are taken only under it
    #[serde(default)]
    pub users_names_key: Option<String>,
    // the site's page and files: site/git.html is the page, the rest under /_/
    #[serde(default)]
    pub site: Option<PathBuf>,
    // the controller's key (fleet.json controlKey): statements of who owns a
    // check's runner verify only against it (commonty_git::checks)
    #[serde(default)]
    pub control_key: Option<String>,
}

fn default_url() -> String {
    "https://git.commonty.org".into()
}

fn default_every() -> u64 {
    30
}

impl Config {
    pub fn names(&self) -> Result<Box<dyn names::Names>, String> {
        match (&self.users_url, &self.users_owner, &self.names_file) {
            (Some(url), Some(owner), _) => {
                let owner = commonty_git::record::unhex32(owner).ok_or("users_owner is a key")?;
                let names_key = match &self.users_names_key {
                    Some(k) => Some(commonty_git::record::unhex32(k).ok_or("users_names_key is a key")?),
                    None => None,
                };
                Ok(Box::new(names::Log::new(url, owner, self.admin_keys.clone(), names_key)))
            }
            (_, _, Some(f)) => Ok(Box::new(names::File::new(f.clone()))),
            _ => Err("no names: set users_url and users_owner, or names_file".into()),
        }
    }
}
