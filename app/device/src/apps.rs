//! Settings, Apps (docs/design/app.md, Apps). The person's choice is a
//! file in the account's own storage (core's apps.rs), sealed like any
//! other and synced to every device; this device keeps a copy in its
//! settings so Home draws from it at once. A change is kept here first and
//! written behind; each sync merges the two, the later choice per app
use crate::device::{now, Device};
use commonty_app_core::apps::{self, Choice, Choices, FILE};
use crate::sitting::OfSitting;
use commonty_storage::{Client, VersionId};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// What was read of the files with the client free: which version, and that
type Read = BTreeMap<&'static str, (VersionId, Vec<u8>)>;

/// The storage's copy of `file`
enum Stored {
    /// none if it was never saved
    Is(Option<Vec<u8>>),
    /// only on the boxes
    ToCome,
}

/// No box is asked: what is not here is given in `read`, or still to come
fn stored(client: &Client, file: &str, read: &Read) -> Result<Stored, String> {
    let v = match client.resolve(file) {
        Err(commonty_storage::Error::NotFound(_)) => return Ok(Stored::Is(None)),
        v => v.map_err(|e| e.to_string())?,
    };
    if let Some((_, bytes)) = read.get(file).filter(|r| r.0 == v.id) {
        return Ok(Stored::Is(Some(bytes.clone())));
    }
    if !client.is_here(file) {
        return Ok(Stored::ToCome);
    }
    client.get(file).map(|b| Stored::Is(Some(b))).map_err(|e| e.to_string())
}

/// The files are being fetched from the boxes
#[derive(Default)]
struct Fetching(bool);
impl OfSitting for Fetching {
    const APP: &'static str = "apps";
}

/// The storage's copy and `mine` made one, saved to storage when it changed;
/// a copy that cannot be read now is left as it is. None while it is only on
/// the boxes
fn store_apps(client: &mut Client, mine: &Choices, read: &Read) -> Result<Option<Choices>, String> {
    let Stored::Is(is) = stored(client, FILE, read)? else { return Ok(None) };
    let stored = is.map(|b| apps::parse(&b, now())).unwrap_or_default();
    let merged = apps::merge(&stored, mine);
    if merged != stored {
        client.put(FILE, &apps::bytes(&merged)).map_err(|e| e.to_string())?;
        client.save().map_err(|e| e.to_string())?;
    }
    Ok(Some(merged))
}

/// The same for Home's order: the later of the two kept in storage
fn store_order(client: &mut Client, mine: &apps::Order, read: &Read) -> Result<Option<apps::Order>, String> {
    let Stored::Is(is) = stored(client, apps::ORDER_FILE, read)? else { return Ok(None) };
    let stored = is.map(|b| apps::parse_order(&b, now())).unwrap_or_default();
    let merged = apps::merge_order(&stored, mine);
    if merged != stored {
        client.put(apps::ORDER_FILE, &apps::order_bytes(&merged)).map_err(|e| e.to_string())?;
        client.save().map_err(|e| e.to_string())?;
    }
    Ok(Some(merged))
}

impl Device {
    /// Whether an app is on for this account: its background work runs
    /// only then (Mail's on phones, so far)
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn app_on(&self, app: &str) -> bool {
        apps::on(&self.settings().apps, app)
    }

    /// During a sync: the storage's copy and this device's made one, kept
    /// on both. A copy only on the boxes is fetched behind, with the client
    /// free, and made one then; one that cannot be read now is left for the
    /// next sync
    pub fn sync_apps(&self, client: &mut Client) {
        if self.merge_apps(client, &Read::new()) {
            self.fetch_apps();
        }
    }

    // each of the two made one; true when one of them is only on the boxes
    fn merge_apps(&self, client: &mut Client, read: &Read) -> bool {
        let mut to_come = false;
        match store_apps(client, &self.settings().apps, read).and_then(|m| m.map(|m| self.join_apps(m)).transpose()) {
            Ok(done) => to_come |= done.is_none(),
            Err(e) => eprintln!("apps: left for the next sync: {e}"),
        }
        match store_order(client, &self.settings().home_order, read).and_then(|m| m.map(|m| self.join_order(m)).transpose()) {
            Ok(done) => to_come |= done.is_none(),
            Err(e) => eprintln!("Home's order: left for the next sync: {e}"),
        }
        to_come
    }

