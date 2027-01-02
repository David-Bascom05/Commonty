//! Settings, Apps (docs/design/app.md, Apps). The person's choice is a
//! file in the account's own storage (core's apps.rs), sealed like any
//! other and synced to every device; this device keeps a copy in its
//! settings so Home draws from it at once. A change is kept here first and
//! written behind; each sync merges the two, the later choice per app
use crate::device::{now, Device};
use commonty_app_core::apps::{self, Choice, FILE, ORDER_FILE};
use commonty_app_core::settings::Settings;
use crate::sitting::OfSitting;
use commonty_storage::merged::{self, Join, Made};
use commonty_storage::Client;
use serde_json::{json, Value};

/// The files are being fetched from the boxes
#[derive(Default)]
struct Fetching(bool);
impl OfSitting for Fetching {
    const APP: &'static str = "apps";
}

fn join_choices(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    Some(apps::bytes(&apps::merge(&apps::parse(a, now()), &apps::parse(b, now()))))
}
fn join_orders(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    Some(apps::order_bytes(&apps::merge_order(&apps::parse_order(a, now()), &apps::parse_order(b, now()))))
}

/// Every version of `file` in storage made one with this device's own `mine`,
/// ready to be written: also what another device saved before this one had
/// heard of any
fn made(client: &Client, file: &str, mine: &Settings) -> Result<Made, String> {
    let join: Join = if file == FILE { join_choices } else { join_orders };
    merged::prepare(client, file, join, &mut |is| {
        let is = is.unwrap_or_default();
        Ok(if file == FILE {
            let is = apps::parse(is, now());
            let all = apps::merge(&is, &mine.apps);
            (all != is).then(|| apps::bytes(&all))
        } else {
            let is = apps::parse_order(is, now());
            let later = apps::merge_order(&is, &mine.home_order);
            (later != is).then(|| apps::order_bytes(&later))
        })
    })
}

impl Device {
    /// Whether an app is on for this account: its background work runs
    /// only then (Mail's on phones, Dictation's)
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn app_on(&self, app: &str) -> bool {
        apps::on(&self.settings().apps, app)
    }

    /// During a sync: the storage's copy and this device's made one, kept
    /// on both. A copy only on the boxes is fetched behind, with the client
    /// free, and made one then; one that cannot be read now is left for the
    /// next sync
    pub fn sync_apps(&self, client: &mut Client) {
        let mut to_come = false;
        for file in [FILE, ORDER_FILE] {
            to_come |= !self.store(client, file).unwrap_or_else(|e| {
                eprintln!("apps: {file} left for the next sync: {e}");
                true
            });
        }
        if to_come {
            self.fetch_apps();
        }
    }

    // `file` in storage and this device's own made one, no box asked: false
    // while it is only on the boxes
    fn store(&self, client: &mut Client, file: &str) -> Result<bool, String> {
        if !merged::here(client, file) {
            return Ok(false);
        }
        let made = made(client, file, &self.settings())?;
        self.write_apps(client, file, &made)?;
        Ok(true)
    }

    fn write_apps(&self, client: &mut Client, file: &str, made: &Made) -> Result<(), String> {
        if made.write(client, file)?.is_none() && made.writes() {
            return Err("it changed meanwhile".into());
        }
        if made.writes() {
            client.save().map_err(|e| e.to_string())?;
        }
        match &made.now {
            Some(b) if file == FILE => self.join_apps(apps::parse(b, now())),
            Some(b) => self.join_order(apps::parse_order(b, now())),
            None => Ok(()),
        }
    }

    // Once: what is still to come after it (a newer one arrived meanwhile) is
    // the next sync's. What was read is given on, kept on this device or not
    fn fetch_apps(&self) {
        let Some(s) = self.this_sitting() else { return };
        if s.memory(|f: &mut Fetching| std::mem::replace(&mut f.0, true)) != Some(false) {
            return;
        }
        let begun = self.behind("apps", |s| {
            let (d, mine) = (s.device(), s.device().settings());
            let came = [FILE, ORDER_FILE].map(|f| (f, d.with_client(|c| made(c, f, &mine))));
            s.memory(|f: &mut Fetching| f.0 = false);
            if !s.now() {
                return;
            }
            d.with_client_away(|c| {
                for (file, made) in &came {
                    // what was chosen meanwhile goes in too, if it can be read here now
                    let done = d.store(c, file).and_then(|done| match made {
                        _ if done => Ok(()),
                        Ok(made) => d.write_apps(c, file, made),
                        Err(e) => Err(e.clone()),
                    });
                    if let Err(e) = done {
                        eprintln!("apps: {file} left for the next sync: {e}");
                    }
                }
            });
            d.tell_page("home");
        });
        if !begun {
            s.memory(|f: &mut Fetching| f.0 = false);
        }
    }

