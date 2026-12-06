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
    /// Developer settings: programs on this computer may use the app
    /// (docs/design/agent.md). Turned on with the PIN, never by `set`
    pub developer: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            background: true,
            autostart: true,
            idle_minutes: DEFAULT_IDLE_MINUTES,
            developer: false,
        }
    }
}

pub const MOST_IDLE_MINUTES: u64 = 24 * 60;

impl Settings {
    /// A damaged file is the defaults, not a failure to start
    pub fn parse(bytes: &[u8]) -> Settings {
        serde_json::from_slice(bytes).unwrap_or_default()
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
            "developer" => return Err("turned on in Developer settings, with the PIN".into()),
            _ => return Err(format!("no setting {name:?}")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_damage() {
        let d = Settings::default();
        assert!(d.background && d.autostart && d.idle_minutes == 30 && !d.developer);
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
        assert_eq!(s.idle_minutes, 5);
    }
}