    // Once: what is still to come after it (a newer one arrived meanwhile) is
    // the next sync's. What was read is given on, kept on this device or not
    fn fetch_apps(&self) {
        let Some(s) = self.this_sitting() else { return };
        if s.memory(|f: &mut Fetching| std::mem::replace(&mut f.0, true)) != Some(false) {
            return;
        }
        let begun = self.behind("apps", |s| {
            let d = s.device();
            let read = |f: &'static str| {
                d.with_client(|c| match c.resolve(f) {
                    Ok(v) => c.read_version(v).map(|b| Some((f, (v.id, b)))).map_err(|e| e.to_string()),
                    Err(commonty_storage::Error::NotFound(_)) => Ok(None),
                    Err(e) => Err(e.to_string()),
                })
            };
            let came: Result<Read, String> = [FILE, apps::ORDER_FILE].into_iter().filter_map(|f| read(f).transpose()).collect();
            s.memory(|f: &mut Fetching| f.0 = false);
            match came {
                Ok(read) if s.now() => {
                    d.with_client_away(|c| d.merge_apps(c, &read));
                    d.tell_page("home");
                }
                Ok(_) => {}
                Err(e) => eprintln!("apps: left for the next sync: {e}"),
            }
        });
        if !begun {
            s.memory(|f: &mut Fetching| f.0 = false);
        }
    }

    /// `mine` made one with the storage's copy now, if that is on this
    /// device; else it stays kept here, and is made one once that is fetched
    fn store_now<T>(&self, file: &str, store: impl FnOnce(&mut Client) -> Result<Option<T>, String>) -> Option<T> {
        match self.with_client_away(store) {
            Some(Ok(Some(merged))) => return Some(merged),
            Some(Ok(None)) => self.fetch_apps(),
            Some(Err(e)) => eprintln!("apps: {file} kept here, saved at the next sync: {e}"),
            None => eprintln!("apps: {file} kept here, saved at the next sync"),
        }
        None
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
            // Home's apps arranged: kept here at once, into storage behind
            Some("order") => {
                let keys: Vec<String> = serde_json::from_value(action["keys"].clone()).map_err(|_| "keys are the apps in order")?;
                if keys.len() > apps::APPS.len() * 2 {
                    return Err("more apps than there are".into());
                }
                let mine = apps::merge_order(&self.settings().home_order, &apps::order_of(&keys, now()));
                self.keep_order(mine.clone())?;
                if let Some(merged) = self.store_now(apps::ORDER_FILE, |c| store_order(c, &mine, &Read::new())) {
                    self.join_order(merged)?;
                }
                Ok(json!({ "homeOrder": self.settings().home_order }))
            }
            Some("set") => {
                let (app, on) = (app()?, action["on"].as_bool().ok_or("on is yes or no")?);
                let mine = apps::merge(&self.settings().apps, &[(app, Choice { on, at: now() })].into());
                self.keep_apps(mine.clone())?;
                // into storage now, the client out of the state so the
                // window's status never waits; else the next sync does it
                if let Some(merged) = self.store_now(FILE, |c| store_apps(c, &mine, &Read::new())) {
                    self.join_apps(merged)?;
                }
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{let_go, second, until_whole, with_slow_box};
    use std::time::{Duration, Instant};

    // a choice made on another device, which has read the list there is
    fn chosen(other: &mut Client, theirs: &Choices) {
        other.get(FILE).unwrap();
        assert!(store_apps(other, theirs, &Read::new()).unwrap().is_some(), "it was not saved");
    }

    // a box that takes the call and says nothing: an app is turned off and Home
    // arranged at once, and another device's choice of another app still counts
    #[test]
    fn apps_are_chosen_beside_a_silent_box() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(&tmp.path().join("d"));
        let set = |d: &Device, app: &str, on: bool| d.apps(&json!({ "do": "set", "app": app, "on": on })).map(drop);
        set(&d, "mail", false).unwrap();
        d.apps(&json!({ "do": "order", "keys": ["photos", "files"] })).unwrap();
        until_whole(&d);
        let mut other = second(&d, &tmp.path().join("other"), &slow);
        let theirs: Choices = [("music".to_string(), Choice { on: false, at: now() })].into();
        chosen(&mut other, &theirs);
        other.sync().unwrap();
        d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
        assert!(let_go(&d.dir) > 0);
        slow.hold();
        let (tell, told) = std::sync::mpsc::channel();
        let at = d.clone();
        std::thread::spawn(move || {
            let made = set(&at, "games", false).and_then(|()| at.apps(&json!({ "do": "order", "keys": ["files", "photos"] })).map(drop));
            // the choices' part of a sync holds nobody up either
            at.with_client_away(|c| at.sync_apps(c));
            let _ = tell.send(made.and_then(|()| at.with_client_mut(|_| Ok(()))));
        });
        let done = told.recv_timeout(Duration::from_millis(500));
        slow.release();
        done.expect("it waits for the box").unwrap();
        assert!(!d.app_on("games"));
        assert_eq!(d.settings().home_order.keys, ["files", "photos"]);
        let began = Instant::now();
        let stored = || d.with_client(|c| Ok(apps::parse(&c.get(FILE).map_err(|e| e.to_string())?, now()))).unwrap();
        while ["mail", "music", "games"].iter().any(|a| d.app_on(a) || apps::on(&stored(), a)) {
            assert!(began.elapsed() < Duration::from_secs(20), "{:?}, {:?}", d.settings().apps, stored());
            std::thread::sleep(Duration::from_millis(50));
        }
        let order = d.with_client(|c| Ok(apps::parse_order(&c.get(apps::ORDER_FILE).map_err(|e| e.to_string())?, now()))).unwrap();
        assert_eq!(order.keys, ["files", "photos"]);
    }
    // nothing read can be kept here (a full disk): each file is read once and
    // made one all the same, and no box is asked again and again
    #[test]
    fn apps_that_cannot_be_kept_here_are_read_once() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(&tmp.path().join("d"));
        d.apps(&json!({ "do": "set", "app": "mail", "on": false })).unwrap();
        until_whole(&d);
        let mut other = second(&d, &tmp.path().join("other"), &slow);
        let theirs: Choices = [("music".to_string(), Choice { on: false, at: now() })].into();
        chosen(&mut other, &theirs);
        other.sync().unwrap();
        d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
        until_whole(&d);
        let_go(&d.dir);
        let keep = d.with_client(|c| Ok(c.dir().join("keep"))).unwrap();
        std::fs::create_dir_all(&keep).unwrap();
        let may = |mode| std::fs::set_permissions(&keep, std::fs::Permissions::from_mode(mode)).unwrap();
        may(0o500);
        d.with_client_away(|c| {
            assert!(matches!(stored(c, FILE, &Read::new()), Ok(Stored::ToCome)));
            d.sync_apps(c);
        });
        let began = Instant::now();
        while d.app_on("music") {
            assert!(began.elapsed() < Duration::from_secs(20), "their choice never came");
            std::thread::sleep(Duration::from_millis(20));
        }
        let reading = || d.this_sitting().unwrap().memory(|f: &mut Fetching| f.0).unwrap();
        // the one reading has ended: none begins after it
        let again = (0..50).filter(|_| {
            std::thread::sleep(Duration::from_millis(10));
            reading()
        });
        let again = again.count();
        may(0o700);
        assert_eq!(again, 0, "read again and again");
        assert!(!d.app_on("mail"));
    }

    // chosen while the two were made one: what a person chose since stands
    #[test]
    fn a_choice_made_meanwhile_is_not_put_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _slow) = with_slow_box(tmp.path());
        let older = Choices::from([("games".to_string(), Choice { on: true, at: now() - 60 })]);
        d.apps(&json!({ "do": "set", "app": "games", "on": false })).unwrap();
        d.join_apps(older).unwrap();
        assert!(!d.app_on("games"));
        d.apps(&json!({ "do": "order", "keys": ["photos"] })).unwrap();
        d.join_order(apps::order_of(&["files".to_string()], now() - 60)).unwrap();
        assert_eq!(d.settings().home_order.keys, ["photos"]);
    }
}
