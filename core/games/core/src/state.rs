//! A server's state as the screen shows it, from what its VM's runner
//! reports and what the owner asked for.
use serde::{Deserialize, Serialize};

/// What the runner writes as it goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Status {
    Starting,
    // SteamCMD or the egg's install script
    Installing,
    Running,
    // the world backed up: the game asked to save, then its folders copied
    #[serde(rename = "backing-up", alias = "saving")]
    BackingUp,
    Stopping,
    Stopped,
    Retrying { why: String, tries: u32 },
    Failed { why: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Word {
    Running,
    Starting,
    Installing,
    Stopping,
    Stopped,
    Failed,
    // stopped by auto-stop: joining starts it
    Asleep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Ok,
    Working,
    Broken,
    Off,
}

impl Word {
    pub fn label(self) -> &'static str {
        match self {
            Word::Running => "running",
            Word::Starting => "starting",
            Word::Installing => "downloading the game",
            Word::Stopping => "stopping",
            Word::Stopped => "stopped",
            Word::Failed => "failed",
            Word::Asleep => "asleep",
        }
    }
    pub fn tone(self) -> Tone {
        match self {
            Word::Running => Tone::Ok,
            Word::Starting | Word::Installing | Word::Stopping => Tone::Working,
            Word::Failed => Tone::Broken,
            Word::Stopped | Word::Asleep => Tone::Off,
        }
    }
}

/// `want_running` is the owner's last word; `vm_up` whether its VM runs;
/// `asleep` whether auto-stop stopped it last.
pub fn word(want_running: bool, vm_up: bool, status: Option<&Status>, asleep: bool) -> Word {
    match (vm_up, status) {
        (_, Some(Status::Failed { .. })) => Word::Failed,
        (false, _) if want_running => Word::Starting,
        (false, _) if asleep => Word::Asleep,
        (false, _) => Word::Stopped,
        (true, Some(Status::Running | Status::BackingUp)) => Word::Running,
        (true, Some(Status::Installing)) => Word::Installing,
        (true, Some(Status::Stopping)) => Word::Stopping,
        (true, Some(Status::Stopped)) if !want_running => Word::Stopping,
        (true, _) => Word::Starting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(word(true, true, Some(&Status::Running), false), Word::Running);
        assert_eq!(word(true, true, Some(&Status::BackingUp), false), Word::Running);
        assert_eq!(word(true, true, Some(&Status::Installing), false), Word::Installing);
        assert_eq!(word(true, false, None, false), Word::Starting);
        assert_eq!(word(false, false, None, true), Word::Asleep);
        assert_eq!(word(false, false, Some(&Status::Stopped), false), Word::Stopped);
        assert_eq!(word(true, true, Some(&Status::Retrying { why: "x".into(), tries: 1 }), false), Word::Starting);
        assert_eq!(word(true, true, Some(&Status::Failed { why: "x".into() }), false), Word::Failed);
        assert_eq!(Word::Asleep.tone(), Tone::Off);
        assert_eq!(serde_json::to_value(Status::BackingUp).unwrap()["status"], "backing-up");
        let s: Status = serde_json::from_str(r#"{"status":"retrying","why":"exit 1","tries":2}"#).unwrap();
        assert_eq!(s, Status::Retrying { why: "exit 1".into(), tries: 2 });
    }
}