    /// This device's own made one with the storage's copy now, if that is
    /// here; else it stays kept here, and is made one once that is fetched
    fn store_now(&self, file: &str) {
        match self.with_client_away(|c| self.store(c, file)) {
            Some(Ok(true)) => {}
            Some(Ok(false)) => self.fetch_apps(),
            Some(Err(e)) => eprintln!("apps: {file} kept here, saved at the next sync: {e}"),
            None => eprintln!("apps: {file} kept here, saved at the next sync"),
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
            // Home's apps arranged: kept here at once, into storage behind
            Some("order") => {
                let keys: Vec<String> = serde_json::from_value(action["keys"].clone()).map_err(|_| "keys are the apps in order")?;
                if keys.len() > apps::APPS.len() * 2 {
                    return Err("more apps than there are".into());
                }
                let mine = apps::merge_order(&self.settings().home_order, &apps::order_of(&keys, now()));
                self.keep_order(mine)?;
                self.store_now(ORDER_FILE);
                Ok(json!({ "homeOrder": self.settings().home_order }))
            }
            Some("set") => {
                let (app, on) = (app()?, action["on"].as_bool().ok_or("on is yes or no")?);
                let mine = apps::merge(&self.settings().apps, &[(app, Choice { on, at: now() })].into());
                self.keep_apps(mine)?;
                // into storage now, the client out of the state so the
                // window's status never waits; else the next sync does it
                self.store_now(FILE);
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
    use apps::Choices;
    use crate::testing::{let_go, second, until_whole, with_slow_box};
    use std::time::{Duration, Instant};

    // a choice made on another device, which has read the list there is
    fn chosen(other: &mut Client, theirs: &Choices) {
        let mine = Settings { apps: theirs.clone(), ..Settings::default() };
        let made = made(other, FILE, &mine).unwrap();
        assert!(made.writes() && made.write(other, FILE).unwrap().is_some(), "it was not saved");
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
        let order = d.with_client(|c| Ok(apps::parse_order(&c.get(ORDER_FILE).map_err(|e| e.to_string())?, now()))).unwrap();
        assert_eq!(order.keys, ["files", "photos"]);
    }

    // a new device, and one away since: what is pressed before it heard of any
    // list shows at once, and is laid over the others' choices once those come
    #[test]
    fn a_choice_before_the_list_was_heard_of_is_laid_over_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(&tmp.path().join("d"));
        let mut other = second(&d, &tmp.path().join("other"), &slow);
        let theirs: Choices = ["music", "games"].map(|a| (a.to_string(), Choice { on: false, at: now() - 60 })).into();
        chosen(&mut other, &theirs);
        other.put(ORDER_FILE, &apps::order_bytes(&apps::order_of(&["photos".to_string()], now() - 60))).unwrap();
        other.sync().unwrap();
        slow.hold();
        assert!(d.with_client(|c| Ok(c.versions_of(FILE).is_empty())).unwrap());
        let (tell, told) = std::sync::mpsc::channel();
        let at = d.clone();
        std::thread::spawn(move || {
            for (app, on) in [("mail", false), ("games", true)] {
                at.apps(&json!({ "do": "set", "app": app, "on": on })).unwrap();
            }
            let _ = tell.send((at.app_on("mail"), at.app_on("games")));
        });
        let shown = told.recv_timeout(Duration::from_millis(500));
        slow.release();
        assert_eq!(shown.expect("it waits for the box"), (false, true));
        let began = Instant::now();
        let is = |c: &Choices| ["mail", "music", "games"].map(|a| apps::on(c, a));
        let stored = || d.with_client(|c| Ok((c.heads_of(FILE).len(), apps::parse(&c.get(FILE).map_err(|e| e.to_string())?, now())))).unwrap();
        while is(&d.settings().apps) != [false, false, true] || is(&stored().1) != [false, false, true] || stored().0 != 1 {
            assert!(began.elapsed() < Duration::from_secs(20), "{:?}, {:?}", d.settings().apps, stored());
            until_whole(&d);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(d.settings().home_order.keys, ["photos"]);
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
            assert!(!merged::here(c, FILE));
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
