//! What the person can change on this device
use crate::lock::DEFAULT_IDLE_MINUTES;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// keep running in the tray with the window closed
    pub background: bool,
    /// start with the computer
    pub autostart: bool,
    pub idle_minutes: u64,
    /// the space the app was last in: an organisation's access record (hex),
    /// or none for the person's own
    pub space: Option<String>,
    /// Developer settings: programs on this computer may use the app
    /// (docs/design/agent.md). Turned on with the PIN, never by `set`
    pub developer: bool,
    /// the account's apps turned on and off (apps.rs), this device's copy
    /// of its storage's, so Home draws at once. Changed by the `apps`
    /// command, never by `set`
    pub apps: crate::apps::Choices,
    /// Home's order of the apps (apps.rs), this device's copy of the
    /// account's; changed by the `apps` command, never by `set`
    pub home_order: crate::apps::Order,
    /// "Space for recent things": one budget, in MB, for everything this
    /// device keeps of what was opened or viewed lately and is held on the
    /// boxes (the drive's files, Photos' and Movies' pictures, the map, Git's
    /// copies), the least recently used going first; files kept on this
    /// device never count. None: 5 GB or a tenth of the disk, whichever is
    /// smaller
    pub recent_mb: Option<u64>,
    /// "Keep recently viewed" before it became the one budget: read once,
    /// never written
    #[serde(rename = "cacheMb", skip_serializing)]
    old_cache_mb: Option<u64>,
    /// a phone's lock screen: each service's previews on or off (docs/
    /// design/feed.md, Notify-only key); a service not named is on
    pub previews: std::collections::BTreeMap<String, bool>,
    /// Developer settings: the services programs may use, each switched on
    /// by the person (docs/design/cli.md). None on a device that had
    /// Developer settings on before the switches: the services it served
    /// then stay on. Changed by the `agent` command, never by `set`
    pub services: Option<Vec<String>>,
    /// crash reports from this device (docs/design/app.md, Crash reports):
    /// off until the person turns them on
    pub crash_reports: bool,
    /// sent without asking; offered only once a report has been shown
    pub crash_always: bool,
    /// a report has been shown to the person, so Always send may be offered.
    /// Set by the `crash` command, never by `set`
    pub crash_seen: bool,
    /// Files in the system's file manager (docs/design/files-drive.md)
    pub drive: bool,
    /// Passwords on this device (docs/design/passwords.md): off until the
    /// person turns it on in Settings while it is being built; changed by
    /// the `passwords` command, never by `set`
    pub passwords: bool,
    /// Passwords' "Stay open for" (passwords.md, Keys and unlock): minutes
    /// from the PIN step, 0 until Commonty locks
    pub passwords_minutes: u32,
    /// Passwords' "Show website icons" (passwords.md, Website icons): on
    /// unless turned off; off, the server fetches and serves no icon
    pub passwords_icons: bool,
    /// Passwords' "Unlock with: Fingerprint, then PIN": the platform's fingerprint first, on
    /// a device that has one; the PIN as ever after it. Set by the `passwords` command
    /// (`fingerprint`), never by `set`
    pub passwords_fingerprint: bool,
}

/// "Stay open after unlock": 15 minutes, 1 hour, 4 hours, or until Commonty locks (0);
/// an hour unless the person changes it (David, 2026-12-20)
pub const PASSWORDS_MINUTES: &[u32] = &[15, 60, 240, 0];
pub const DEFAULT_PASSWORDS_MINUTES: u32 = 60;

/// The services a program may use, each with its switch, in the order
/// Developer settings shows them
pub const AGENT_SERVICES: &[&str] = &["git", "files", "mail", "photos", "computers"];
/// What a device with Developer settings on before the switches served
const AGENT_SERVICES_BEFORE: &[&str] = &["git", "files", "mail", "photos", "computers"];

/// the services that send a locked phone previews
pub const PREVIEW_SERVICES: &[&str] = &["mail", "photos"];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            background: true,
            autostart: true,
            idle_minutes: DEFAULT_IDLE_MINUTES,
            space: None,
            developer: false,
            apps: Default::default(),
            home_order: Default::default(),
            recent_mb: None,
            old_cache_mb: None,
            previews: Default::default(),
            services: None,
            crash_reports: false,
            crash_always: false,
            crash_seen: false,
            drive: true,
            passwords: false,
            passwords_minutes: DEFAULT_PASSWORDS_MINUTES,
            passwords_icons: true,
            passwords_fingerprint: false,
        }
    }
}

