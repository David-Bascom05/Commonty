//! A beat: what one service says of itself now

use crate::{with_service, Kinds, Level, Service, State, BEAT_SECS, GRACE_SECS};
use serde::{Deserialize, Serialize};

/// One thing wrong. The three kinds every service has come from the requests
/// it is serving; `Own` from its own checks; `Unknown` is an error met with no
/// kind for it, which counts and is raised to the admins
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "of", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Error<Op, Own> {
    Failing(Op),
    SomeFailing(Op),
    Slow(Op),
    Own(Own),
    Unknown,
}

pub type ErrorOf<K> = Error<<K as Kinds>::Op, <K as Kinds>::Own>;

impl<Op: Copy + 'static, Own: Copy + 'static> Error<Op, Own> {
    /// what it means: how bad, and which operations
    pub fn meaning<K: Kinds<Op = Op, Own = Own>>(&self) -> (Level, Vec<Op>) {
        match *self {
            Error::Failing(op) => (Level::Down, vec![op]),
            Error::SomeFailing(op) | Error::Slow(op) => (Level::Slow, vec![op]),
            Error::Own(own) => {
                let (level, ops) = K::meaning(own);
                (level, ops.to_vec())
            }
            Error::Unknown => (Level::Slow, K::OPS.to_vec()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Held<E> {
    pub error: E,
    /// seconds since 1970
    pub since: u64,
}

/// What a service says: its errors, when, and which beat this is. `seq` only
/// rises, so a beat said again is told from a new one
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beat<E> {
    pub service: Service,
    pub at: u64,
    pub seq: u64,
    pub errors: Vec<Held<E>>,
}

/// What a beat comes to
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed<Op> {
    pub state: State,
    pub affected: Vec<Op>,
    pub since: Option<u64>,
}

impl<Op: Copy + Ord + 'static, Own: Copy + 'static> Beat<Error<Op, Own>> {
    pub fn typed<K: Kinds<Op = Op, Own = Own>>(&self) -> Typed<Op> {
        let mut state = State::Working;
        let mut affected = std::collections::BTreeSet::new();
        for h in &self.errors {
            let (level, ops) = h.error.meaning::<K>();
            state = state.max(level.into());
            affected.extend(ops);
        }
        Typed { state, affected: affected.into_iter().collect(), since: self.errors.iter().map(|h| h.since).min() }
    }
}

/// Is a last good beat heard at `heard` still standing at `now`?
pub fn standing(heard: u64, now: u64) -> bool {
    now.saturating_sub(heard) <= BEAT_SECS + GRACE_SECS
}

/// A beat off the wire, checked against the service it is said for: a value no
/// enum names, a field too many or another service's beat is refused (and so
/// counts as no beat at all, never as working)
pub fn accept(service: Service, json: &str) -> Result<(), String> {
    with_service!(service, K => {
        let beat: Beat<ErrorOf<K>> = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if beat.service != service {
            return Err("another service's beat".into());
        }
        Ok(())
    })
}
