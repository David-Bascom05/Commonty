//! Auto-stop when empty and wake on join (games.md, Where they run). Times
//! are seconds on one clock the caller keeps; nothing here reads a clock.

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AutoStop {
    pub enabled: bool,
    pub after_secs: u64,
}

impl Default for AutoStop {
    fn default() -> Self {
        AutoStop { enabled: true, after_secs: 15 * 60 }
    }
}

/// What the runner keeps between looks at the player count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Watch {
    // when the server was last seen with a player, or came up
    pub since: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    KeepRunning,
    // back the world up, then stop
    BackUpAndStop,
}

impl Watch {
    pub fn started(now: u64) -> Watch {
        Watch { since: now }
    }

    /// `players` is None when the count could not be read: never a reason to stop.
    pub fn look(&mut self, now: u64, players: Option<u32>, rule: AutoStop) -> Decision {
        match players {
            Some(0) => {}
            _ => {
                self.since = self.since.max(now);
                return Decision::KeepRunning;
            }
        }
        if rule.enabled && now.saturating_sub(self.since) >= rule.after_secs {
            Decision::BackUpAndStop
        } else {
            Decision::KeepRunning
        }
    }
}

