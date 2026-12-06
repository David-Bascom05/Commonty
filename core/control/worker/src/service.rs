//! Durable transaction body. The Worker persists the complete new snapshot
//! (including the reply outbox and replay journal) atomically before delivery.
use crate::wire::{digest, Envelope};
use commonty_control_core as policy;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxPin {
    pub id: u64,
    pub key: String,
    pub epoch: u64,
    pub home: String,
    pub cpu: u64,
    pub memory: u64,
    pub release: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub id: u64,
    pub digest: String,
    pub adapter: String,
    pub release: String,
    pub cpu: u64,
    pub memory: u64,
    pub replicas: u64,
    pub private: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub fleet: String,
    pub epoch: u64,
    pub boxes: Vec<BoxPin>,
    pub contracts: Vec<Contract>,
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.fleet.len() != 64
            || self.epoch == 0
            || self.boxes.len() > 256
            || self.contracts.len() > 64
        {
            return Err("invalid config bounds".into());
        }
        for (i, b) in self.boxes.iter().enumerate() {
            if b.id == 0
                || b.epoch == 0
                || b.key.len() != 64
                || b.home.len() > 128
                || b.release.len() != 64
                || self.boxes[..i].iter().any(|x| x.id == b.id)
            {
                return Err("invalid box pin".into());
            }
        }
        for (i, c) in self.contracts.iter().enumerate() {
            // Closed installed adapter registry. No shell, executable, URL,
            // secret value or controller-selected code enters a contract.
            if c.id == 0
                || self.contracts.len() > 1
                || c.digest.len() != 64
                || c.release.len() != 64
                || c.adapter != "public-git-v1"
                || c.replicas == 0
                || c.replicas > 16
                || c.cpu == 0
                || c.memory == 0
                || self.contracts[..i].iter().any(|x| x.id == c.id)
            {
                return Err("unsupported contract".into());
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub release: String,
    pub ready: bool,
    pub stopped: Vec<u64>,
    pub applied: Vec<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoxState {
    pub id: u64,
    pub seen: u64,
    pub sequence: u64,
    pub request_digest: String,
    pub reply: Envelope,
    pub ready: bool,
    pub release: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Assignment {
    pub id: u64,
    pub box_id: u64,
    pub box_epoch: u64,
    pub service: u64,
    pub generation: u64,
    pub contract: String,
    pub release: String,
    pub cpu: u64,
    pub memory: u64,
    pub desired: bool,
    pub applied: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub schema: u32,
    pub epoch: u64,
    pub config_digest: String,
    pub generation: u64,
    pub last_clock: u64,
    pub recovery_until: u64,
    pub boxes: Vec<BoxState>,
    pub assignments: Vec<Assignment>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub generation: u64,
    pub assignments: Vec<Assignment>,
    pub stop: Vec<u64>,
    pub queued: Vec<u64>,
}
impl State {
    pub fn new(config: &Config, now: u64) -> Result<Self, String> {
        config.validate()?;
        Ok(Self {
            schema: 1,
            epoch: config.epoch,
            config_digest: digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?),
            generation: 0,
            last_clock: now,
            recovery_until: now.saturating_add(120),
            boxes: vec![],
            assignments: vec![],
        })
    }
    fn validate(&self, config: &Config) -> Result<(), String> {
        if self.schema != 1
            || self.epoch != config.epoch
            || self.config_digest != digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?)
        {
            return Err("state/config migration requires authenticated new epoch".into());
        }
        Ok(())
    }
}
fn remaining(config: &BoxPin, state: &State) -> Option<policy::Capacity> {
    let mut free = policy::Capacity {
        cpu: config.cpu,
        memory: config.memory,
    };
    for a in state.assignments.iter().filter(|a| a.box_id == config.id) {
        free = policy::reserve(
            free,
            policy::Capacity {
                cpu: a.cpu,
                memory: a.memory,
            },
        )?;
    }
    Some(free)
}
fn live(state: &State, id: u64, now: u64) -> bool {
    state
        .boxes
        .iter()
        .any(|b| b.id == id && b.ready && now >= b.seen && now - b.seen < 120)
}
/// Reconcile under an honest scheduler. A simultaneous disappearance is treated
/// as an incident; no cascade of replacements follows controller/network outage.
pub fn reconcile(config: &Config, state: &mut State, now: u64) -> Result<Vec<u64>, String> {
    state.validate(config)?;
    let stale = state
        .boxes
        .iter()
        .filter(|b| now >= b.seen && now - b.seen >= 120)
        .count();
    let incident = now < state.last_clock || (state.boxes.len() > 1 && stale == state.boxes.len());
    if incident {
        state.recovery_until = state
            .recovery_until
            .max(state.last_clock.max(now).saturating_add(120));
    }
    state.last_clock = state.last_clock.max(now);
    for a in &mut state.assignments {
        let seen = state
            .boxes
            .iter()
            .find(|b| b.id == a.box_id)
            .map(|b| b.seen)
            .unwrap_or(now);
        if policy::lost(seen, now, state.recovery_until, incident) {
            a.desired = false;
        }
    }
    let mut queued = vec![];
    for c in &config.contracts {
        // No owner eligibility adapter yet. This is intentionally closed.
        if c.private {
            queued.push(c.id);
            continue;
        }
        let active = state
            .assignments
            .iter()
            .filter(|a| a.service == c.id && a.desired)
            .count() as u64;
        for _ in active..c.replicas {
            let mut best: Option<&BoxPin> = None;
            for b in &config.boxes {
                if !policy::eligible(
                    true,
                    live(state, b.id, now),
                    b.release == c.release,
                    true,
                    c.private,
                    false,
                ) || state
                    .assignments
                    .iter()
                    .any(|a| a.box_id == b.id && a.service == c.id)
                {
                    continue;
                }
                let Some(free) = remaining(b, state) else {
                    continue;
                };
                if policy::reserve(
                    free,
                    policy::Capacity {
                        cpu: c.cpu,
                        memory: c.memory,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let independent = !state
                    .assignments
                    .iter()
                    .filter(|a| a.service == c.id && a.desired)
                    .any(|a| {
                        config
                            .boxes
                            .iter()
                            .any(|x| x.id == a.box_id && x.home == b.home)
                    });
                let choose = match best {
                    None => true,
                    Some(old) => {
                        let old_independent = !state
                            .assignments
                            .iter()
                            .filter(|a| a.service == c.id && a.desired)
                            .any(|a| {
                                config
                                    .boxes
                                    .iter()
                                    .any(|x| x.id == a.box_id && x.home == old.home)
                            });
                        policy::prefer(false, independent, b.id, false, old_independent, old.id)
                    }
                };
                if choose {
                    best = Some(b);
                }
            }
            if let Some(b) = best {
                let free = remaining(b, state).ok_or("reservation ledger inconsistent")?;
                let admitted = policy::issue(
                    free,
                    policy::Capacity {
                        cpu: c.cpu,
                        memory: c.memory,
                    },
                    state.generation,
                    policy::eligible(
                        true,
                        live(state, b.id, now),
                        b.release == c.release,
                        true,
                        c.private,
                        false,
                    ),
                )
                .ok_or("admission failed")?;
                state.generation = admitted.generation;
                state.assignments.push(Assignment {
                    id: state.generation,
                    box_id: b.id,
                    box_epoch: b.epoch,
                    service: c.id,
                    generation: state.generation,
                    contract: c.digest.clone(),
                    release: c.release.clone(),
                    cpu: c.cpu,
                    memory: c.memory,
                    desired: true,
                    applied: false,
                });
            } else {
                queued.push(c.id);
                break;
            }
        }
    }
    Ok(queued)
}
/// Verify before allocation, then compute state+outbox on a private copy. Caller
/// commits it atomically; errors MUST discard the copy. Exact retries return the
/// recorded signed outbox item without consuming capacity or sequences again.
pub fn exchange(
    config: &Config,
    state: &mut State,
    request: &Envelope,
    now: u64,
    key: &ed25519_dalek::SigningKey,
) -> Result<Envelope, String> {
    state.validate(config)?;
    let pin = config
        .boxes
        .iter()
        .find(|b| b.id == request.sender)
        .ok_or("unknown box")?;
    request.verify(&pin.key, &config.fleet, "controller", now)?;
    if request.epoch != pin.epoch || request.operation != "report" || request.sequence == 0 {
        return Err("bad report scope".into());
    }
    let hash = digest(&request.bytes()?);
    if let Some(old) = state.boxes.iter().find(|b| b.id == pin.id) {
        if request.sequence == old.sequence && hash == old.request_digest {
            return Ok(old.reply.clone());
        }
        if request.sequence <= old.sequence {
            return Err("replayed or conflicting request".into());
        }
    }
    let report: Report = serde_json::from_str(&request.payload).map_err(|e| e.to_string())?;
    if report.stopped.len() > 64 || report.applied.len() > 64 || report.release.len() != 64 {
        return Err("report bounds".into());
    }
    // A stop acknowledgement frees only that box's already-retired reservation.
    state.generation = policy::successor(state.generation).ok_or("generation exhausted")?;
    state
        .assignments
        .retain(|a| !(a.box_id == pin.id && !a.desired && report.stopped.contains(&a.id)));
    for a in &mut state.assignments {
        if a.box_id == pin.id && a.desired && report.applied.contains(&a.id) {
            a.applied = true;
        }
    }
    // Detect a long controller inactivity before the reconnect updates seen.
    if now >= state.last_clock && now - state.last_clock >= 120 {
        state.recovery_until = now.saturating_add(120);
    }
    state.boxes.retain(|b| b.id != pin.id);
    state.boxes.push(BoxState {
        id: pin.id,
        seen: now,
        sequence: request.sequence,
        request_digest: hash,
        reply: request.clone(),
        ready: report.ready && report.release == pin.release,
        release: report.release,
    });
    let queued = reconcile(config, state, now)?;
    let plan = Plan {
        generation: state.generation,
        assignments: state
            .assignments
            .iter()
            .filter(|a| a.box_id == pin.id && a.desired)
            .cloned()
            .collect(),
        stop: state
            .assignments
            .iter()
            .filter(|a| a.box_id == pin.id && !a.desired)
            .map(|a| a.id)
            .collect(),
        queued,
    };
    let reply = Envelope {
        fleet: config.fleet.clone(),
        audience: format!("box:{}", pin.id),
        sender: 0,
        epoch: config.epoch,
        sequence: request.sequence,
        expires: now.saturating_add(120),
        operation: "plan".into(),
        payload: serde_json::to_string(&plan).map_err(|e| e.to_string())?,
        signature: String::new(),
    }
    .sign(key)?;
    state
        .boxes
        .iter_mut()
        .find(|b| b.id == pin.id)
        .ok_or("missing report")?
        .reply = reply.clone();
    Ok(reply)
}
