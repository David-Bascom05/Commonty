//! Settings, Apps (docs/design/app.md, Apps). The person's choice is a
//! file in the account's own storage (core's apps.rs), sealed like any
//! other and synced to every device; this device keeps a copy in its
//! settings so Home draws from it at once. A change is kept here first and
//! written behind; each sync merges the two, the later choice per app. An
//! organisation's choice for its space is the same file in its shared
//! space, changed only by someone with Manage on everything there
use crate::device::{now, Device};
use commonty_app_core::apps::{self, Choice, Choices, FILE};
use commonty_app_core::org::{key_ok, Org};
use commonty_accounts_worker::content::Namespace;
use commonty_storage::Client;
use serde_json::{json, Value};

/// The storage's copy and `mine` made one, saved to storage when it changed;
/// a copy that cannot be read now is left as it is
fn store_apps(client: &mut Client, mine: &Choices) -> Result<Choices, String> {
    let stored = match client.resolve(FILE) {
        Err(commonty_storage::Error::NotFound(_)) => Choices::new(),
        Err(e) => return Err(e.to_string()),
        Ok(_) => apps::parse(&client.get(FILE).map_err(|e| e.to_string())?),
    };
    let merged = apps::merge(&stored, mine);
    if merged != stored {
        client.put(FILE, &apps::bytes(&merged)).map_err(|e| e.to_string())?;
        client.save().map_err(|e| e.to_string())?;
    }
    Ok(merged)
}

impl Device {
    /// Whether an app is on for this account: its background work runs
    /// only then
    pub(crate) fn app_on(&self, app: &str) -> bool {
        apps::on(&self.settings().apps, app)
    }

    /// During a sync: the storage's copy and this device's made one, kept
    /// on both. A copy that cannot be read now is left for the next sync
    pub(crate) fn sync_apps(&self, client: &mut Client) {
        if let Err(e) = store_apps(client, &self.settings().apps).and_then(|merged| self.keep_apps(merged)) {
            eprintln!("apps: left for the next sync: {e}");
        }
    }

    /// The window's `apps` command: read, set (for the person, or a space)
    pub fn apps(&self, action: &Value) -> Result<Value, String> {
        let app = || -> Result<String, String> {
            let a = action["app"].as_str().unwrap_or_default();
            if !apps::known(a) {
                return Err(format!("no app {a:?}"));
            }
            Ok(a.to_string())
        };
        let space = || -> Result<String, String> {
            let s = action["space"].as_str().unwrap_or_default();
            if !key_ok(s) {
                return Err("a space is an organisation's record".into());
            }
            Ok(s.to_string())
        };
        match action["do"].as_str() {
            Some("read") => Ok(json!({ "apps": self.settings().apps, "running": self.running() })),
            Some("set") => {
                let (app, on) = (app()?, action["on"].as_bool().ok_or("on is yes or no")?);
                let mine = apps::merge(&self.settings().apps, &[(app, Choice { on, at: now() })].into());
                self.keep_apps(mine.clone())?;
                // into storage now, the client out of the state so the
                // window's status never waits; else the next sync does it
                match self.with_client_away(|c| store_apps(c, &mine)) {
                    Some(Ok(merged)) => self.keep_apps(merged)?,
                    Some(Err(e)) => eprintln!("apps: kept here, saved at the next sync: {e}"),
                    None => eprintln!("apps: kept here, saved at the next sync"),
                }
                Ok(json!({ "apps": self.settings().apps }))
            }
            Some("space") => Ok(json!({ "apps": self.space_apps(&space()?)? })),
            Some("setSpace") => {
                let (id, app, on) = (space()?, app()?, action["on"].as_bool().ok_or("on is yes or no")?);
                let v = self.org(&Org::Read { id: id.clone() })?;
                if v["can"]["apps"] != true {
                    return Err("only someone who manages the whole organisation changes its apps".into());
                }
                let merged = apps::merge(&self.space_apps(&id)?, &[(app, Choice { on, at: now() })].into());
                self.shared_save_file(&id, FILE, &apps::bytes(&merged))?;
                Ok(json!({ "apps": merged }))
            }
            Some("stop") => Err(format!("nothing of {} is running", app()?)),
            _ => Err("not an apps action".into()),
        }
    }

    /// What is still running for each app, which turning it off may stop.
    /// Games, Computers and Sites report theirs once they are built
    /// (games.md, compute.md); the others run nothing of their own
    fn running(&self) -> Value {
        json!({})
    }

    /// An organisation's apps for its space, from its shared space
    fn space_apps(&self, record: &str) -> Result<Choices, String> {
        let Some(t) = self.shared_things(record)?.into_iter().find(|t| t.name == FILE) else {
            return Ok(Choices::new());
        };
        let thing = t.namespace.ok_or("missing shared namespace")?;
        let namespace = Namespace { record: record.into(), service: "files".into(), thing };
        self.with_shared(namespace, false, |content| Ok(apps::parse(&content.get(FILE)?)))
    }
}
