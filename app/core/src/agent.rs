//! Developer settings in the window (docs/design/agent.md): what the window
//! may ask of the agent through its one `agent` command, checked here. The
//! PIN for turning it on comes beside the action, in memory that is wiped
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Agent {
    /// on or off, the programs that used it, the question showing
    State,
    /// asks the PIN (the key store's own check where there is none)
    TurnOn,
    TurnOff,
    /// the person's Allow or Deny to the question showing; for Photos, how
    /// much: add or edit as well as read, and only these albums
    Answer {
        id: u64,
        allow: bool,
        #[serde(default)]
        write: Option<bool>,
        #[serde(default)]
        edit: Option<bool>,
        #[serde(default)]
        albums: Option<Vec<String>>,
        /// in Photos: the names of people too
        #[serde(default)]
        people: bool,
        /// the program's level in the service, chosen with the Allow
        /// (docs/design/cli.md, Levels): ask, read, default or all
        #[serde(default)]
        level: Option<String>,
    },
    /// a program's approval and connections ended
    Stop { key: String },
    /// a service's switch (docs/design/cli.md)
    Service { name: String, on: bool },
    /// a program's level in a service: ask, read, default or all
    Level { key: String, service: String, level: String },
}

impl Agent {
    /// What the window sent: one of these, with no field it does not have
    pub fn parse(v: serde_json::Value) -> Result<Agent, String> {
        let a: Agent = serde_json::from_value(v.clone()).map_err(|_| "not a Developer settings action".to_string())?;
        let fields: &[&str] = match a {
            Agent::State | Agent::TurnOn | Agent::TurnOff => &["do"],
            Agent::Answer { .. } => &["do", "id", "allow", "write", "edit", "albums", "people", "level"],
            Agent::Stop { .. } => &["do", "key"],
            Agent::Service { .. } => &["do", "name", "on"],
            Agent::Level { .. } => &["do", "key", "service", "level"],
        };
        let sent = v.as_object().ok_or("not a Developer settings action")?;
        if sent.keys().any(|k| !fields.contains(&k.as_str())) {
            return Err("not a Developer settings action".into());
        }
        a.check()?;
        Ok(a)
    }

    pub fn check(&self) -> Result<(), String> {
        if let Agent::Answer { albums: Some(a), write, .. } = self {
            let ok = write.is_some() && !a.is_empty() && a.len() <= 1000
                && a.iter().all(|x| x.len() == 32 && x.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
            if !ok {
                return Err("albums are named by their ids".into());
            }
        }
        if let Agent::Service { name: service, .. } | Agent::Level { service, .. } = self {
            if !crate::settings::AGENT_SERVICES.contains(&service.as_str()) {
                return Err("not a service".into());
            }
        }
        if let Agent::Level { level, .. } | Agent::Answer { level: Some(level), .. } = self {
            if !matches!(level.as_str(), "ask" | "read" | "default" | "all") {
                return Err("not a level".into());
            }
        }
        if let Agent::Stop { key } | Agent::Level { key, .. } = self {
            // a program's key: its path and bytes (or process), hashed (commonty_agent::peer::Program::key)
            let ok = key.len() == 32 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if !ok {
                return Err("not a program".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: serde_json::Value) -> Result<Agent, String> {
        Agent::parse(v)
    }

    #[test]
    fn only_these_and_checked() {
        assert_eq!(parse(json!({ "do": "state" })).unwrap(), Agent::State);
        assert_eq!(parse(json!({ "do": "answer", "id": 3, "allow": true })).unwrap(), Agent::Answer { id: 3, allow: true, write: None, edit: None, albums: None, people: false, level: None });
        assert!(parse(json!({ "do": "answer", "id": 3, "allow": true, "level": "read" })).is_ok());
        assert!(parse(json!({ "do": "answer", "id": 3, "allow": true, "level": "sudo" })).is_err());
        let key = "ab".repeat(16);
        assert!(parse(json!({ "do": "stop", "key": key })).is_ok());
        assert!(parse(json!({ "do": "stop", "key": "123-456" })).is_err());
        assert!(parse(json!({ "do": "stop", "key": key.to_uppercase() })).is_err());
        assert!(parse(json!({ "do": "stop", "key": &key[1..] })).is_err());
        assert!(parse(json!({ "do": "stop", "key": "../x" })).is_err());
        assert!(parse(json!({ "do": "turnOn", "pin": "123456" })).is_err(), "the PIN never rides in the action");
        assert!(parse(json!({ "do": "install", "path": "/usr/bin" })).is_err());
        assert!(parse(json!({ "do": "service", "name": "git", "on": true })).is_ok());
        assert!(parse(json!({ "do": "service", "name": "settings", "on": true })).is_err(), "no switch for the account");
        assert!(parse(json!({ "do": "level", "key": key, "service": "mail", "level": "all" })).is_ok());
        assert!(parse(json!({ "do": "level", "key": key, "service": "mail", "level": "root" })).is_err());
        assert!(parse(json!({ "do": "level", "key": "x", "service": "mail", "level": "read" })).is_err());
    }
}