pub const MOST_IDLE_MINUTES: u64 = 24 * 60;
/// "Keep recently viewed"'s default before the one budget: a device that
/// still had it had not chosen, and gets the new default
pub const OLD_DEFAULT_CACHE_MB: u64 = 200;
pub const MOST_CACHE_MB: u64 = 100_000;

impl Settings {
    /// Whether programs may use `service` (cli.md): Developer settings on,
    /// and the service's switch
    pub fn service_on(&self, service: &str) -> bool {
        self.developer
            && match &self.services {
                Some(on) => on.iter().any(|s| s == service),
                None => AGENT_SERVICES_BEFORE.contains(&service),
            }
    }

    /// Whether a locked phone says what `service`'s previews say
    pub fn preview_on(&self, service: &str) -> bool {
        PREVIEW_SERVICES.contains(&service) && self.previews.get(service).copied().unwrap_or(true)
    }

    /// A damaged file is the defaults, not a failure to start
    pub fn parse(bytes: &[u8]) -> Settings {
        Settings::read(bytes).unwrap_or_default()
    }

    /// The settings in `bytes`; none if they are damaged. One of another
    /// version's making that this one cannot read is left out, the rest stand
    pub fn read(bytes: &[u8]) -> Option<Settings> {
        let all: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(bytes).ok()?;
        let one = |k: &String, v: &serde_json::Value| serde_json::from_value::<Settings>(serde_json::Value::Object([(k.clone(), v.clone())].into_iter().collect())).is_ok();
        let known = all.into_iter().filter(|(k, v)| one(k, v)).collect();
        let mut s: Settings = serde_json::from_value(serde_json::Value::Object(known)).ok()?;
        // "Keep recently viewed" chosen before the one budget is its value
        if let Some(mb) = s.old_cache_mb.take() {
            if s.recent_mb.is_none() && mb != OLD_DEFAULT_CACHE_MB {
                s.recent_mb = Some(mb.min(MOST_CACHE_MB));
            }
        }
        Some(s)
    }

