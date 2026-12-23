//! The status page in the app (docs/design/uptime.md): the public answer, kept
//! on the device so the page draws at once, and what is new in it since the
//! last look, for the alerts the person left on. The page itself checks every
//! field it shows (web/status/view.js)

use crate::device::Device;
use crate::services::prelude::*;
use commonty_status::Service;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

pub const URL: &str = "https://status.commonty.org/status.json";
pub const HEALTH_URLS: [&str; 2] = ["https://alerts.commonty.org/api/health", "https://status.commonty.org/api/errors"];
/// in the walk, an address of this machine that nothing listens on: the walk
/// reaches nothing else
const NOWHERE: &str = "http://127.0.0.1:9/status.json";
/// asked for the alerts this often, while unlocked
pub const EVERY: u64 = 60 * 60;
const MOST: u64 = 256 * 1024;
pub(crate) const KEPT: &str = "status.json";
const SEEN: &str = "status-seen.json";

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into()
}

fn read(answer: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
    let mut bytes = Vec::new();
    answer.into_body().into_reader().take(MOST + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MOST {
        return Err("the answer is too long".into());
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| "not an answer".to_string())?;
    v.is_object().then_some(v).ok_or_else(|| "not an answer".into())
}

/// The answer as it is now, kept for next time
pub fn fetch(dir: &Path, url: &str) -> Result<Value, String> {
    // "offline: …" or "refused: …", which the page tells apart (problem.js)
    let answer = agent().get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("refused: the status page answered {code}"),
        e => format!("offline: {e}"),
    })?;
    let answer = read(answer).map_err(|e| format!("refused: {e}"))?;
    let _ = std::fs::write(dir.join(KEPT), answer.to_string());
    Ok(answer)
}

/// The answer kept from before, or null
pub fn kept(dir: &Path) -> Value {
    std::fs::read(dir.join(KEPT)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// An admin's ask of one service of one fleet, signed by this device
/// (workers/status/admin.js): good there once, and nowhere else
pub fn ask_message(service: &str, fleet: &str, device: &str, at: u64, nonce: &str) -> String {
    format!("commonty admin ask v1\0{service}\0{fleet}\0{device}\0{at}\0{nonce}")
}

pub fn post(url: &str, body: &Value) -> Result<Value, String> {
    let answer = agent().post(url).header("content-type", "application/json").send(body.to_string());
    read(answer.map_err(|e| match e {
        ureq::Error::StatusCode(403) => "Only an admin\u{2019}s device can see this".into(),
        _ => "Box health can\u{2019}t be read right now".to_string(),
    })?)
}

fn row_name(id: &str) -> Option<&'static str> {
    if id == "commonty" {
        return Some("Commonty");
    }
    let service: Service = serde_json::from_value(json!(id)).ok()?;
    Some(service.name())
}

/// What the last look saw: each row's state, and each thing of the person's
#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Seen {
    pub rows: BTreeMap<String, String>,
    /// "computers/dev" → whether it had stopped by itself
    pub things: BTreeMap<String, bool>,
}

/// The rows of an answer: only rows and states the types name
pub fn rows(answer: &Value) -> BTreeMap<String, String> {
    answer["services"].as_array().into_iter().flatten().filter_map(|s| {
        let (id, state) = (s["service"].as_str()?, s["state"].as_str()?);
        (row_name(id).is_some() && ["working", "slow", "down"].contains(&state)).then(|| (id.to_string(), state.to_string()))
    }).collect()
}

/// The person's own, from the lists the app keeps: a computer or game server
/// that stopped by itself is one that says it failed
pub fn things(computers: &Value, games: &Value) -> BTreeMap<String, bool> {
    let computers = computers["computers"].as_array().into_iter().flatten()
        .filter_map(|c| Some((format!("computers/{}", c["name"].as_str()?), c["state"] == "failed")));
    let games = games["mine"].as_array().into_iter().flatten()
        .filter_map(|g| Some((format!("games/{}", g["name"].as_str()?), g["state"]["state"] == "failed")));
    computers.chain(games).collect()
}

/// The lines to tell the person: a service gone down or back, a thing of
/// theirs stopped by itself; a kind turned off says nothing. A row or thing
/// not seen before is not news
pub fn news(before: &Seen, now: &Seen, on: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    for (id, state) in &now.rows {
        let Some(name) = row_name(id).filter(|_| on("services")) else { continue };
        match (before.rows.get(id).map(String::as_str), state.as_str()) {
            (Some("working" | "slow"), "down") => lines.push(format!("{name} is not working")),
            (Some("down"), "working") => lines.push(format!("{name} is working again")),
            _ => {}
        }
    }
    for (thing, failed) in &now.things {
        let Some((kind, name)) = thing.split_once('/') else { continue };
        if *failed && before.things.get(thing) == Some(&false) && on(kind) {
            lines.push(format!("{name} stopped by itself"));
        }
    }
    lines
}

