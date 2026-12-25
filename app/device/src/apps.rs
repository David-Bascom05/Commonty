//! Settings, Apps (docs/design/app.md, Apps). The person's choice is a
//! file in the account's own storage (core's apps.rs), sealed like any
//! other and synced to every device; this device keeps a copy in its
//! settings so Home draws from it at once. A change is kept here first and
//! written behind; each sync merges the two, the later choice per app
use crate::device::{now, Device};
use commonty_app_core::apps::{self, Choice, Choices, FILE};
use commonty_storage::Client;
use serde_json::{json, Value};

/// The storage's copy and `mine` made one, saved to storage when it changed;
/// a copy that cannot be read now is left as it is
fn store_apps(client: &mut Client, mine: &Choices) -> Result<Choices, String> {
    let stored = match client.resolve(FILE) {
        Err(commonty_storage::Error::NotFound(_)) => Choices::new(),
        Err(e) => return Err(e.to_string()),
        Ok(_) => apps::parse(&client.get(FILE).map_err(|e| e.to_string())?, now()),
    };
    let merged = apps::merge(&stored, mine);
    if merged != stored {
        client.put(FILE, &apps::bytes(&merged)).map_err(|e| e.to_string())?;
        client.save().map_err(|e| e.to_string())?;
    }
    Ok(merged)
}

/// The same for Home's order: the later of the two kept in storage
fn store_order(client: &mut Client, mine: &apps::Order) -> Result<apps::Order, String> {
    let stored = match client.resolve(apps::ORDER_FILE) {
        Err(commonty_storage::Error::NotFound(_)) => apps::Order::default(),
        Err(e) => return Err(e.to_string()),
        Ok(_) => apps::parse_order(&client.get(apps::ORDER_FILE).map_err(|e| e.to_string())?, now()),
    };
    let merged = apps::merge_order(&stored, mine);
    if merged != stored {
        client.put(apps::ORDER_FILE, &apps::order_bytes(&merged)).map_err(|e| e.to_string())?;
        client.save().map_err(|e| e.to_string())?;
    }
    Ok(merged)
}

impl Device {
    /// Whether an app is on for this account: its background work runs
    /// only then (Mail's on phones, so far)
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn app_on(&self, app: &str) -> bool {
        apps::on(&self.settings().apps, app)
    }

    /// During a sync: the storage's copy and this device's made one, kept
    /// on both. A copy that cannot be read now is left for the next sync
    pub fn sync_apps(&self, client: &mut Client) {
        if let Err(e) = store_apps(client, &self.settings().apps).and_then(|merged| self.keep_apps(merged)) {
            eprintln!("apps: left for the next sync: {e}");
        }
        if let Err(e) = store_order(client, &self.settings().home_order).and_then(|merged| self.keep_order(merged)) {
            eprintln!("Home's order: left for the next sync: {e}");
        }
    }

    /// The window's `apps` command: read, set, stop
    pub fn apps(&self, action: &Value) -> Result<Value, String> {
        let app = || -> Result<String, String> {
            let a = action["app"].as_str().unwrap_or_default();
            if !apps::known(a) {
                return Err(format!("no app {a:?}"));
            }
            Ok(a.to_string())
        };
        match action["do"].as_str() {
            Some("read") => Ok(json!({ "apps": self.settings().apps, "homeOrder": self.settings().home_order, "running": self.running() })),
            // Home's apps arranged: into storage now and kept here; here
            // alone while a sync has the client, which stores it. Busy, and
            // nothing changed, when another call does not give it back
            Some("order") => {
                let keys: Vec<String> = serde_json::from_value(action["keys"].clone()).map_err(|_| "keys are the apps in order")?;
                if keys.len() > apps::APPS.len() * 2 {
                    return Err("more apps than there are".into());
                }
                let mine = apps::merge_order(&self.settings().home_order, &apps::order_of(&keys, now()));
                let kept = match self.with_client_away_soon(|c| store_order(c, &mine))? {
                    Some(Ok(merged)) => merged,
                    Some(Err(e)) => {
                        eprintln!("Home's order: kept here, saved at the next sync: {e}");
                        mine
                    }
                    None => {
                        eprintln!("Home's order: kept here, saved at the next sync");
                        mine
                    }
                };
                // another change may have been kept while this one waited
                self.keep_order(apps::merge_order(&self.settings().home_order, &kept))?;
                Ok(json!({ "homeOrder": self.settings().home_order }))
            }
            Some("set") => {
                let (app, on) = (app()?, action["on"].as_bool().ok_or("on is yes or no")?);
                let mine = apps::merge(&self.settings().apps, &[(app, Choice { on, at: now() })].into());
                // into storage now, the client out of the state so the
                // window's status never waits; else the next sync does it
                let kept = match self.with_client_away_soon(|c| store_apps(c, &mine))? {
                    Some(Ok(merged)) => merged,
                    Some(Err(e)) => {
                        eprintln!("apps: kept here, saved at the next sync: {e}");
                        mine
                    }
                    None => {
                        eprintln!("apps: kept here, saved at the next sync");
                        mine
                    }
                };
                self.keep_apps(apps::merge(&self.settings().apps, &kept))?;
                Ok(json!({ "apps": self.settings().apps }))
            }
            Some("stop") => {
                let (app, ids) = (app()?, serde_json::from_value::<Vec<String>>(action["ids"].clone()).map_err(|_| "ids are what to stop")?);
                crate::hooks::stop_running(self, &app, &ids)?;
                Ok(json!({}))
            }
            _ => Err("not an apps action".into()),
        }
    }

    /// What is still running for each app, which turning it off may stop.
    /// Games reports its running servers; Computers and Sites theirs once
    /// they are built (compute.md); the others run nothing of their own
    fn running(&self) -> Value {
        Value::Object(crate::hooks::running(self))
    }
}
