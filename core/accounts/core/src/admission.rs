//! Pure opaque-subject lifecycle rules. Crypto, current roster derivation and
//! serialized registry revision checks are performed by the authority caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle { Active, Paused, Retired, Revoked }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change { Pause, Retire, Resume }

pub fn transition(old: Lifecycle, change: Change, owner: bool) -> Option<Lifecycle> {
    if !owner { return None; }
    match (old, change) {
        (Lifecycle::Active, Change::Pause) => Some(Lifecycle::Paused),
        (Lifecycle::Active, Change::Retire) | (Lifecycle::Paused, Change::Retire) => Some(Lifecycle::Retired),
        (Lifecycle::Paused, Change::Resume) => Some(Lifecycle::Active),
        _ => None,
    }
}

pub fn participating(state: Lifecycle) -> bool { matches!(state, Lifecycle::Active) }

pub fn partition_current(current: u64, offered: u64, subjects: usize, proofs: usize, all_match: bool) -> bool {
    current == offered && subjects == proofs && all_match
}

pub fn ban(old: Lifecycle, target: bool) -> Lifecycle {
    if target {
        match old { Lifecycle::Active | Lifecycle::Paused => Lifecycle::Revoked, _ => old }
    } else { old }
}

pub fn fresh(issued: u64, expires: u64, now: u64, most: u64) -> bool {
    if issued > now || now >= expires { return false; }
    match expires.checked_sub(issued) { Some(lifetime) => lifetime <= most, None => false }
}