/// What is new since the last look, which this one then replaces
pub fn look(dir: &Path, now: Seen, on: impl Fn(&str) -> bool) -> Vec<String> {
    let before: Seen = std::fs::read(dir.join(SEEN)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let lines = news(&before, &now, on);
    // what could not be read this time is remembered from before
    let mut keep = now;
    for (k, v) in before.rows {
        keep.rows.entry(k).or_insert(v);
    }
    let _ = std::fs::write(dir.join(SEEN), serde_json::to_vec(&keep).unwrap_or_default());
    lines
}

/// The status page's part of the device
pub trait StatusExt {
    /// The page's asks: `kept` (at once, from this device), `fetch`, and for
    /// an admin `health`
    fn service_status(&self, action: &Value) -> Result<Value, String>;
    /// The hourly look for the alerts, while unlocked: what to tell the person
    fn status_alerts(&self, games: &Value) -> Vec<String>;
}

impl StatusExt for Device {
    fn service_status(&self, action: &Value) -> Result<Value, String> {
        match action["do"].as_str() {
            Some("kept") => Ok(kept(&self.dir)),
            Some("fetch") => fetch(&self.dir, if crate::walk::on() { NOWHERE } else { URL }).inspect_err(|e| eprintln!("status: not fetched: {e}")),
            // why the page could not show it
            Some("note") => {
                let reason = action["reason"].as_str().unwrap_or_default();
                eprintln!("status: {}", reason.chars().take(500).collect::<String>());
                Ok(Value::Null)
            }
            Some("health") => {
                let (key, device) = self.device_signer()?;
                let fleet = hex::encode(commonty_app_device::signin::Config::from_fleet().owner.ok_or("this build names no fleet")?);
                let signed = |service: &str| -> Result<Value, String> {
                    let at = commonty_app_device::device::now();
                    let nonce = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
                    let sig = key.sign(ask_message(service, &fleet, &device, at, &nonce).as_bytes());
                    Ok(json!({ "device": device, "at": at, "nonce": nonce, "sig": hex::encode(sig) }))
                };
                let boxes = post(HEALTH_URLS[0], &signed("alerts")?)?;
                let mut all = post(HEALTH_URLS[1], &signed("status")?)?;
                all["boxes"] = boxes["boxes"].clone();
                Ok(all)
            }
            _ => Err("not a status action".into()),
        }
    }

    fn status_alerts(&self, games: &Value) -> Vec<String> {
        if !self.inner().lock.is_unlocked() {
            return Vec::new();
        }
        let settings = self.settings();
        let answer = fetch(&self.dir, URL).inspect_err(|e| eprintln!("status: not fetched: {e}")).unwrap_or(Value::Null);
        // the controller is asked only for someone who has a computer
        let known = self.computers(&json!({ "do": "known" })).unwrap_or(Value::Null);
        let computers = if settings.status_alert("computers") && known["computers"].as_array().is_some_and(|c| !c.is_empty()) {
            self.computers(&json!({ "do": "list" })).unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let now = Seen { rows: rows(&answer), things: things(&computers, games) };
        look(&self.dir, now, |kind| settings.status_alert(kind))
    }
}

/// One notification of the system's, naming the app. Windows and Mac show
/// none yet: the app has no notifications there
pub fn show(line: &str) {
    #[cfg(target_os = "linux")]
    {
        let hints: std::collections::HashMap<&str, zbus::zvariant::Value> = Default::default();
        let sent = zbus::blocking::Connection::session().and_then(|bus| {
            bus.call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &("Commonty", 0u32, "", "Commonty", line, Vec::<&str>::new(), hints, -1i32),
            )
        });
        if let Err(e) = sent {
            eprintln!("status: not shown: {e}");
        }
    }
    #[cfg(target_os = "android")]
    commonty_app_device::android::notify_status(line);
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = line;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(files: &str, dev_failed: bool) -> Seen {
        Seen {
            rows: rows(&json!({ "services": [{ "service": "files", "state": files }, { "service": "nonsense", "state": "down" }] })),
            things: things(&json!({ "computers": [{ "name": "dev", "state": if dev_failed { "failed" } else { "running" } }] }), &Value::Null),
        }
    }

    #[test]
    fn a_change_is_told_once_and_only_for_kinds_left_on() {
        let all = |_: &str| true;
        assert!(news(&Seen::default(), &seen("down", true), all).is_empty(), "the first look is not news");
        assert_eq!(news(&seen("working", false), &seen("down", true), all), ["Files is not working", "dev stopped by itself"]);
        assert_eq!(news(&seen("down", true), &seen("working", false), all), ["Files is working again"]);
        assert!(news(&seen("down", true), &seen("down", true), all).is_empty());
        assert_eq!(news(&seen("working", false), &seen("down", true), |k| k != "services"), ["dev stopped by itself"]);
        assert_eq!(news(&seen("working", false), &seen("down", true), |k| k != "computers"), ["Files is not working"]);
        assert_eq!(rows(&json!({ "services": [{ "service": "commonty", "state": "sideways" }] })), BTreeMap::new());
    }

    #[test]
    fn the_look_is_kept_and_a_missing_answer_forgets_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(look(dir.path(), seen("working", false), |_| true).is_empty());
        assert!(look(dir.path(), Seen::default(), |_| true).is_empty());
        assert_eq!(look(dir.path(), seen("down", false), |_| true), ["Files is not working"]);
        assert_eq!(ask_message("alerts", "cd", "ab", 7, "ef"), "commonty admin ask v1\0alerts\0cd\0ab\x007\0ef");
    }
}
