//! Who answers a site's visitors, as the member's device sees it. Deploying
//! knows only this: the members' boxes are one [`Host`], a test's is another.

use crate::record::{Live, Signed};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum Told {
    Yes,
    /// It lacks this deployment: give it that, then say again.
    Missing(String),
    /// It has a later word than this one, or does not take the site.
    No,
}

pub trait Host {
    /// Keeps a deployment and its bundle, for a record to name. Giving it
    /// again changes nothing.
    fn give(&self, site: &str, deployment: &Signed, bundle: &Path) -> Result<(), String>;
    /// Shows visitors what the record says from now on.
    fn show(&self, site: &str, live: &Signed) -> Result<Told, String>;
}

/// Brings a kept deployment and its bundle by the deployment's id.
pub type Fetch<'a> = dyn FnMut(&str) -> Result<(Signed, PathBuf), String> + 'a;

/// Tells `host` what is live, and gives it whatever it says it lacks.
pub fn bring(
    host: &dyn Host,
    live: &Live,
    signed: &Signed,
    fetch: &mut Fetch,
) -> Result<(), String> {
    let mut given = std::collections::HashSet::new();
    loop {
        match host.show(&live.site, signed)? {
            Told::Yes => return Ok(()),
            Told::No => return Err("a later change is already shown".into()),
            Told::Missing(id) => {
                if !live.names(&id) || !given.insert(id.clone()) {
                    return Err("it asks for a deployment the site does not have, or again for one it got".into());
                }
                let (deployment, bundle) = fetch(&id)?;
                host.give(&live.site, &deployment, &bundle)?;
            }
        }
    }
}