    /// One change from the window: a name and a value
    pub fn set(&mut self, name: &str, value: &serde_json::Value) -> Result<(), String> {
        match name {
            "background" => self.background = value.as_bool().ok_or("background is yes or no")?,
            "autostart" => self.autostart = value.as_bool().ok_or("autostart is yes or no")?,
            "idleMinutes" => {
                let m = value.as_u64().ok_or("minutes are a whole number")?;
                if !(1..=MOST_IDLE_MINUTES).contains(&m) {
                    return Err(format!("between 1 and {MOST_IDLE_MINUTES} minutes"));
                }
                self.idle_minutes = m;
            }
            "recentMb" => {
                let mb = value.as_u64().ok_or("megabytes are a whole number")?;
                // 0 keeps nothing recent on this device
                if mb > MOST_CACHE_MB {
                    return Err(format!("at most {MOST_CACHE_MB} MB"));
                }
                self.recent_mb = Some(mb);
            }
            "drive" => self.drive = value.as_bool().ok_or("the drive is on or off")?,
            "space" => {
                self.space = match value {
                    serde_json::Value::Null => None,
                    v => match v.as_str() {
                        Some(k) if crate::org::key_ok(k) => Some(k.to_string()),
                        _ => return Err("a space is an organisation's record or none".into()),
                    },
                };
            }
            "developer" => return Err("turned on in Developer settings, with the PIN".into()),
            "apps" | "homeOrder" => return Err("changed by arranging Home or in Settings, Apps".into()),
            "passwords" => return Err("turned on in Settings, Passwords".into()),
            "passwordsMinutes" => {
                let m = value.as_u64().and_then(|m| u32::try_from(m).ok()).ok_or("minutes are a whole number")?;
                if !PASSWORDS_MINUTES.contains(&m) {
                    return Err("15 minutes, 1 hour, 4 hours, or until Commonty locks".into());
                }
                self.passwords_minutes = m;
            }
            "passwordsFingerprint" => return Err("turned on in Settings, Passwords, on a device with a fingerprint reader".into()),
            "passwordsIcons" => self.passwords_icons = value.as_bool().ok_or("icons are on or off")?,
            // one service at a time: {"mail": false}
            "previews" => {
                let m = value.as_object().filter(|m| m.len() == 1).ok_or("one service's previews, on or off")?;
                let (service, on) = m.iter().next().ok_or("one service's previews, on or off")?;
                if !PREVIEW_SERVICES.contains(&service.as_str()) {
                    return Err(format!("{service:?} sends no previews"));
                }
                self.previews.insert(service.clone(), on.as_bool().ok_or("previews are on or off")?);
            }
            "crashReports" => {
                self.crash_reports = value.as_bool().ok_or("crash reports are on or off")?;
                if !self.crash_reports {
                    self.crash_always = false;
                }
            }
            "crashAlways" => {
                let on = value.as_bool().ok_or("always send is on or off")?;
                if on && !(self.crash_reports && self.crash_seen) {
                    return Err("Always send is offered once you have seen a report".into());
                }
                self.crash_always = on;
            }
            "crashSeen" => return Err("set when a report is shown".into()),
            _ => return Err(format!("no setting {name:?}")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // docs/design/app.md, Crash reports: off to start with, on a device
    // with an older settings file too; Always send only after seeing one
    #[test]
    fn crash_reports_start_off() {
        let s = Settings::default();
        assert!(!s.crash_reports && !s.crash_always && !s.crash_seen);
        let old = Settings::parse(br#"{"background": true, "idleMinutes": 15}"#);
        assert!(!old.crash_reports && !old.crash_always);
        let mut s = Settings::default();
        assert!(s.set("crashAlways", &json!(true)).is_err(), "never before one is seen");
        assert!(s.set("crashSeen", &json!(true)).is_err());
        s.set("crashReports", &json!(true)).unwrap();
        assert!(s.set("crashAlways", &json!(true)).is_err(), "on, but none seen yet");
        s.crash_seen = true;
        s.set("crashAlways", &json!(true)).unwrap();
        assert!(s.crash_always);
        s.set("crashReports", &json!(false)).unwrap();
        assert!(!s.crash_reports && !s.crash_always, "off is off, always too");
    }

    // A value of another version's making leaves the rest as they are, and a
    // damaged file is told from one with nothing in it
    #[test]
    fn one_value_that_does_not_read_takes_no_other_with_it() {
        let s = Settings::read(br#"{"idleMinutes":15,"previews":{"mail":false},"developer":"later","unknown":[1]}"#).unwrap();
        assert_eq!((s.idle_minutes, s.preview_on("mail"), s.developer), (15, false, false));
        assert_eq!(Settings::read(b"{}"), Some(Settings::default()));
        let whole = serde_json::to_vec(&s).unwrap();
        assert!((0..whole.len()).all(|n| Settings::read(&whole[..n]).is_none()));
    }

    // cli.md: switches start off; a device on before them keeps what it served
    #[test]
    fn service_switches() {
        let mut s = Settings::default();
        assert!(!s.service_on("git"), "Developer settings off: nothing");
        s.developer = true;
        assert!(s.service_on("git") && s.service_on("computers"), "on before the switches: kept on");
        s.services = Some(vec![]);
        assert!(!s.service_on("git"), "turned on since: every switch starts off");
        s.services = Some(vec!["git".into()]);
        assert!(s.service_on("git") && !s.service_on("mail"));
        assert!(!Settings::parse(br#"{"developer":true,"services":[]}"#).service_on("git"));
        assert!(Settings::parse(br#"{"developer":true}"#).service_on("files"));
    }

    #[test]
    fn defaults_and_damage() {
        let d = Settings::default();
        assert!(d.background && d.autostart && d.idle_minutes == 30 && !d.developer);
        assert_eq!(d.recent_mb, None);
        assert_eq!(Settings::parse(br#"{"background":false}"#).recent_mb, None);
        assert_eq!(Settings::parse(b"not json"), d);
        assert!(!Settings::parse(br#"{"background":false}"#).background);
        assert_eq!(Settings::parse(br#"{"background":false}"#).idle_minutes, 30);
        // the drive is on by default, also on a device set up before it
        assert!(d.drive && Settings::parse(br#"{"background":false}"#).drive);
    }

    // one budget for recent things: "Keep recently viewed" chosen before is
    // its value; the old default was no choice, and the old name is never
    // written again
    #[test]
    fn keep_recently_viewed_becomes_the_one_budget() {
        assert_eq!(Settings::parse(br#"{"cacheMb":1000}"#).recent_mb, Some(1000));
        assert_eq!(Settings::parse(br#"{"cacheMb":0}"#).recent_mb, Some(0), "nothing kept stays nothing kept");
        assert_eq!(Settings::parse(br#"{"cacheMb":200}"#).recent_mb, None, "the old default");
        assert_eq!(Settings::parse(br#"{"cacheMb":5000,"recentMb":2000}"#).recent_mb, Some(2000));
        let s = Settings::parse(br#"{"cacheMb":1000}"#);
        let written = serde_json::to_string(&s).unwrap();
        assert!(!written.contains("cacheMb") && written.contains(r#""recentMb":1000"#), "{written}");
        assert_eq!(Settings::parse(written.as_bytes()), s);
    }

    #[test]
    fn changes_are_checked() {
        let mut s = Settings::default();
        s.set("background", &json!(false)).unwrap();
        s.set("idleMinutes", &json!(5)).unwrap();
        assert!(!s.background && s.idle_minutes == 5);
        assert!(s.set("idleMinutes", &json!(0)).is_err());
        assert!(s.set("idleMinutes", &json!(MOST_IDLE_MINUTES + 1)).is_err());
        assert!(s.set("autostart", &json!("yes")).is_err());
        assert!(s.set("updates", &json!(false)).is_err());
        assert!(s.set("developer", &json!(true)).is_err(), "only with the PIN");
        assert!(!s.developer);
        assert!(s.set("passwords", &json!(true)).is_err(), "only by the passwords command");
        assert!(!s.passwords && !Settings::default().passwords, "off until turned on");
        assert_eq!(Settings::default().passwords_minutes, 60, "an hour unless changed");
        s.set("passwordsMinutes", &json!(0)).unwrap();
        assert_eq!(s.passwords_minutes, 0);
        for bad in [json!(2), json!(1), json!(-1), json!("60")] {
            assert!(s.set("passwordsMinutes", &bad).is_err(), "{bad}");
        }
        assert!(s.set("apps", &json!({ "git": { "on": false, "at": 1 } })).is_err(), "only by the apps command");
        assert_eq!(s.idle_minutes, 5);
        s.set("recentMb", &json!(1000)).unwrap();
        assert_eq!(s.recent_mb, Some(1000));
        // 0 keeps nothing recent on this device
        s.set("recentMb", &json!(0)).unwrap();
        assert_eq!(s.recent_mb, Some(0));
        s.set("recentMb", &json!(1000)).unwrap();
        for bad in [json!(MOST_CACHE_MB + 1), json!("big"), json!(-5), json!(1.5)] {
            assert!(s.set("recentMb", &bad).is_err(), "{bad}");
        }
        assert_eq!(s.recent_mb, Some(1000));
        assert!(s.set("cacheMb", &json!(10)).is_err() && s.set("driveCacheMb", &json!(10)).is_err(), "one budget, one name");
        s.set("drive", &json!(false)).unwrap();
        assert!(!s.drive);
        assert!(s.set("drive", &json!("off")).is_err());
        let k = "ab".repeat(32);
        s.set("space", &json!(k)).unwrap();
        assert_eq!(s.space.as_deref(), Some(k.as_str()));
        assert!(s.set("space", &json!("../x")).is_err());
        s.set("space", &json!(null)).unwrap();
        assert_eq!(s.space, None);
        assert!(s.preview_on("mail") && s.preview_on("photos") && !s.preview_on("git"));
        s.set("previews", &json!({ "mail": false })).unwrap();
        assert!(!s.preview_on("mail") && s.preview_on("photos"));
        assert!(s.set("previews", &json!({ "git": true })).is_err());
        assert!(s.set("previews", &json!({ "mail": "no" })).is_err());
        assert!(s.set("previews", &json!({ "mail": true, "photos": true })).is_err());
    }
}
