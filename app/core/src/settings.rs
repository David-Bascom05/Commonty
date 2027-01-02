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
    /// the most this device keeps of what was viewed recently and is held
    /// on the boxes (the map's tiles and glyphs), in MB, the least recently
    /// used going first; nothing large is kept on a device beyond it
    pub cache_mb: u64,
    /// what is kept on this device comes over mobile data too (docs/design/
    /// storage.md, Kept on this device)
    pub keep_mobile: bool,
    /// a phone's lock screen: each service's previews on or off (docs/
    /// design/feed.md, Notify-only key); a service not named is on
    pub previews: std::collections::BTreeMap<String, bool>,
    /// this device's notifications turned off or on (docs/design/
    /// notifications.md): an app ("git") or one kind of an app's
    /// ("git:review"); one not named is on
    pub notes: std::collections::BTreeMap<String, bool>,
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
    /// Files as a folder in the system's file manager, to read
    /// (docs/design/files-drive.md)
    pub drive: bool,
    /// a computer's terminal opens in the app, not in the person's own
    /// (docs/design/terminal.md)
    pub terminal_here: bool,
    /// what the New computer form starts with, once the person chose it
    /// (Computers settings)
    pub new_computer: Option<NewComputer>,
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
    /// Passwords' "Look for leaked passwords" (passwords.md): off until turned
    /// on, as it asks an outside service
    pub passwords_leaks: bool,
    /// Passwords' "Unlock with: Fingerprint, then PIN": the platform's fingerprint first, on
    /// a device that has one; the PIN as ever after it. Set by the `passwords` command
    /// (`fingerprint`), never by `set`
    pub passwords_fingerprint: bool,
    /// Files' own switch: the apps' folders shown beside the person's files
    /// (docs/design/files.md, Names); off unless turned on
    pub files_apps: bool,
    /// the language the person reads (core/translate, `Tongue::code`): what
    /// every app's Translate translates into
    pub reads: String,
}

/// What the New computer form starts with
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewComputer {
    pub cpu_millis: u64,
    pub memory_mb: u64,
    pub disk_gb: u64,
    /// an image's id
    pub image: String,
    /// on the person's own hardware only
    pub mine: bool,
}

/// "Stay open after unlock": 15 minutes, 1 hour, 4 hours, or until Commonty locks (0);
/// an hour unless the person changes it (David, 2026-12-20)
pub const PASSWORDS_MINUTES: &[u32] = &[15, 60, 240, 0];
pub const DEFAULT_PASSWORDS_MINUTES: u32 = 60;

/// The services a program may use, each with its switch, in the order
/// Developer settings shows them
pub const AGENT_SERVICES: &[&str] = &["git", "files", "mail", "photos", "computers", "passwords", "translate"];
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
            cache_mb: DEFAULT_CACHE_MB,
            keep_mobile: false,
            previews: Default::default(),
            notes: Default::default(),
            services: None,
            crash_reports: false,
            crash_always: false,
            crash_seen: false,
            drive: false,
            terminal_here: false,
            new_computer: None,
            passwords: false,
            passwords_minutes: DEFAULT_PASSWORDS_MINUTES,
            passwords_icons: true,
            passwords_leaks: false,
            passwords_fingerprint: false,
            files_apps: false,
            reads: "en".into(),
        }
    }
}

pub const MOST_IDLE_MINUTES: u64 = 24 * 60;
pub const DEFAULT_CACHE_MB: u64 = 200;
pub const MOST_CACHE_MB: u64 = 100_000;
// more apps and kinds than there are
const MOST_NOTES: usize = 1000;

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

    /// Whether this device says an app's notes of `kind`
    pub fn says(&self, app: &str, kind: &str) -> bool {
        let on = |k: &str| self.notes.get(k).copied().unwrap_or(true);
        on(app) && on(&format!("{app}:{kind}"))
    }

    /// Whether this device says what is new in one shared space of an app's:
    /// a kind of its own, named by the space's feed id (hex)
    pub fn says_of(&self, app: &str, space: &str) -> bool {
        space.get(..32).is_some_and(|s| self.says(app, s))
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
        serde_json::from_value(serde_json::Value::Object(known)).ok()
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
            "cacheMb" => {
                let mb = value.as_u64().ok_or("megabytes are a whole number")?;
                // 0 keeps nothing viewed on this device
                if mb > MOST_CACHE_MB {
                    return Err(format!("at most {MOST_CACHE_MB} MB"));
                }
                self.cache_mb = mb;
            }
            "keepMobile" => self.keep_mobile = value.as_bool().ok_or("mobile data is on or off")?,
            "drive" => self.drive = value.as_bool().ok_or("the folder is on or off")?,
            "terminalHere" => self.terminal_here = value.as_bool().ok_or("the terminal opens in the app or not")?,
            // the form's own limits: what is asked for is checked again when made
            "newComputer" => {
                let n: NewComputer = serde_json::from_value(value.clone()).map_err(|_| "a new computer's size, system and place")?;
                if !(250..=64_000).contains(&n.cpu_millis) || !(512..=512 * 1024).contains(&n.memory_mb) || !(16..=1024).contains(&n.disk_gb) || n.image.len() > 200 {
                    return Err("no computer is that size".into());
                }
                self.new_computer = Some(n);
            }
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
            "passwordsLeaks" => self.passwords_leaks = value.as_bool().ok_or("leaked passwords are looked for or not")?,
            // the name alone is held to its shape here; app/translation knows which there are
            "reads" => {
                let code = value.as_str().filter(|c| (2..=8).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
                self.reads = code.ok_or("a language, such as nl")?.into();
            }
            "filesApps" => self.files_apps = value.as_bool().ok_or("the apps' folders are shown or not")?,
            // one service at a time: {"mail": false}
            "previews" => {
                let m = value.as_object().filter(|m| m.len() == 1).ok_or("one service's previews, on or off")?;
                let (service, on) = m.iter().next().ok_or("one service's previews, on or off")?;
                if !PREVIEW_SERVICES.contains(&service.as_str()) {
                    return Err(format!("{service:?} sends no previews"));
                }
                self.previews.insert(service.clone(), on.as_bool().ok_or("previews are on or off")?);
            }
            "notes" => {
                let m = value.as_object().filter(|m| m.len() == 1).ok_or("one app's or kind's notifications, on or off")?;
                let (key, on) = m.iter().next().ok_or("one app's or kind's notifications, on or off")?;
                let on = on.as_bool().ok_or("notifications are on or off")?;
                let word = |w: &str| (1..=32).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_alphanumeric());
                if !key.split_once(':').map_or_else(|| word(key), |(app, kind)| word(app) && word(kind)) {
                    return Err("no such notifications".into());
                }
                // on is how each is until turned off
                if on {
                    self.notes.remove(key);
                } else if self.notes.len() < MOST_NOTES {
                    self.notes.insert(key.clone(), false);
                }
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

    #[test]
    fn the_language_read_is_a_languages_code() {
        let mut s = Settings::default();
        assert_eq!(s.reads, "en");
        s.set("reads", &json!("zh-Hant")).unwrap();
        assert_eq!(s.reads, "zh-Hant");
        for bad in [json!(""), json!("x"), json!("Nederlands, please"), json!("nl\n"), json!(7)] {
            assert!(s.set("reads", &bad).is_err(), "{bad}");
        }
        assert_eq!(s.reads, "zh-Hant");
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

    #[test]
    fn a_new_computers_start_is_whole_and_of_a_size_there_is() {
        let mut s = Settings::default();
        assert_eq!(s.new_computer, None);
        let ok = json!({ "cpuMillis": 2500, "memoryMb": 4608, "diskGb": 40, "image": "nixos", "mine": true });
        s.set("newComputer", &ok).unwrap();
        for (k, v) in [("cpuMillis", json!(0)), ("memoryMb", json!(1u64 << 40)), ("diskGb", json!(8)), ("mine", json!("yes")), ("more", json!(1))] {
            let mut bad = ok.clone();
            bad[k] = v;
            assert!(s.set("newComputer", &bad).is_err(), "{k}");
        }
        let back = Settings::parse(&serde_json::to_vec(&s).unwrap());
        assert_eq!(serde_json::to_value(back.new_computer).unwrap(), ok);
        assert_eq!(Settings::parse(br#"{"newComputer":7,"idleMinutes":15}"#).idle_minutes, 15);
    }

    // cli.md: switches start off; a device on before them keeps what it served
    #[test]
    fn service_switches() {
        let mut s = Settings::default();
        assert!(!s.service_on("git"), "Developer settings off: nothing");
        s.developer = true;
        assert!(s.service_on("git") && s.service_on("computers"), "on before the switches: kept on");
        assert!(!s.service_on("translate"), "newer than the switches: off");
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
        assert_eq!(d.cache_mb, 200);
        assert_eq!(Settings::parse(br#"{"background":false}"#).cache_mb, 200);
        assert_eq!(Settings::parse(b"not json"), d);
        assert!(!Settings::parse(br#"{"background":false}"#).background);
        assert_eq!(Settings::parse(br#"{"background":false}"#).idle_minutes, 30);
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
        assert!(!s.drive, "off until it is turned on");
        s.set("drive", &json!(true)).unwrap();
        assert!(s.drive && s.set("drive", &json!("on")).is_err());
        s.set("cacheMb", &json!(1000)).unwrap();
        assert_eq!(s.cache_mb, 1000);
        // 0 keeps nothing viewed on this device
        s.set("cacheMb", &json!(0)).unwrap();
        assert_eq!(s.cache_mb, 0);
        s.set("cacheMb", &json!(1000)).unwrap();
        for bad in [json!(MOST_CACHE_MB + 1), json!("big"), json!(-5), json!(1.5)] {
            assert!(s.set("cacheMb", &bad).is_err(), "{bad}");
        }
        assert_eq!(s.cache_mb, 1000);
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

    #[test]
    fn an_apps_notifications_and_each_kind_go_off_and_on() {
        let mut s = Settings::default();
        assert!(s.says("projects", "assigned"));
        s.set("notes", &json!({ "projects:assigned": false })).unwrap();
        assert!(!s.says("projects", "assigned") && s.says("projects", "due") && s.says("git", "assigned"));
        s.set("notes", &json!({ "projects": false })).unwrap();
        s.set("notes", &json!({ "projects:assigned": true })).unwrap();
        assert!(!s.says("projects", "assigned") && !s.says("projects", "due"));
        s.set("notes", &json!({ "projects": true })).unwrap();
        assert!(s.says("projects", "assigned") && s.notes.is_empty());
        let (lake, trip) = ("ab".repeat(32), "cd".repeat(32));
        s.set("notes", &json!({ format!("photos:{}", &lake[..32]): false })).unwrap();
        assert!(!s.says_of("photos", &lake) && s.says_of("photos", &trip) && !s.says_of("photos", ""));
        for bad in [json!({}), json!({ "a": true, "b": true }), json!({ "projects": 1 }), json!({ "a:b:c": false }), json!({ "../x": false }), json!({ "": false })] {
            assert!(s.set("notes", &bad).is_err(), "{bad}");
        }
    }
}
