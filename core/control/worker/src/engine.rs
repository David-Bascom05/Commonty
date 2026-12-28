//! Production protocol transitions shared by the Worker and native crash tests.
//! The adapter persists this whole transaction before returning its signed reply.
use crate::{
    authority::{self, Challenges, ClientRequest},
    protocol::{AttemptResult, JobSubmission},
    quota::{self, Ledger},
    releases::ReleaseState,
    scheduler::{Assignment, JobStatus, State},
    wire::{Envelope, digest},
};
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_worker::service::State as Accounts;
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a report says of the box's power, taken out of what it observed
fn take_power(o: &mut crate::protocol::Observed) -> Option<Option<u8>> {
    let left = o.battery_percent.take().filter(|p| *p <= 100);
    std::mem::take(&mut o.on_battery).then_some(left)
}

/// How long a controller reply stands
pub const REPLY_SECONDS: u64 = 90;
/// Durable reports one box may send a minute. The agent sends one every 30
/// seconds and one per plan change; heartbeats on its socket are not counted
/// (they write nothing). A reconnecting agent backs off from 1 to 60 seconds.
pub const REPORTS_PER_MINUTE: u64 = 20;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub fleet: String,
    pub controller: String,
    pub epoch: u64,
}
impl Config {
    pub fn validate(&self, signer: &SigningKey) -> Result<(), String> {
        authority::key(&self.fleet)?;
        if self.epoch == 0 || self.controller != hex::encode(signer.verifying_key().to_bytes()) {
            return Err("controller config/key mismatch".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Replay {
    pub request: String,
    pub reply: Envelope,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Engine {
    pub probe_cursor: u64,
    pub fleet: crate::fleet::Registry,
    pub accounts_count: u64,
    pub accounts_head: [u8; 32],
    pub state: State,
    pub quota: Ledger,
    pub challenges: Challenges,
    pub releases: ReleaseState,
    pub receiver: crate::receiver::Registry,
    pub resources: crate::resources::Catalog,
    pub replay: BTreeMap<String, Replay>,
    pub replies: u64,
    /// boxes taken out (revoked, departed, an earlier incarnation replaced):
    /// "id/key" and the epoch taken out. A pin never brings one back
    #[serde(default)]
    pub excluded: BTreeMap<String, u64>,
    /// the keys the deployment pins now (Deployment::pin sets it each load)
    #[serde(default)]
    pub pinned: std::collections::BTreeSet<String>,
    /// private jobs' notices, per box (jobs.rs)
    #[serde(default)]
    pub jobs: crate::jobs::JobsMail,
    /// each admin's last order sequence taken (admin.rs)
    #[serde(default)]
    pub admin_floor: BTreeMap<String, u64>,
    /// the admin orders taken, newest last, bounded (admin::LOG_MAX)
    #[serde(default)]
    pub admin_log: Vec<crate::admin::Entry>,
    /// claims by stick waiting for the device that signed their ticket, and
    /// spent tickets until they expire (ticket.rs)
    #[serde(default)]
    pub tickets: crate::ticket::Tickets,
    /// runner-owner questions per requester in the current hour
    #[serde(default)]
    pub owner_asks: BTreeMap<String, (u64, u32)>,
    /// where each hosted thing runs, for the private networks (network.rs)
    #[serde(default)]
    pub net: crate::network::Places,
    /// members' remote computers and the orders waiting for their boxes
    /// (compute.rs)
    #[serde(default)]
    pub compute: crate::compute::Computers,
    /// the fleet's numbers for computers (Deployment::pin sets it each load)
    #[serde(skip)]
    pub compute_policy: crate::compute::Policy,
    /// Slow mode until then (UTC seconds): the account past 70% of a daily
    /// free limit (the alerts Worker's usage check, glue.rs). Never stored:
    /// the object keeps it, and plans carry it to the boxes.
    #[serde(skip)]
    pub slow_until: u64,
    /// the boxes that last said they run on battery, with what is left. Here
    /// and not in what a node observed: the controller before this one ignores
    /// an unknown field here alone, and must open this state to be gone back to
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on_battery: BTreeMap<u64, Option<u8>>,
    /// the tunnels members' sites are reached through (doors.rs); here for
    /// the same reason
    #[serde(default, skip_serializing_if = "crate::doors::Doors::is_empty")]
    pub doors: crate::doors::Doors,
    /// members' own domains for their sites (domains.rs); here for the same
    /// reason
    #[serde(default, skip_serializing_if = "crate::domains::Domains::is_empty")]
    pub domains: crate::domains::Domains,
    /// where sites are and how many domains there may be (Deployment::pin
    /// sets it each load)
    #[serde(skip)]
    pub sites_under: Option<crate::doors::Sites>,
    /// Commonty's own domains, which are nobody's (the same)
    #[serde(skip)]
    pub own_domains: Vec<String>,
    /// The one its pages and boxes are under (the same)
    #[serde(skip)]
    pub box_domain: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartPermit {
    pub assignment: u64,
    pub execute: bool,
    pub input: String,
    /// filled by the controller: start_scope(assignment, input)
    #[serde(default)]
    pub scope: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectCommit {
    pub grant: crate::receiver::Grant,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub result: AttemptResult,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailedAttempt {
    pub assignment: u64,
    pub generation: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    #[serde(default)]
    pub failed: Vec<FailedAttempt>,
    pub applied: Vec<u64>,
    pub stopped: Vec<u64>,
    pub candidates: Vec<AttemptResult>,
    pub acknowledged_events: Vec<u64>,
    pub pressure: bool,
    #[serde(default)]
    pub emergency: bool,
    /// what the box sees on itself, when it reports it (protocol::Observed)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<crate::protocol::Observed>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoxPlan {
    pub release_descriptor: String,
    pub report_sequence: u64,
    pub epoch: u64,
    pub assignments: Vec<Assignment>,
    pub stops: Vec<u64>,
    pub events: Vec<u64>,
    /// Slow mode until then (UTC seconds), 0 if not: the box reports four
    /// times less often and takes jobs only on a hint (agent v2runtime.rs).
    /// An agent from before ignores it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slow_until: u64,
}
fn is_zero(n: &u64) -> bool {
    *n == 0
}
impl Engine {
    /// Whether slow mode holds at `now`
    pub fn slow(&self, now: u64) -> bool {
        self.slow_until > now
    }
}
impl Engine {
    pub fn new(epoch: u64, now: u64) -> Result<Self, String> {
        Ok(Self {
            probe_cursor: 0,
            on_battery: BTreeMap::new(),
            doors: Default::default(),
            domains: Default::default(),
            sites_under: None,
            own_domains: Vec::new(),
            box_domain: None,
            fleet: crate::fleet::Registry::default(),
            accounts_count: 0,
            accounts_head: [0; 32],
            state: State::new(epoch, now)?,
            quota: Ledger::default(),
            challenges: Challenges::default(),
            releases: ReleaseState::default(),
            receiver: crate::receiver::Registry::default(),
            resources: crate::resources::Catalog::default(),
            replay: BTreeMap::new(),
            replies: 0,
            excluded: BTreeMap::new(),
            pinned: Default::default(),
            jobs: Default::default(),
            admin_floor: BTreeMap::new(),
            admin_log: Vec::new(),
            tickets: BTreeMap::new(),
            owner_asks: BTreeMap::new(),
            net: Default::default(),
            compute: Default::default(),
            compute_policy: Default::default(),
            slow_until: 0,
        })
    }
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut next = self.clone();
        let answer = f(&mut next)?;
        next.state.check_invariants()?;
        *self = next;
        Ok(answer)
    }
    pub(crate) fn reply(
        &mut self,
        config: &Config,
        audience: String,
        nonce: String,
        payload: String,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        // never below a thousand a second of the clock: a box takes only a
        // sequence above the last it took, and a state that went back (a
        // lost update) must not reissue ones it already gave out
        self.replies = self
            .replies
            .checked_add(1)
            .ok_or("reply sequence exhausted")?
            .max(now.saturating_mul(1000));
        Envelope {
            fleet: config.fleet.clone(),
            audience,
            sender: 0,
            epoch: self.state.epoch,
            sequence: self.replies,
            // well inside what a box takes (wire.rs, 120 seconds ahead of
            // its own clock): a box a second behind still takes the reply
            expires: now.saturating_add(REPLY_SECONDS),
            operation: nonce,
            payload,
            signature: String::new(),
        }
        .sign(signer)
    }
    pub(crate) fn record(
        &mut self,
        key: String,
        request: String,
        reply: Envelope,
        now: u64,
    ) -> Result<Envelope, String> {
        self.replay.retain(|_, r| r.reply.expires >= now);
        if self.replay.len() >= 8192 {
            return Err("replay journal capacity".into());
        }
        self.replay.insert(
            key,
            Replay {
                request,
                reply: reply.clone(),
            },
        );
        Ok(reply)
    }
    /// One signed client request. `accounts` is the names log replayed by
    /// the Worker just before (state and entry count), for operations a
    /// member or an admin asks; operations of boxes and owner keys need none.
    pub fn client(
        &mut self,
        config: &Config,
        req: &ClientRequest,
        accounts: Option<(&Accounts, u64)>,
        home: &str,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        config.validate(signer)?;
        req.verify(&config.fleet, now)?;
        let fingerprint = digest(&req.bytes(&config.fleet)?);
        let journal = format!("client/{}/{}", req.subject, req.nonce);
        if let Some(old) = self.replay.get(&journal) {
            return if old.request == fingerprint {
                Ok(old.reply.clone())
            } else {
                Err(crate::admin::refuse(409, "challenge-spent", "nonce reused with another request"))
            };
        }
        let fleet = authority::key(&config.fleet)?;
        let accounts_now = || accounts.ok_or_else(|| "the names log is not available; try again".to_string());
        // a challenge answers one request, a refused one too: spent here,
        // outside the transaction, so that no refusal gives it back
        if req.operation != "challenge" {
            self.challenges.consume(&req.subject, &req.nonce, now)?;
        }
        self.transaction(|engine| {
            if engine.state.epoch != config.epoch {
                return Err("explicit recovery epoch migration required".into());
            }
            // the clock as reconcile keeps it: what storage holds of it may
            // be an hour behind after a restart (persisted_form), and a job's
            // finish and its minutes are taken from it
            engine.state.last_clock = engine.state.last_clock.max(now);
            let payload = if req.operation == "challenge" {
                if !crate::protocol::reference(&req.nonce) {
                    return Err(crate::admin::refuse(400, "bad-request", "challenge request nonce required"));
                }
                let challenge = engine.challenges.issue(&req.subject, &config.fleet, home, now, signer)?;
                // a challenge is not journaled: asking twice only gives two
                let reply = engine.reply(config, req.subject.clone(), "client-v2".into(),
                    serde_json::to_string(&challenge).map_err(|e| e.to_string())?, now, signer)?;
                return Ok(reply);
            } else {
                if let Some((_, count)) = accounts {
                    // the names log never goes back under the controller
                    if count < engine.accounts_count {
                        return Err("the names log is behind what was already checked".into());
                    }
                    engine.accounts_count = count;
                }
                // whether it stays open to a device whose removal waits
                let open = authority::stays_open(&req.operation, &req.payload);
                if let Some((accounts, _)) = accounts {
                    authority::not_removed(accounts, &authority::key(&req.subject)?, open)?;
                }
                match req.operation.as_str() {
                    // a box asks for the code it shows on its screen
                    "pair-code" => {
                        let entropy = signer.sign(fingerprint.as_bytes()).to_bytes();
                        let (fine, network) = home.split_once('/').unwrap_or((home, home));
                        let (code, expires) = engine.fleet.code_for(&req.subject, fine, network, now, &entropy)?;
                        serde_json::to_string(&serde_json::json!({ "code": code, "expires": expires })).map_err(|e| e.to_string())?
                    }
                    // a box asks for its things' placements on the private
                    // networks, signed afresh, and every tombstone (network.rs)
                    "net-placements" => {
                        use crate::admin::refuse;
                        if !engine.takes_public(&req.subject) {
                            return Err(refuse(403, "not-placed", "only boxes the controller places work on ask this"));
                        }
                        let ask: crate::network::Ask = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-request", "the question does not read"))?;
                        let answer = engine.net.answer(&req.subject, &ask.carrier, now, signer).map_err(|e| refuse(400, "bad-request", &e))?;
                        serde_json::to_string(&answer).map_err(|e| e.to_string())?
                    }
                    // a box asks for the orders for its computers past the
                    // last it handed on, signed afresh (compute.rs)
                    "compute-orders" => {
                        use crate::admin::refuse;
                        let node = engine.state.nodes.values()
                            .find(|n| n.key == req.subject && n.lifecycle == crate::scheduler::Lifecycle::Active)
                            .ok_or_else(|| refuse(403, "not-placed", "only boxes the controller places work on ask this"))?;
                        // with what came of the orders it handed on since
                        // its last ask: written only when that is news
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct After {
                            after: u64,
                            #[serde(default)]
                            done: Vec<crate::compute::Done>,
                        }
                        let a: After = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-request", "the question does not read"))?;
                        let id = node.id;
                        if engine.compute.outcomes(id, &a.done).map_err(|e| refuse(400, "bad-request", &e))? {
                            // a refused resize put an old size back: a game
                            // server whose pool no longer covers it stops
                            let policy = engine.compute_policy.clone();
                            engine.set_allowances(None, now, &tagger(signer));
                            engine.compute.settle_games(&policy, now);
                        }
                        let node = &engine.state.nodes[&id];
                        let orders = engine.compute.answer(node.id, a.after, &config.fleet, config.epoch, now, signer)?;
                        serde_json::to_string(&serde_json::json!({ "orders": orders })).map_err(|e| e.to_string())?
                    }
                    // a member's computers: made, started, stopped, deleted,
                    // listed (docs/design/compute.md, compute.rs)
                    "computer-create" | "computer-change" | "computers" | "image-builds" | "game-create" | "game-change" | "game-chip-in" | "games" => {
                        use crate::admin::refuse;
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let device = authority::key(&req.subject)?;
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields, rename_all = "camelCase")]
                        struct Change {
                            id: String,
                            #[serde(rename = "do")]
                            what: String,
                            // a game server's resize
                            #[serde(default)]
                            cpu_millis: Option<u64>,
                            #[serde(default)]
                            memory: Option<u64>,
                            #[serde(default)]
                            disk: Option<u64>,
                        }
                        // a member gives a game server part of their
                        // allowance, or takes it back (games.md, Chip in)
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields, rename_all = "camelCase")]
                        struct ChipIn {
                            server: String,
                            cpu_millis: u64,
                            memory: u64,
                            #[serde(default)]
                            invites: Option<crate::games::SignedInvites>,
                        }
                        let change: Option<Change> = if matches!(req.operation.as_str(), "computer-change" | "game-change") {
                            let c: Change = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-request", "the change does not read"))?;
                            if req.operation == "computer-change" && (c.cpu_millis.is_some() || c.memory.is_some() || c.disk.is_some()) {
                                return Err(refuse(400, "bad-request", "the change does not read"));
                            }
                            Some(c)
                        } else {
                            None
                        };
                        let chip: Option<ChipIn> = if req.operation == "game-chip-in" {
                            Some(serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-request", "the chip-in does not read"))?)
                        } else {
                            None
                        };
                        // running one takes what running code takes; stopping,
                        // deleting, taking back and listing stay open to a
                        // member winding down (export only), so nothing keeps
                        // running for them
                        let purpose = match (req.operation.as_str(), change.as_ref().map(|c| c.what.as_str())) {
                            ("computer-create" | "game-create", _) | (_, Some("start" | "restart" | "rebuild" | "resize")) => Purpose::JobSubmit,
                            ("game-chip-in", _) if chip.as_ref().is_some_and(|c| c.cpu_millis != 0 || c.memory != 0) => Purpose::JobSubmit,
                            _ => Purpose::ReadExisting,
                        };
                        let account = authority::account_of(accounts, &device, purpose, open, now)
                            .ok_or_else(|| refuse(403, "not-member", "only members' devices ask this"))?;
                        let owner = hex::encode(account);
                        engine.set_allowances(Some(&account), now, &tagger(signer));
                        // chip-ins of givers no longer members go before any
                        // admission (and with each renewal of the names log)
                        if matches!(req.operation.as_str(), "game-create" | "game-change" | "game-chip-in") {
                            let policy = engine.compute_policy.clone();
                            engine.compute.drop_chips(|g| authority::key(g).is_ok_and(|k| accounts.access(&k, Purpose::JobSubmit, now)), &policy, now);
                        }
                        let shown = |e: &Engine, id: &str, k: &crate::compute::Kept| serde_json::json!({
                            "id": id, "name": k.name, "os": k.os, "image": crate::compute::image_of(k), "cpuMillis": k.res.cpu_millis, "memory": k.res.memory,
                            "running": k.running, "trashed": k.trashed,
                            "box": e.state.nodes.get(&k.box_id).map(|n| n.name.clone()).unwrap_or_default(),
                            "boxKey": k.box_key, "rootBytes": k.root_bytes, "homeBytes": k.home_bytes, "kind": k.kind, "ours": k.ours,
                            "unmade": k.unmade, "purging": k.purging, "failed": k.failed,
                            "pending": e.compute.pending(id, k),
                            // its image has a newer version on its box (images.md, Computers)
                            "newerImage": e.state.nodes.get(&k.box_id).is_some_and(|n| n.observed.compute_behind.iter().any(|b| b == id)),
                        });
                        // the boxes as placement sees them, for this member
                        let tag = tagger(signer);
                        let boxes: Vec<crate::compute::Candidate> = engine.state.nodes.values().map(|n| crate::compute::Candidate {
                            id: n.id,
                            key: n.key.clone(),
                            name: n.name.clone(),
                            active: n.lifecycle == crate::scheduler::Lifecycle::Active,
                            ours: engine.fleet.boxes.get(&n.key).is_some_and(|j| tag.tag(&n.key, &account) == j.owner_tag),
                            genuine: engine.pinned.contains(&n.key),
                            capabilities: n.capabilities.clone(),
                            kvm: n.observed.kvm,
                            images: n.observed.compute_images.clone(),
                            jobs: engine.state.jobs_beside_computers(n.id),
                        }).collect();
                        // the member's name on the networks
                        let member = || accounts.names.accounts.iter().find(|a| a.key == account)
                            .map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned())
                            .ok_or_else(|| refuse(403, "not-member", "only members' devices ask this"));
                        let shown_game = |e: &Engine, id: &str, k: &crate::compute::Kept, me: &str| {
                            let chipped = crate::games::chipped(k);
                            serde_json::json!({
                                "id": id, "name": k.name, "game": k.game, "cpuMillis": k.res.cpu_millis, "memory": k.res.memory,
                                "disk": k.root_bytes + k.home_bytes, "rootBytes": k.root_bytes, "homeBytes": k.home_bytes,
                                "where": if k.mine_only { "myHardwareOnly" } else { "any" },
                                "running": k.running, "trashed": k.trashed,
                                "box": e.state.nodes.get(&k.box_id).map(|n| n.name.clone()).unwrap_or_default(),
                                "boxKey": k.box_key, "ours": k.ours, "unmade": k.unmade, "purging": k.purging, "failed": k.failed,
                                "pending": e.compute.pending(id, k),
                                "address": format!("{}.{me}.internal", k.name),
                                "thing": crate::network::game_thing(&k.owner, &k.name),
                                // the owner sees each giver
                                "chipIns": k.chips.iter().map(|(a, r)| serde_json::json!({ "account": a, "cpuMillis": r.cpu_millis, "memory": r.memory })).collect::<Vec<_>>(),
                                "chipped": { "cpuMillis": chipped.cpu_millis, "memory": chipped.memory },
                            })
                        };
                        match req.operation.as_str() {
                            "game-create" => {
                                let ask: crate::games::GameAsk = serde_json::from_str(&req.payload).map_err(|e| refuse(400, "bad-request", &format!("the server does not read: {e}")))?;
                                ask.check().map_err(|e| refuse(400, "bad-server", &e))?;
                                let member = member()?;
                                let on = engine.compute.choose_game(&owner, &ask, &boxes, &engine.compute_policy).map_err(|e| refuse(409, "no-box", &e))?.clone();
                                engine.compute.create_game(&account, &member, &ask, &on, now).map_err(|e| refuse(409, "not-made", &e))?;
                                engine.net.place(&owner, &ask.name, crate::compute::KIND_GAME, &on.key, now).map_err(|e| refuse(400, "bad-server", &e))?;
                                let k = engine.compute.kept[&ask.id].clone();
                                serde_json::to_string(&shown_game(engine, &ask.id, &k, &crate::compute::label(&member))).map_err(|e| e.to_string())?
                            }
                            "game-change" => {
                                let c = change.ok_or("a change")?;
                                let member = member()?;
                                let size = match (c.cpu_millis, c.memory, c.disk) {
                                    (Some(a), Some(b), Some(d)) => Some((a, b, d)),
                                    (None, None, None) => None,
                                    _ => return Err(refuse(400, "bad-request", "a resize names cores, memory and disk")),
                                };
                                let policy = engine.compute_policy.clone();
                                engine.compute.may_change(&hex::encode(account), &c.id, &c.what, &boxes, &policy).map_err(|e| refuse(409, "not-changed", &e))?;
                                let k = engine.compute.change_game(&account, &member, &c.id, &c.what, size, &boxes, &policy, now).map_err(|e| refuse(409, "not-changed", &e))?;
                                // in Trash it is off the networks; back, on them again
                                match c.what.as_str() {
                                    "delete" => engine.net.remove(&owner, &k.name, now),
                                    "restore" => {
                                        engine.net.place(&owner, &k.name, crate::compute::KIND_GAME, &k.box_key, now).map_err(|e| refuse(400, "bad-server", &e))?;
                                    }
                                    _ => {}
                                }
                                serde_json::to_string(&shown_game(engine, &c.id, &k, &crate::compute::label(&member))).map_err(|e| e.to_string())?
                            }
                            "game-chip-in" => {
                                let c = chip.ok_or("a chip-in")?;
                                let amount = crate::compute::Res { cpu_millis: c.cpu_millis, memory: c.memory };
                                // access: the giver on the server's invite list,
                                // as a device of its owner signed it
                                let access = |k: &crate::compute::Kept| -> Result<u64, String> {
                                    let list = c.invites.as_ref().ok_or("chipping in needs the server's invite list, signed by its owner")?;
                                    let mut owner_key = [0u8; 32];
                                    hex::decode_to_slice(&k.owner, &mut owner_key).map_err(|_| "no such game server")?;
                                    if !accounts.access(&owner_key, Purpose::ReadExisting, now) {
                                        return Err("its owner is not a member".into());
                                    }
                                    crate::games::invited(list, &c.server, &owner, |d| {
                                        authority::current(accounts, &owner_key, d).is_ok()
                                    })
                                };
                                let policy = engine.compute_policy.clone();
                                let (_, k, stopped) = engine.compute.chip_in(&owner, &c.server, amount, access, &policy, now).map_err(|e| refuse(409, "not-chipped", &e))?;
                                let total = crate::games::chipped(&k);
                                // others see only the total
                                serde_json::to_string(&serde_json::json!({
                                    "server": c.server, "name": k.name, "running": k.running, "stopped": stopped,
                                    "mine": { "cpuMillis": c.cpu_millis, "memory": c.memory },
                                    "chipped": { "cpuMillis": total.cpu_millis, "memory": total.memory },
                                })).map_err(|e| e.to_string())?
                            }
                            "games" => {
                                let me = crate::compute::label(&member()?);
                                let list: Vec<serde_json::Value> = engine.compute.games_of(&owner).map(|(id, k)| shown_game(engine, id, k, &me)).collect();
                                let named = |hex_owner: &str| accounts.names.accounts.iter().find(|a| hex::encode(a.key) == hex_owner)
                                    .map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned()).unwrap_or_default();
                                let given: Vec<serde_json::Value> = engine.compute.chipped_in_by(&owner).map(|(_, k, mine)| {
                                    let total = crate::games::chipped(k);
                                    serde_json::json!({
                                        "server": crate::network::game_thing(&k.owner, &k.name), "name": k.name, "owner": named(&k.owner), "running": k.running,
                                        "mine": { "cpuMillis": mine.cpu_millis, "memory": mine.memory },
                                        "chipped": { "cpuMillis": total.cpu_millis, "memory": total.memory },
                                    })
                                }).collect();
                                let policy = &engine.compute_policy;
                                let room = |mine_only| engine.compute.room(&owner, mine_only, crate::compute::GAMES_OS, &boxes, policy)
                                    .map(|(r, b)| serde_json::json!({ "cpuMillis": r.cpu_millis, "memory": r.memory, "box": b.name }));
                                let free = engine.compute.free_elsewhere(&owner, policy, None);
                                serde_json::to_string(&serde_json::json!({
                                    "games": list, "chippedIn": given,
                                    "room": { "any": room(false), "mine": room(true) },
                                    "elsewhere": { "running": engine.compute.games_elsewhere(&owner, None), "most": policy.games_elsewhere,
                                        "free": { "cpuMillis": free.cpu_millis, "memory": free.memory } },
                                })).map_err(|e| e.to_string())?
                            }
                            "computer-create" => {
                                let ask: crate::compute::Ask = serde_json::from_str(&req.payload).map_err(|e| refuse(400, "bad-request", &format!("the computer does not read: {e}")))?;
                                ask.check().map_err(|e| refuse(400, "bad-computer", &e))?;
                                let member = accounts.names.accounts.iter().find(|a| a.key == account)
                                    .map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned())
                                    .ok_or_else(|| refuse(403, "not-member", "only members' devices ask this"))?;
                                let on = engine.compute.choose(&owner, &ask, &boxes, &engine.compute_policy).map_err(|e| refuse(409, "no-box", &e))?.clone();
                                engine.compute.create(&account, &member, &ask, &on, now).map_err(|e| refuse(409, "not-made", &e))?;
                                engine.net.place(&owner, &ask.name, "computer", &on.key, now).map_err(|e| refuse(400, "bad-computer", &e))?;
                                let k = engine.compute.kept[&ask.id].clone();
                                serde_json::to_string(&shown(engine, &ask.id, &k)).map_err(|e| e.to_string())?
                            }
                            "computer-change" => {
                                let c = change.ok_or("a change")?;
                                engine.compute.may_change(&hex::encode(account), &c.id, &c.what, &boxes, &engine.compute_policy).map_err(|e| refuse(409, "not-changed", &e))?;
                                let k = engine.compute.change(&account, &c.id, &c.what, now).map_err(|e| refuse(409, "not-changed", &e))?;
                                // in Trash it is off the network; back, on it again
                                match c.what.as_str() {
                                    "delete" => engine.net.remove(&owner, &k.name, now),
                                    "restore" => {
                                        engine.net.place(&owner, &k.name, "computer", &k.box_key, now).map_err(|e| refuse(400, "bad-computer", &e))?;
                                    }
                                    _ => {}
                                }
                                serde_json::to_string(&shown(engine, &c.id, &k)).map_err(|e| e.to_string())?
                            }
                            // how the library's images stand on boxes (images.md,
                            // Building): on the member's own boxes by name, and
                            // for each image how many active boxes have it ready
                            "image-builds" => {
                                let tag = tagger(signer);
                                let mut by: std::collections::BTreeMap<(String, String), (u64, Vec<serde_json::Value>)> = Default::default();
                                for n in engine.state.nodes.values() {
                                    let mine = engine.fleet.boxes.get(&n.key).is_some_and(|j| tag.tag(&n.key, &account) == j.owner_tag);
                                    let active = n.lifecycle == crate::scheduler::Lifecycle::Active;
                                    for b in &n.observed.image_builds {
                                        let e = by.entry((b.image.clone(), b.use_.clone())).or_default();
                                        if active && b.state == "ready" {
                                            e.0 += 1;
                                        }
                                        if mine {
                                            e.1.push(serde_json::json!({ "box": n.name, "state": b.state, "reason": b.reason, "at": b.at }));
                                        }
                                    }
                                }
                                let images: Vec<serde_json::Value> = by.into_iter()
                                    .map(|((image, use_), (ready, boxes))| serde_json::json!({ "image": image, "use": use_, "ready": ready, "boxes": boxes }))
                                    .collect();
                                serde_json::to_string(&serde_json::json!({ "images": images })).map_err(|e| e.to_string())?
                            }
                            _ => {
                                let list: Vec<serde_json::Value> = engine.compute.of(&owner).filter(|(_, k)| k.kind == crate::compute::KIND_COMPUTER).map(|(id, k)| shown(engine, id, k)).collect();
                                // the largest new computer each choice allows now, on one box
                                let room = |mine_only| engine.compute.room(&owner, mine_only, "nixos", &boxes, &engine.compute_policy)
                                    .map(|(r, b)| serde_json::json!({ "cpuMillis": r.cpu_millis, "memory": r.memory, "box": b.name }));
                                serde_json::to_string(&serde_json::json!({ "computers": list, "room": { "any": room(false), "mine": room(true) } })).map_err(|e| e.to_string())?
                            }
                        }
                    }
                    // the names of the owner's sites under Commonty's own
                    // domain (names.rs)
                    "site-names" => {
                        use crate::admin::refuse;
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let device = authority::key(&req.subject)?;
                        let account = authority::account_of(accounts, &device, Purpose::ContentWrite, authority::stays_open(&req.operation, &req.payload), now)
                            .ok_or_else(|| refuse(403, "not-member", "only members' devices ask this"))?;
                        if !engine.sites_under.as_ref().is_some_and(|s| s.owner_only) {
                            return Err(refuse(409, "no-names", "sites have no names of their own here"));
                        }
                        if accounts.names.owner != account {
                            return Err(refuse(403, "owner-only", "only the fleet's owner has sites yet"));
                        }
                        let member = accounts.names.accounts.iter().find(|a| a.key == account).map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned()).unwrap_or_default();
                        let say: crate::names::Say = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-request", "the sites do not read"))?;
                        engine.doors.names.say(&say, &member).map_err(|e| refuse(400, "bad-site", &e))?;
                        engine.doors.names.told(engine.doors.live_id()).to_string()
                    }
                    // a member's own domains for their sites (domains.rs)
                    "site-domain-add" | "site-domain-remove" | "site-domains" => {
                        use crate::admin::refuse;
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct Wish {
                            domain: String,
                            #[serde(default)]
                            site: String,
                        }
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let device = authority::key(&req.subject)?;
                        let add = req.operation == "site-domain-add";
                        // one winding down may look and take away
                        let purpose = if add { Purpose::ContentWrite } else { Purpose::ReadExisting };
                        let who = authority::account_of(accounts, &device, purpose, authority::stays_open(&req.operation, &req.payload), now)
                            .ok_or_else(|| refuse(403, "not-member", "only members' devices ask this"))?;
                        let (account, storage) = (hex::encode(who), hex::encode(authority::storage_of(accounts, &who)?));
                        let Some((sites, limits)) = engine.sites_under.clone().and_then(|s| Some((s.clone(), s.own?))) else {
                            return Err(refuse(409, "no-domains", "sites have no domains of their own yet"));
                        };
                        if add && sites.owner_only && accounts.names.owner != who {
                            return Err(refuse(403, "owner-only", "only the fleet's owner has sites yet"));
                        }
                        if req.operation != "site-domains" {
                            let wish: Wish = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-request", "the domain does not read"))?;
                            let domain = commonty_site_names::Domain::read(&wish.domain).map_err(|e| refuse(400, "bad-domain", e))?;
                            let done = if add {
                                // a site is of the member whose name it ends with
                                let name = accounts.names.accounts.iter().find(|a| a.key == who).map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned());
                                let theirs = commonty_compute_core::sites::parse(&wish.site).is_some_and(|s| s.preview.is_none() && Some(s.member) == name.as_deref());
                                if !theirs {
                                    return Err(refuse(400, "bad-site", "that is no site of yours"));
                                }
                                let ours: Vec<&str> = engine.own_domains.iter().map(String::as_str).chain([sites.domain.as_str()]).collect();
                                engine.domains.add((&account, &storage), &wish.site, &domain, &ours, &limits, now)
                            } else {
                                engine.domains.remove(&account, &domain, now)
                            };
                            done.map_err(|e| refuse(409, "no-domain", &e))?;
                        }
                        serde_json::to_string(&engine.domains.of(&account, &sites.target(), &limits, &|w| w.sign(signer))).map_err(|e| e.to_string())?
                    }
                    // a box asks whether it has joined, and the key its owner controls it with
                    "pair-status" => {
                        let joined = engine.fleet.boxes.get(&req.subject);
                        serde_json::to_string(&serde_json::json!({
                            "joined": joined.is_some(),
                            // a box in the controller's pinned inventory
                            "known": engine.state.nodes.values().any(|n| n.key == req.subject),
                            // in the admin's pinned inventory: its own tunnel is the admin's
                            "pinned": engine.pinned.contains(&req.subject),
                            "owner_key": joined.map(|j| j.owner_key.clone()),
                            "lifecycle": joined.map(|j| j.lifecycle),
                            "joined_at": joined.map(|j| j.joined_at),
                            // the owner's copy sealed to this box, and the
                            // digest of the record it joined under: the box
                            // learns its owner's space from them (boxowner.rs)
                            "to_box": joined.and_then(|j| j.to_box.clone()),
                            "record_digest": joined.map(|j| j.record_digest.clone()),
                        })).map_err(|e| e.to_string())?
                    }
                    // private jobs (docs/design/ci.md, Carrying a private job)
                    "ci-transport" => {
                        let private = engine.fleet.participating(&req.subject);
                        if !private && !engine.takes_public(&req.subject) {
                            return Err("not a box taking part".into());
                        }
                        if req.payload.len() > crate::jobs::MOST_TRANSPORT {
                            return Err("transport record bounds".into());
                        }
                        if private {
                            let mailbox = engine.mailbox(&req.subject)?;
                            engine.jobs.mail.entry(mailbox).or_default().transport = Some(req.payload.clone());
                        }
                        // a placed public job's subject reads it (job-placed)
                        if engine.takes_public(&req.subject) {
                            engine.jobs.public.entry(req.subject.clone()).or_default().transport = Some(req.payload.clone());
                        }
                        "\"kept\"".into()
                    }
                    "job-send" => {
                        let (proof, body) = proven(&req.payload)?;
                        let notice: crate::jobs::JobNotice = serde_json::from_str(&body).map_err(|_| "notice encoding")?;
                        engine.owner_check(&config.fleet, &notice.box_key, &req.subject, &req.nonce, &proof,
                            accounts.map(|(a, _)| a), Purpose::JobSubmit, open, now, &tagger(signer))?;
                        let joined = engine.fleet.boxes.get(&notice.box_key).ok_or("no such box")?;
                        if joined.owner_key != req.subject || !engine.fleet.participating(&notice.box_key) {
                            return Err("only the box's owner sends it jobs, and only while it takes part".into());
                        }
                        if notice.once && engine.jobs.mail.values().any(|m| m.has(&notice.job)) {
                            return Err(crate::admin::refuse(409, "job-taken", "another of your devices has sent this job"));
                        }
                        let mailbox = engine.mailbox(&notice.box_key)?;
                        // a box is not told: one on an older release reads no such field
                        let notice = crate::jobs::JobNotice { once: false, ..notice };
                        engine.jobs.mail.entry(mailbox).or_default().send(notice, now)?;
                        "\"sent\"".into()
                    }
                    // the owner stops a job it sent (docs/design/ci.md,
                    // Failing at once)
                    "job-stop" => {
                        let (proof, body) = proven(&req.payload)?;
                        let (box_key, job): (String, String) = serde_json::from_str(&body).map_err(|_| "stop encoding")?;
                        engine.owner_check(&config.fleet, &box_key, &req.subject, &req.nonce, &proof,
                            accounts.map(|(a, _)| a), Purpose::JobSubmit, open, now, &tagger(signer))?;
                        if engine.fleet.boxes.get(&box_key).is_none_or(|j| j.owner_key != req.subject) {
                            return Err("no such box of yours".into());
                        }
                        let mailbox = engine.mailbox(&box_key)?;
                        engine.jobs.mail.entry(mailbox).or_default().stop(&job, now)?;
                        "\"stopped\"".into()
                    }
                    // "null": the owner's notices (a claimed box); "public":
                    // those and the public ones, claimed or not
                    "job-take" => {
                        let public = match req.payload.as_str() {
                            "null" => false,
                            "\"public\"" => true,
                            _ => return Err("job-take payload".into()),
                        };
                        let private = engine.fleet.participating(&req.subject);
                        if !private && !(public && engine.takes_public(&req.subject)) {
                            return Err("not a box taking part".into());
                        }
                        let mut stop = std::collections::BTreeSet::new();
                        let waiting = if private {
                            let mailbox = engine.mailbox(&req.subject)?;
                            let mail = engine.jobs.mail.entry(mailbox).or_default();
                            mail.expire(now);
                            stop = mail.stop.clone();
                            mail.waiting.clone()
                        } else {
                            vec![]
                        };
                        if !public {
                            serde_json::to_string(&waiting).map_err(|e| e.to_string())?
                        } else {
                            // only notices of jobs placed on this box now
                            let placed: std::collections::BTreeSet<String> = engine.jobs.public.get(&req.subject)
                                .map(|m| m.waiting.iter().filter(|n| engine.placed(&n.job).is_some_and(|(_, k)| k == req.subject))
                                    .map(|n| n.job.clone()).collect())
                                .unwrap_or_default();
                            let open = match engine.jobs.public.get_mut(&req.subject) {
                                Some(m) => {
                                    m.expire(now);
                                    m.waiting.retain(|n| placed.contains(&n.job));
                                    m.take()
                                }
                                None => vec![],
                            };
                            serde_json::to_string(&serde_json::json!({ "private": waiting, "public": open, "stop": stop }))
                                .map_err(|e| e.to_string())?
                        }
                    }
                    "job-report" => {
                        let report: crate::jobs::JobReport = serde_json::from_str(&req.payload).map_err(|_| "report encoding")?;
                        if let Some((a, box_key)) = engine.placed(&report.job) {
                            // a public job: only from the box its current
                            // placement names, kept with that placement
                            if box_key != req.subject {
                                return Err("the job is not placed on this box".into());
                            }
                            if let Some(m) = engine.jobs.public.get_mut(&req.subject) {
                                m.waiting.retain(|n| n.job != report.job);
                            }
                            // its final report ends the window the job is charged
                            if matches!(report.state.as_str(), "candidate" | "failed") {
                                engine.quota.end(&quota::hold_id(&report.job, a.attempt), now, report.ran_seconds);
                            }
                            let kept = crate::jobs::PublicReport { report, box_key, assignment: a.id, attempt: a.attempt };
                            crate::jobs::keep_report(&mut engine.jobs.reports, kept, now)?;
                        } else {
                            if engine.state.jobs.contains_key(&report.job) {
                                return Err("the job is not placed on this box".into());
                            }
                            if !engine.fleet.boxes.contains_key(&req.subject) {
                                return Err("not a box of this fleet".into());
                            }
                            let mailbox = engine.mailbox(&req.subject)?;
                            engine.jobs.mail.entry(mailbox).or_default().report(report, now)?;
                        }
                        "\"kept\"".into()
                    }
                    "job-status" => {
                        let (proof, body) = proven(&req.payload)?;
                        let box_key: String = serde_json::from_str(&body).map_err(|_| "box encoding")?;
                        // a banned member still reads what its jobs left
                        engine.owner_check(&config.fleet, &box_key, &req.subject, &req.nonce, &proof,
                            accounts.map(|(a, _)| a), Purpose::ReadExisting, open, now, &tagger(signer))?;
                        if engine.fleet.boxes.get(&box_key).is_none_or(|j| j.owner_key != req.subject) {
                            return Err("no such box of yours".into());
                        }
                        let mailbox = engine.mailbox(&box_key)?;
                        let mail = engine.jobs.mail.get(&mailbox).cloned().unwrap_or_default();
                        serde_json::to_string(&serde_json::json!({ "transport": mail.transport, "reports": mail.reports }))
                            .map_err(|e| e.to_string())?
                    }
                    // public jobs (docs/design/ci.md, Carrying a public job):
                    // where the subject's job was placed, the box's transport
                    // record and what the box last reported
                    "job-placed" => {
                        let id: String = serde_json::from_str(&req.payload).map_err(|_| "job id encoding")?;
                        let job = engine.state.jobs.get(&id).ok_or("unknown job")?;
                        if job.scope.result_key != req.subject {
                            return Err("not this job's subject".into());
                        }
                        authority::own_job(accounts, &engine.state, &id, &req.subject)?;
                        let placed = engine.placed(&id);
                        // a report only of the placement there is now
                        let report = placed.as_ref().and_then(|(a, k)| {
                            engine.jobs.reports.get(&id)
                                .filter(|r| &r.box_key == k && r.assignment == a.id && r.attempt == a.attempt)
                                .map(|r| r.report.clone())
                        });
                        let answer = match placed {
                            Some((assignment, box_key)) => serde_json::json!({
                                // the box's name: the device finds its storage by it
                                "name": engine.state.nodes.values().find(|n| n.key == box_key).map(|n| n.name.clone()),
                                "assignment": assignment,
                                "transport": engine.jobs.public.get(&box_key).and_then(|m| m.transport.clone()),
                                "box_key": box_key,
                                "report": report,
                            }),
                            None => serde_json::json!({ "assignment": null, "transport": null, "box_key": null, "report": report }),
                        };
                        serde_json::to_string(&answer).map_err(|e| e.to_string())?
                    }
                    "job-public" => {
                        let (accounts, _) = accounts_now()?;
                        let notice: crate::jobs::PublicNotice = serde_json::from_str(&req.payload).map_err(|_| "notice encoding")?;
                        let job = engine.state.jobs.get(&notice.job).ok_or("unknown job")?;
                        if job.scope.result_key != req.subject {
                            return Err("not this job's subject".into());
                        }
                        authority::member(accounts, &job.scope.account, &req.subject, Purpose::JobSubmit, now)?;
                        if engine.placed(&notice.job).is_none_or(|(_, k)| k != notice.box_key) || !engine.takes_public(&notice.box_key) {
                            return Err("the job is not placed on that box".into());
                        }
                        // the run's check assignment: for this box and commit,
                        // and a repository of the submitting account's name
                        let username = authority::key(&job.scope.account).ok()
                            .and_then(|k| accounts.names.accounts.iter().find(|m| m.key == k))
                            .map(|m| String::from_utf8_lossy(m.name.bytes()).into_owned())
                            .ok_or("the account has no name")?;
                        crate::jobs::stub_matches(&notice, &username)?;
                        // placed again: what an earlier placement had goes
                        for (k, m) in engine.jobs.public.iter_mut() {
                            if *k != notice.box_key {
                                m.waiting.retain(|n| n.job != notice.job);
                            }
                        }
                        if engine.jobs.reports.get(&notice.job).is_some_and(|r| r.box_key != notice.box_key) {
                            engine.jobs.reports.remove(&notice.job);
                        }
                        engine.jobs.public.entry(notice.box_key.clone()).or_default().send(notice, now)?;
                        "\"sent\"".into()
                    }
                    // a member's app turns the code a box shows into its key
                    "pair-lookup" => {
                        let (accounts, _) = accounts_now()?;
                        #[derive(serde::Deserialize)]
                        struct Ask { account: String, code: String }
                        let ask: Ask = serde_json::from_str(&req.payload).map_err(|_| "lookup encoding")?;
                        authority::member(accounts, &ask.account, &req.subject, Purpose::FleetParticipation, now)?;
                        let box_key = engine.fleet.lookup(&ask.code, &ask.account, now)?;
                        // the admins' published keys, for sealing the ownership
                        // record: the app checks each against the names log itself
                        let admin_keys: Vec<_> = engine.fleet.admin_keys.values()
                            .filter(|k| k.check(accounts, &fleet).is_ok()).cloned().collect();
                        serde_json::to_string(&serde_json::json!({ "box_key": box_key, "admin_keys": admin_keys }))
                            .map_err(|e| e.to_string())?
                    }
                    // the owner's app asks how its box is, with the key it
                    // made for that box: nothing about whose it is
                    "box-status" => {
                        let (proof, body) = proven(&req.payload)?;
                        let box_key: String = serde_json::from_str(&body).map_err(|_| "box encoding")?;
                        engine.owner_check(&config.fleet, &box_key, &req.subject, &req.nonce, &proof,
                            accounts.map(|(a, _)| a), Purpose::ReadExisting, open, now, &tagger(signer))?;
                        let joined = engine.fleet.boxes.get(&box_key).filter(|j| j.owner_key == req.subject)
                            .ok_or("no such box of yours")?;
                        let node = engine.state.nodes.values().find(|n| n.key == box_key);
                        serde_json::to_string(&serde_json::json!({
                            "name": node.map(|n| n.name.clone()),
                            "lifecycle": joined.lifecycle,
                            "joined_at": joined.joined_at,
                            "seen": node.map_or(0, |n| n.seen),
                            "release": node.map_or(0, |n| n.release_counter),
                            "on_battery": node.is_some_and(|n| engine.on_battery.contains_key(&n.id)),
                            "battery_percent": node.and_then(|n| engine.on_battery.get(&n.id).copied().flatten()),
                            "placed": engine.state.assignments.values()
                                .filter(|a| a.desired && node.is_some_and(|n| n.id == a.box_id)).count(),
                            // for a box joined before the copy sealed to it:
                            // the log position its record names, so the
                            // owner's device can sign that record again
                            "names_count": joined.names_count,
                            "sealed_to_box": joined.to_box.is_some(),
                        })).map_err(|e| e.to_string())?
                    }
                    // a box that joined before boxowner.rs gets its copy
                    // from its owner's app: taken only for the record the
                    // box joined under (its digest)
                    "box-seal" => {
                        use crate::admin::refuse;
                        let (proof, body) = proven(&req.payload)?;
                        let seal: crate::boxowner::Backfill = serde_json::from_str(&body)
                            .map_err(|_| refuse(400, "bad-request", "the copy does not read"))?;
                        engine.owner_check(&config.fleet, &seal.box_key, &req.subject, &req.nonce, &proof,
                            accounts.map(|(a, _)| a), Purpose::ReadExisting, open, now, &tagger(signer))?;
                        engine.fleet.seal_to_box(&seal, &req.subject).map_err(|e| refuse(409, "not-sealed", &e))?;
                        "\"sealed\"".into()
                    }
                    // "is this runner owned by this author": a member's device
                    // or a fleet box asks; the answer is signed and computed
                    // from the keyed tag, nothing kept (ownership.rs)
                    "runner-owner" => {
                        use crate::admin::refuse;
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let device = authority::key(&req.subject)?;
                        let member = authority::account_of(accounts, &device, Purpose::ReadExisting, open, now).is_some();
                        let a_box = engine.state.nodes.values().any(|n| n.key == req.subject) || engine.fleet.participating(&req.subject);
                        if !member && !a_box {
                            return Err(refuse(403, "not-member", "only members' devices and the fleet's boxes ask this"));
                        }
                        let hour = now / 3600;
                        let asked = engine.owner_asks.entry(req.subject.clone()).or_insert((hour, 0));
                        if asked.0 != hour { *asked = (hour, 0); }
                        if asked.1 >= crate::ownership::PER_HOUR {
                            return Err(refuse(429, "owner-asks", "too many questions this hour"));
                        }
                        asked.1 += 1;
                        let ask: crate::ownership::Ask = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-request", "the question does not read"))?;
                        authority::key(&ask.runner)?;
                        let author = authority::key(&ask.author)?;
                        let owned = match engine.fleet.boxes.get(&ask.runner) {
                            Some(j) => tagger(signer).tag(&ask.runner, &author) == j.owner_tag,
                            // a pinned box nobody claimed yet is the fleet owner's
                            None => engine.pinned.contains(&ask.runner) && accounts.names.owner == author,
                        };
                        let mut st = crate::ownership::Statement {
                            fleet: config.fleet.clone(), runner: ask.runner, author: ask.author, owned, at: now, signature: String::new(),
                        };
                        st.signature = hex::encode(signer.sign(&st.bytes()).to_bytes());
                        serde_json::to_string(&st).map_err(|e| e.to_string())?
                    }
                    // where public Git is served now: the names of the boxes
                    // it is placed on, so a member's device pushes a public
                    // repository to one that serves it (git.md); the others
                    // catch up from the device later
                    "git-placement" => {
                        use crate::admin::refuse;
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let device = authority::key(&req.subject)?;
                        let member = authority::account_of(accounts, &device, Purpose::ReadExisting, open, now).is_some();
                        if !member {
                            return Err(refuse(403, "not-member", "only members' devices ask this"));
                        }
                        let mut boxes: Vec<String> = engine.state.assignments.values()
                            .filter(|a| a.service == crate::protocol::GIT_SERVICE && a.desired && a.applied)
                            .filter_map(|a| engine.state.nodes.get(&a.box_id)
                                .filter(|n| n.lifecycle == crate::scheduler::Lifecycle::Active && n.epoch == a.box_epoch && !n.name.is_empty())
                                .map(|n| n.name.clone()))
                            .collect();
                        boxes.sort();
                        boxes.dedup();
                        serde_json::to_string(&serde_json::json!({ "boxes": boxes })).map_err(|e| e.to_string())?
                    }
                    // a box offers the claim ticket its install stick carried
                    "ticket-offer" => {
                        use crate::admin::refuse;
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let o: crate::ticket::Offer = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-ticket", "the ticket does not read"))?;
                        let t = &o.ticket;
                        engine.tickets.retain(|_, p| p.expires > now);
                        // the same box offering its ticket again: as before
                        if engine.tickets.get(&t.id).is_some_and(|p| p.box_key == req.subject && p.digest == t.digest() && !p.used) {
                            "\"waiting\"".into()
                        } else {
                            // signed, and this box holds the stick's secret
                            // (and is the box it is bound to, when bound)
                            let signed = t.signed(&config.fleet) && t.held_by(&req.subject, &o.secret);
                            let member = signed && authority::member(accounts, &t.account, &t.device, Purpose::FleetParticipation, now).is_ok();
                            let unexpired = t.expires > now && t.expires <= now.saturating_add(crate::ticket::MOST_SECONDS);
                            let unused = !engine.tickets.contains_key(&t.id);
                            let unjoined = !engine.fleet.boxes.contains_key(&req.subject)
                                && !engine.tickets.values().any(|p| p.box_key == req.subject && !p.used);
                            if !commonty_control_core::ticket_offer_allowed(signed, member, unexpired, unused, unjoined) {
                                return Err(refuse(403, "ticket-refused", "this ticket adds no box: forged, not this box's, expired, already used, or the box is someone's"));
                            }
                            // one member's tickets never crowd others out: at
                            // most as many waiting or spent as boxes it may still add
                            // (spent tickets are boxes already, counted there)
                            let account = authority::key(&t.account)?;
                            let account_tag = tagger(signer).tag("claim tickets", &account);
                            let allowance = crate::fleet::BOXES_PER_ACCOUNT.saturating_sub(engine.fleet.boxes_of(&account, now, &tagger(signer)));
                            let waiting = |f: &dyn Fn(&crate::ticket::Pending) -> bool| engine.tickets.values().filter(|p| !p.used && f(p)).count();
                            if waiting(&|p| p.account_tag == account_tag) >= allowance
                                || waiting(&|p| p.device == t.device) >= crate::ticket::PER_DEVICE
                            {
                                return Err(refuse(429, "tickets-allowance", "this account has as many boxes waiting as it may add"));
                            }
                            if engine.tickets.len() >= crate::ticket::MOST_PENDING {
                                return Err(refuse(503, "tickets-full", "too many boxes waiting to be added; try again later"));
                            }
                            engine.tickets.insert(t.id.clone(), crate::ticket::Pending {
                                box_key: req.subject.clone(), device: t.device.clone(), digest: t.digest(), expires: t.expires,
                                used: false, bound: t.bound.is_some(), account_tag,
                            });
                            "\"waiting\"".into()
                        }
                    }
                    // a member's app asks for the claims waiting for this device
                    "ticket-pending" => {
                        let (accounts, _) = accounts.ok_or_else(|| crate::admin::refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let waiting: Vec<_> = engine.tickets.iter()
                            .filter(|(_, p)| p.device == req.subject && !p.used && p.expires > now)
                            .map(|(id, p)| serde_json::json!({ "ticket": id, "box_key": p.box_key, "bound": p.bound }))
                            .collect();
                        let admin_keys: Vec<_> = engine.fleet.admin_keys.values()
                            .filter(|k| k.check(accounts, &fleet).is_ok()).cloned().collect();
                        serde_json::to_string(&serde_json::json!({ "claims": waiting, "admin_keys": admin_keys }))
                            .map_err(|e| e.to_string())?
                    }
                    // the app that signed the ticket completes the claim
                    "ticket-claim" => {
                        use crate::admin::refuse;
                        let (accounts, count) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let c: crate::ticket::Completion = serde_json::from_str(&req.payload).map_err(|_| refuse(400, "bad-claim", "the claim does not read"))?;
                        let p = engine.tickets.get(&c.ticket.id).cloned();
                        let pending = p.as_ref().is_some_and(|p| !p.used && p.box_key == c.box_key);
                        let same_ticket = p.as_ref().is_some_and(|p| p.digest == c.ticket.digest()) && c.ticket.signed(&config.fleet);
                        let same_device = c.ticket.device == req.subject && p.as_ref().is_some_and(|p| p.device == req.subject);
                        let same_account = c.record.account == c.ticket.account;
                        let record_current = authority::key(&c.record.device).ok() == authority::key(&req.subject).ok()
                            && authority::key(&c.box_key).is_ok_and(|b| c.record.check_current(accounts, count, &fleet, &b).is_ok())
                            && authority::member(accounts, &c.ticket.account, &req.subject, Purpose::FleetParticipation, now).is_ok();
                        let unexpired = c.ticket.expires > now;
                        if !commonty_control_core::ticket_complete_allowed(pending, same_ticket, same_device, same_account, record_current, unexpired) {
                            return Err(refuse(403, "claim-refused", "only the device that signed the ticket completes its claim, once, before it expires"));
                        }
                        engine.fleet.take(&c.box_key, &c.owner_key, &c.record, &c.sealed, c.to_box.as_deref(), accounts, count, &fleet, now, &tagger(signer))
                            .map_err(|e| refuse(409, "not-taken", &e))?;
                        if let Some(p) = engine.tickets.get_mut(&c.ticket.id) {
                            p.used = true;
                        }
                        "\"joined\"".into()
                    }
                    // the fleet owner's app asks which pinned boxes have no
                    // owner yet, to claim them (no screen, no code)
                    "pin-unowned" => {
                        let (accounts, _) = accounts.ok_or_else(|| crate::admin::refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let account: String = serde_json::from_str(&req.payload).map_err(|_| crate::admin::refuse(400, "bad-request", "account encoding"))?;
                        engine.fleet_owner_check(accounts, &account, &req.subject, open, now)?;
                        let unowned: Vec<&String> = engine.pinned.iter().filter(|k| !engine.fleet.boxes.contains_key(*k)).collect();
                        // each pinned box's name (home1), for the owner's own list of boxes
                        let names: BTreeMap<&String, &String> = engine.state.nodes.values()
                            .filter(|n| engine.pinned.contains(&n.key)).map(|n| (&n.key, &n.name)).collect();
                        let admin_keys: Vec<_> = engine.fleet.admin_keys.values()
                            .filter(|k| k.check(accounts, &fleet).is_ok()).cloned().collect();
                        serde_json::to_string(&serde_json::json!({ "boxes": unowned, "names": names, "admin_keys": admin_keys }))
                            .map_err(|e| e.to_string())?
                    }
                    // the fleet owner's device claims a pinned box nobody owns
                    "pin-claim" => {
                        let (accounts, count) = accounts.ok_or_else(|| crate::admin::refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let claim: PinClaim = serde_json::from_str(&req.payload).map_err(|_| crate::admin::refuse(400, "bad-request", "claim encoding"))?;
                        let speaks = engine.fleet_owner_check(accounts, &claim.record.account, &req.subject, open, now).is_ok();
                        let box_key = authority::key(&claim.box_key)?;
                        let record_current = authority::key(&claim.record.device)? == authority::key(&req.subject)?
                            && claim.record.check_current(accounts, count, &fleet, &box_key).is_ok();
                        let fleet_owner = authority::key(&claim.record.account).is_ok_and(|a| accounts.names.owner == a);
                        let pinned = engine.pinned.contains(&claim.box_key);
                        let unowned = !engine.fleet.boxes.contains_key(&claim.box_key);
                        if !commonty_control_core::pin_claim_allowed(fleet_owner, speaks, record_current, pinned, unowned) {
                            return Err(crate::admin::refuse(403, "not-claimable",
                                "only the fleet owner's own device claims a pinned box nobody owns, with a current record"));
                        }
                        engine.fleet.take(&claim.box_key, &claim.owner_key, &claim.record, &claim.sealed, claim.to_box.as_deref(), accounts, count, &fleet, now, &tagger(signer))
                            .map_err(|e| crate::admin::refuse(409, "not-taken", &e))?;
                        "\"joined\"".into()
                    }
                    // a member's device claims the code a box shows
                    "pair-claim" => {
                        let (accounts, count) = accounts_now()?;
                        let claim: crate::fleet::Claim = serde_json::from_str(&req.payload).map_err(|_| "claim encoding")?;
                        engine.fleet.claim(&claim, &authority::key(&req.subject)?, accounts, count, &fleet, now, &tagger(signer))?;
                        "\"joined\"".into()
                    }
                    // the owner's app pauses, resumes or retires its box
                    "box-owner" => {
                        let (proof, body) = proven(&req.payload)?;
                        let order: crate::fleet::OwnerOrder = serde_json::from_str(&body).map_err(|_| "order encoding")?;
                        // going away is a notice anyone of the account gives;
                        // coming back needs the account in good standing
                        let purpose = if order.change == "resume" { Purpose::FleetParticipation } else { Purpose::ReadExisting };
                        engine.owner_check(&config.fleet, &order.box_key, &req.subject, &req.nonce, &proof,
                            accounts.map(|(a, _)| a), purpose, open, now, &tagger(signer))?;
                        let lifecycle = engine.fleet.owner(&order, &req.subject)?;
                        engine.apply_registry(&order.box_key)?;
                        // resumed: the box takes work again at once
                        if engine.fleet.participating(&order.box_key) {
                            // a joined box's owner brings it back: its pause
                            // is not a pin's exclusion
                            let suffix = format!("/{}", order.box_key);
                            engine.excluded.retain(|k, _| !k.ends_with(&suffix));
                            for n in engine.state.nodes.values_mut().filter(|n| n.key == order.box_key) {
                                n.lifecycle = crate::scheduler::Lifecycle::Active;
                            }
                            engine.reconcile(now)?;
                        }
                        serde_json::to_string(&lifecycle).map_err(|e| e.to_string())?
                    }
                    // an admin publishes the key ownership records are sealed to
                    "admin-key" => {
                        let (accounts, _) = accounts_now()?;
                        let k: commonty_accounts_worker::ownership::AdminKey = serde_json::from_str(&req.payload).map_err(|_| "admin key encoding")?;
                        if k.device != req.subject { return Err("admin key signed by another device".into()); }
                        engine.fleet.publish_admin_key(&k, accounts, &fleet)?;
                        "\"published\"".into()
                    }
                    // an admin lists, removes or re-seals joined boxes
                    "admin-boxes" => {
                        let (accounts, count) = accounts_now()?;
                        let order: crate::fleet::AdminOrder = serde_json::from_str(&req.payload).map_err(|_| "admin order encoding")?;
                        if hex::encode(order.command.by) != req.subject { return Err("admin order signed by another device".into()); }
                        // refused orders say so as a 403, never as a fault
                        let answer = engine.fleet.admin(&order, accounts, count, &fleet, now)
                            .map_err(|e| crate::admin::refuse(403, "refused", &e))?;
                        for b in &order.remove { engine.apply_registry(b)?; }
                        serde_json::to_string(&answer).map_err(|e| e.to_string())?
                    }
                    // a current admin's order, checked against the names log
                    "admin" => {
                        use crate::admin::refuse;
                        let (accounts, count) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let order: crate::admin::Order = serde_json::from_str(&req.payload)
                            .map_err(|_| refuse(400, "bad-order", "the order does not read"))?;
                        if hex::encode(order.command.by) != req.subject {
                            return Err(refuse(403, "not-signer", "admin order signed by another device"));
                        }
                        let answer = engine.admin(&config.fleet, &order, accounts, count, now)?;
                        serde_json::to_string(&answer).map_err(|e| e.to_string())?
                    }
                    // a member confirms an entitlement (a Windows licence of an
                    // edition): the attestation their device signed, kept as signed
                    "entitlement" => {
                        use crate::admin::refuse;
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let a: crate::entitlement::Attestation = serde_json::from_str(&req.payload)
                            .map_err(|_| refuse(400, "bad-entitlement", "the attestation does not read"))?;
                        if a.at > now.saturating_add(crate::wire::CLOCK_SKEW) || now.saturating_sub(a.at) > crate::entitlement::FRESH {
                            return Err(refuse(409, "expired", "the attestation is not current; sign it again"));
                        }
                        a.check(&config.fleet, accounts, now).map_err(|e| refuse(403, "not-attested", &e))?;
                        let reference = crate::entitlement::reference(&config.fleet, &a.account, &a.kind);
                        if engine.state.entitlements.len() >= crate::entitlement::MOST && !engine.state.entitlements.contains_key(&reference) {
                            return Err(refuse(503, "entitlements-full", "too many entitlements held; try later"));
                        }
                        engine.state.entitlements.insert(reference.clone(), a);
                        serde_json::to_string(&reference).map_err(|e| e.to_string())?
                    }
                    // the member takes it back, from any current device of the account
                    "entitlement-revoke" => {
                        use crate::admin::refuse;
                        let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
                        let r: crate::entitlement::Revoke = serde_json::from_str(&req.payload)
                            .map_err(|_| refuse(400, "bad-entitlement", "the request does not read"))?;
                        authority::member(accounts, &r.account, &req.subject, Purpose::ReadExisting, now)
                            .map_err(|e| refuse(403, "not-member", &e))?;
                        let reference = crate::entitlement::reference(&config.fleet, &r.account, &r.kind);
                        engine.state.entitlements.remove(&reference).ok_or_else(|| refuse(404, "no-such-entitlement", "no such entitlement"))?;
                        "\"revoked\"".into()
                    }
                    // what is left of an account's public CI minutes this month
                    "allowance" => {
                        let (accounts, _) = accounts_now()?;
                        let account: String = serde_json::from_str(&req.payload).map_err(|_| "account encoding")?;
                        authority::member(accounts, &account, &req.subject, Purpose::ReadExisting, now)?;
                        serde_json::to_string(&engine.quota.left(&account, now)).map_err(|e| e.to_string())?
                    }
                    "submit" | "renew" => {
                        let (accounts, _) = accounts_now()?;
                        let submission: JobSubmission =
                            serde_json::from_str(&req.payload).map_err(|_| "job encoding")?;
                        submission.validate()?;
                        // an entitlement is only its own account's to use
                        for need in &submission.needs {
                            if let crate::protocol::Requirement::Entitlement(r) = need {
                                if engine.state.entitlements.get(r).is_none_or(|e| e.account != submission.account) {
                                    return Err(crate::admin::refuse(403, "not-entitled", "that entitlement is not this account's"));
                                }
                            }
                        }
                        let mut scope = authority::scope(
                            &engine.state,
                            accounts,
                            &submission.account,
                            &req.subject,
                            &submission.scope_digest()?,
                            submission.minutes,
                            now,
                        )?;
                        scope.effect = submission.effect;
                        let contract = &engine
                            .state
                            .services
                            .get(&submission.service)
                            .ok_or("service unavailable")?
                            .digest;
                        scope.resource_targets = engine
                            .state
                            .nodes
                            .values()
                            .filter(|node| {
                                engine
                                    .resources
                                    .permits(&submission, contract, node, now)
                                    .is_ok()
                            })
                            .map(|node| node.id)
                            .collect();
                        let existing = engine.state.jobs.get(&submission.id);
                        let attempt = if let Some(old) = existing {
                            // the same name from another device, or with other
                            // keys: a schedule's job, submitted already
                            if old.scope.result_key != req.subject || old.submission.scope_digest()? != submission.scope_digest()? {
                                return Err(crate::admin::refuse(409, "job-taken", "this job was submitted already"));
                            }
                            if old.status != JobStatus::Queued
                            {
                                return Err("job is not an authorized queued retry".into());
                            }
                            old.attempt.checked_add(1).ok_or("attempt exhausted")?
                        } else {
                            1
                        };
                        engine.quota.reserve(
                            &quota::hold_id(&submission.id, attempt),
                            &submission.account,
                            submission.minutes,
                            now,
                        )?;
                        if existing.is_some() {
                            engine
                                .state
                                .jobs
                                .get_mut(&submission.id)
                                .ok_or("job missing")?
                                .scope = scope;
                        } else {
                            engine.state.admit_job(submission, scope, now)?;
                        }
                        engine.reconcile(now)?;
                        "\"queued\"".into()
                    }
                    "start" | "prepare" => {
                        let (accounts, _) = accounts_now()?;
                        let mut permit: StartPermit = serde_json::from_str(&req.payload)
                            .map_err(|_| "start permit encoding")?;
                        let assignment = engine
                            .state
                            .assignments
                            .get(&permit.assignment)
                            .ok_or("unknown start assignment")?;
                        let job = assignment.job.as_ref().ok_or("not a job assignment")?;
                        if !assignment.desired || job.subject != req.subject {
                            return Err("start assignment is no longer authorized".into());
                        }
                        let account = engine.state.jobs.get(&job.job).map(|j| j.scope.account.clone()).ok_or("job absent")?;
                        authority::member(accounts, &account, &req.subject, Purpose::JobSubmit, now)?;
                        engine.eligible(job, now)?;
                        permit.execute = req.operation == "start";
                        permit.scope = crate::protocol::start_scope(job, &permit.input)?;
                        if permit.execute
                            && engine.quota.start(&quota::hold_id(&job.job, job.attempt), now)? != job.budget_minutes
                        {
                            return Err("execution budget differs from quota hold".into());
                        }
                        serde_json::to_string(&permit).map_err(|e| e.to_string())?
                    }
                    "commit" => {
                        let (accounts, _) = accounts_now()?;
                        let commit: EffectCommit = serde_json::from_str(&req.payload)
                            .map_err(|_| "effect commit encoding")?;
                        let assignment = engine
                            .state
                            .assignments
                            .get(&commit.grant.assignment)
                            .and_then(|a| a.job.as_ref())
                            .ok_or("effect assignment absent")?;
                        if assignment.subject != req.subject {
                            return Err("not this effect subject".into());
                        }
                        let account = engine.state.jobs.get(&assignment.job).map(|j| j.scope.account.clone()).ok_or("job absent")?;
                        authority::member(accounts, &account, &req.subject, Purpose::JobSubmit, now)?;
                        engine.eligible(assignment, now)?;
                        let result = engine.receiver.commit(
                            &engine.state,
                            &config.fleet,
                            &commit.grant,
                            commit.bytes,
                            now,
                        )?;
                        serde_json::to_string(&result).map_err(|e| e.to_string())?
                    }
                    "inspect-effect" => {
                        let operation: String =
                            serde_json::from_str(&req.payload).map_err(|_| "effect id encoding")?;
                        let commit = engine
                            .receiver
                            .commits
                            .get(&operation)
                            .ok_or("unknown committed effect")?;
                        if engine
                            .state
                            .jobs
                            .get(&commit.job)
                            .is_none_or(|j| j.scope.result_key != req.subject)
                        {
                            return Err("not this effect subject".into());
                        }
                        authority::own_job(accounts, &engine.state, &commit.job, &req.subject)?;
                        serde_json::to_string(commit).map_err(|e| e.to_string())?
                    }
                    "approve" => {
                        let (accounts, _) = accounts_now()?;
                        let approval: Approval =
                            serde_json::from_str(&req.payload).map_err(|_| "approval encoding")?;
                        let job = engine
                            .state
                            .jobs
                            .get(&approval.result.job)
                            .ok_or("unknown job")?;
                        if job.scope.result_key != req.subject {
                            return Err("not this job's verifier".into());
                        }
                        authority::member(accounts, &job.scope.account, &req.subject, Purpose::JobSubmit, now)?;
                        let assigned = engine
                            .state
                            .assignments
                            .get(&approval.result.assignment)
                            .and_then(|a| a.job.as_ref())
                            .ok_or("approval assignment absent")?;
                        if assigned.job != approval.result.job {
                            return Err("approval names another job's assignment".into());
                        }
                        let hold_id = quota::hold_id(&approval.result.job, approval.result.attempt);
                        let hold = engine.quota.holds.get(&hold_id).ok_or("result quota hold absent")?;
                        let minutes = if approval.result.effect_outcome == crate::protocol::EffectOutcome::Unknown {
                            hold.minutes
                        } else {
                            quota::terminal_minutes(hold, now)?
                        };
                        let result = engine.state.accept_result(approval.result)?;
                        engine.quota.settle(&hold_id, Some(minutes))?;
                        engine.settle_retired()?;
                        serde_json::to_string(&result).map_err(|e| e.to_string())?
                    }
                    "resource-release" => {
                        let released:crate::resources::Released=serde_json::from_str(&req.payload).map_err(|_|"resource release encoding")?;
                        let a=engine.state.assignments.get(&released.assignment).ok_or("release assignment absent")?;
                        if released.controller_epoch!=engine.state.epoch||released.generation!=a.generation{return Err("resource receipt belongs to an obsolete controller/assignment".into())}
                        engine.state.resource_released(released.assignment,&released.resource,&req.subject)?;
                        engine.reconcile(now)?;
                        "\"released\"".into()
                    }
                    "target" => {
                        let id:u64=serde_json::from_str(&req.payload).map_err(|_|"assignment ID encoding")?;
                        let a=engine.state.assignments.get(&id).ok_or("assignment absent")?;
                        let job=a.job.as_ref().ok_or("not a job assignment")?;
                        if job.subject!=req.subject{return Err("not this job subject".into())}
                        authority::own_job(accounts, &engine.state, &job.job, &req.subject)?;
                        let node=engine.state.nodes.get(&a.box_id).ok_or("target absent")?;
                        serde_json::to_string(&serde_json::json!({"assignment":job,"box_key":node.key})).map_err(|e|e.to_string())?
                    }
                    "inspect" | "cancel" => {
                        let id: String =
                            serde_json::from_str(&req.payload).map_err(|_| "job id encoding")?;
                        let job = engine.state.jobs.get(&id).ok_or("unknown job")?;
                        if job.scope.result_key != req.subject {
                            return Err("not this job's subject".into());
                        }
                        authority::own_job(accounts, &engine.state, &id, &req.subject)?;
                        // A banned uploader may still read/download their data.
                        if req.operation == "cancel" {
                            let queued = job.status == JobStatus::Queued;
                            let attempt = job.attempt.checked_add(1).ok_or("attempt exhausted")?;
                            engine.state.cancel_job(&id)?;
                            if queued {
                                let hold = quota::hold_id(&id, attempt);
                                if engine.quota.holds.contains_key(&hold) {
                                    engine.quota.settle(&hold, None)?;
                                }
                            }
                            engine.settle_retired()?;
                        }
                        serde_json::to_string(&engine.state.jobs[&id]).map_err(|e| e.to_string())?
                    }
                    _ => return Err("unsupported client operation".into()),
                }
            };
            let reply = engine.reply(
                config,
                req.subject.clone(),
                "client-v2".into(),
                payload,
                now,
                signer,
            )?;
            engine.record(journal, fingerprint, reply, now)
        })
    }
    /// What is done goes: jobs a day after they were accepted or canceled,
    /// boxes out of placement once nothing refers to them, joined boxes a
    /// month after they left. Nothing here is needed for a decision.
    fn forget(&mut self, now: u64) {
        let referenced: std::collections::BTreeSet<String> = self.state.assignments.values()
            .filter_map(|a| a.job.as_ref().map(|j| j.job.clone())).collect();
        self.state.jobs.retain(|id, j| {
            !(matches!(j.status, JobStatus::Accepted | JobStatus::Canceled)
                && j.finished_at.saturating_add(86400) <= now
                && !referenced.contains(id))
        });
        let used: std::collections::BTreeSet<u64> = self.state.assignments.values().map(|a| a.box_id).collect();
        self.tombstone();
        self.state.nodes.retain(|id, n| n.lifecycle == crate::scheduler::Lifecycle::Active || used.contains(id));
        self.fleet.forget(now);
        // spent and waiting tickets go once they expire: an expired one adds
        // nothing however often it is offered
        self.tickets.retain(|_, p| p.expires > now);
        self.owner_asks.retain(|_, (h, _)| *h == now / 3600);
        // tombstones past saying, and things on boxes out of placement
        let active: std::collections::BTreeSet<String> = self.state.nodes.values()
            .filter(|n| n.lifecycle == crate::scheduler::Lifecycle::Active).map(|n| n.key.clone()).collect();
        self.net.forget(&active, now);
        self.compute.forget(now);
        // a box's jobs mail is its ownership's: gone when the box leaves or
        // is added again (a new ownership has a new mailbox)
        let live: std::collections::BTreeSet<String> = self.fleet.boxes.iter()
            .filter(|(k, _)| self.fleet.participating(k))
            .filter_map(|(k, _)| self.mailbox(k).ok())
            .collect();
        self.jobs.mail.retain(|k, _| live.contains(k));
        // public jobs' mail goes with the box's placement
        let nodes: std::collections::BTreeSet<String> = self.state.nodes.values()
            .filter(|n| n.lifecycle == crate::scheduler::Lifecycle::Active).map(|n| n.key.clone()).collect();
        self.jobs.public.retain(|k, _| nodes.contains(k));
        // and with the job's placement: notices and reports of an earlier
        // placement or attempt go
        let placed: BTreeMap<String, (String, u64, u64)> = self.state.assignments.values().filter(|a| a.desired)
            .filter_map(|a| {
                let j = a.job.as_ref()?;
                Some((j.job.clone(), (self.state.nodes.get(&a.box_id)?.key.clone(), j.id, j.attempt)))
            })
            .collect();
        for (k, m) in self.jobs.public.iter_mut() {
            m.waiting.retain(|n| placed.get(&n.job).is_some_and(|p| &p.0 == k));
        }
        self.jobs.reports.retain(|job, r| {
            r.report.at.saturating_add(crate::jobs::WAIT_SECONDS) > now
                && placed.get(job).is_some_and(|p| p.0 == r.box_key && p.1 == r.assignment && p.2 == r.attempt)
        });
    }
    /// A box takes public jobs while the controller places work on it,
    /// claimed or not
    pub fn takes_public(&self, box_key: &str) -> bool {
        self.state.nodes.values().any(|n| n.key == box_key && n.lifecycle == crate::scheduler::Lifecycle::Active)
    }
    /// A box takes part as a front door for public sites: active, never
    /// taken out, and (a joined box) still taking part in the fleet
    pub fn fleet_takes(&self, box_key: &str) -> bool {
        self.state.nodes.values().any(|n| n.key == box_key && n.lifecycle == crate::scheduler::Lifecycle::Active && !self.was_excluded(n.id, &n.key))
            && (!self.fleet.boxes.contains_key(box_key) || self.fleet.participating(box_key))
    }
    /// Where a public service is reached: (box, its placement when the
    /// controller made it, origin). A box that places its own copies is a
    /// front door whether it holds one or not, which the controller does not
    /// know; any other box only where it is placed and says it runs.
    pub fn fronts(&self, service: u64) -> Vec<(u64, Option<&crate::scheduler::Assignment>, String)> {
        let replicated = self.state.services.get(&service).is_some_and(|s| s.contract.mode == crate::contracts::Mode::Replicated);
        self.state
            .nodes
            .values()
            .filter(|n| self.fleet_takes(&n.key))
            .filter_map(|n| {
                let origin = n.origins.get(&service)?.clone();
                if replicated && n.places_copies() {
                    return Some((n.id, None, origin));
                }
                let a = self.state.assignments.values().find(|a| a.service == service && a.box_id == n.id && a.box_epoch == n.epoch && a.desired && a.applied)?;
                Some((n.id, Some(a), origin))
            })
            .collect()
    }
    /// Where a job is placed now: its assignment and the box's key
    pub fn placed(&self, job: &str) -> Option<(crate::protocol::JobAssignment, String)> {
        self.state.assignments.values().filter(|a| a.desired).find_map(|a| {
            let j = a.job.as_ref().filter(|j| j.job == job)?;
            let node = self.state.nodes.get(&a.box_id)?;
            Some((j.clone(), node.key.clone()))
        })
    }
    /// A joined box's jobs mailbox: its key and this ownership (when it was
    /// added, and by whom as the controller tags it), so mail under one
    /// ownership is never read under the next
    pub fn mailbox(&self, box_key: &str) -> Result<String, String> {
        let j = self.fleet.boxes.get(box_key).ok_or("no such box")?;
        Ok(format!("{box_key}/{}/{}", j.joined_at, j.owner_tag))
    }
    /// Remembers every box out of placement before it can be forgotten.
    pub fn tombstone(&mut self) {
        for n in self.state.nodes.values() {
            if n.lifecycle != crate::scheduler::Lifecycle::Active {
                let e = self.excluded.entry(format!("{}/{}", n.id, n.key)).or_insert(0);
                *e = (*e).max(n.epoch);
            }
        }
        // bounded: the oldest-numbered go first past 4096
        while self.excluded.len() > 4096 {
            let first = self.excluded.keys().next().cloned();
            if let Some(k) = first { self.excluded.remove(&k); }
        }
    }
    /// Whether a box (by id or key) was ever taken out.
    pub fn was_excluded(&self, id: u64, key: &str) -> bool {
        let prefix = format!("{id}/");
        let suffix = format!("/{key}");
        self.excluded.keys().any(|k| k.starts_with(&prefix) || k.ends_with(&suffix))
    }
    /// A job assignment may still run: its box is active, it is still the
    /// job's assignment, and its named resources are still granted.
    fn eligible(&self, job: &crate::protocol::JobAssignment, now: u64) -> Result<(), String> {
        let node = self.state.nodes.get(&job.box_id).ok_or("target absent")?;
        if node.lifecycle != crate::scheduler::Lifecycle::Active || node.epoch != job.box_epoch {
            return Err("assigned box is no longer eligible".into());
        }
        self.resources.permits_assignment(job, node, now)
    }
    /// A joined box that is no longer active in the registry (paused,
    /// retired or removed) gets no work and loses what it has, at once.
    /// Each member's allowance in all (compute.md, Allowance), for those with
    /// computers or servers, and `asking`: the whole of every box they added
    /// that is in the signed inventory, active and heard from within
    /// `BOX_GRACE`, sized by its signed release, never by what it reports
    fn set_allowances(&mut self, asking: Option<&[u8; 32]>, now: u64, tag: &crate::fleet::Tagger) {
        let mut members: std::collections::BTreeSet<[u8; 32]> =
            self.compute.kept.values().flat_map(|k| std::iter::once(&k.owner).chain(k.chips.keys())).filter_map(|o| hex::decode(o).ok()?.try_into().ok()).collect();
        members.extend(asking.copied());
        let counted: Vec<(&str, &str, commonty_compute_core::placement::Res, u64, bool)> = self
            .state
            .nodes
            .values()
            .filter(|n| n.lifecycle == crate::scheduler::Lifecycle::Active)
            .filter(|n| n.seen != 0 && now.saturating_sub(n.seen) < BOX_GRACE)
            .filter_map(|n| {
                let joined = self.fleet.boxes.get(&n.key).filter(|j| j.lifecycle == crate::fleet::Lifecycle::Active)?;
                let size = crate::compute::size_of(&n.capabilities)?.core();
                Some((n.key.as_str(), joined.owner_tag.as_str(), size, n.id, self.pinned.contains(&n.key)))
            })
            .collect();
        let least = self.compute_policy.always_on.core();
        self.compute.allowances = members
            .iter()
            .map(|m| {
                let all_theirs: Vec<_> = counted.iter().filter(|c| tag.tag(c.0, m) == c.1).collect();
                let sizes: Vec<_> = all_theirs.iter().map(|c| c.2).collect();
                let own = crate::compute::Res::of(commonty_compute_core::placement::whole(&sizes, Default::default()));
                let genuine: Vec<_> = all_theirs.iter().filter(|c| c.4).collect();
                let sizes: Vec<_> = genuine.iter().map(|c| c.2).collect();
                let all = crate::compute::Res::of(commonty_compute_core::placement::whole(&sizes, least));
                (hex::encode(m), crate::compute::Counted { all, boxes: genuine.iter().map(|c| c.3).collect(), own })
            })
            .collect();
    }

    pub fn apply_registry(&mut self, box_key: &str) -> Result<(), String> {
        if self.fleet.participating(box_key) {
            return Ok(());
        }
        let excluded: Vec<_> = self.state.nodes.values()
            .filter(|n| n.key == box_key && n.lifecycle == crate::scheduler::Lifecycle::Active)
            .map(|n| (n.id, n.epoch)).collect();
        let revision = self.state.authority_revision.saturating_add(1);
        for (id, epoch) in excluded {
            self.state.exclude(id, epoch, revision, crate::scheduler::Lifecycle::Revoked)?;
        }
        Ok(())
    }
    /// After the names log moved: jobs of accounts that may no longer start
    /// jobs (banned) are canceled, and placement may go on until `until`.
    pub fn accounts_changed(&mut self, fleet: &str, accounts: &Accounts, count: u64, now: u64, until: u64, signer: &SigningKey) -> Result<(), String> {
        self.transaction(|e| {
            e.accounts_count = e.accounts_count.max(count);
            // an attestation counts only while its device is a current way of
            // the account (a removed device's stops counting) and the account
            // may submit jobs; one that no longer checks goes
            e.state.entitlements.retain(|_, x| x.check(fleet, accounts, now).is_ok());
            // a banned or removed member's boxes count as leaving at once:
            // no new work, and what they ran is placed elsewhere
            for b in e.fleet.drop_banned(accounts, now, &tagger(signer)) {
                e.apply_registry(&b)?;
            }
            // a closed account's computers go to Trash; restored, back;
            // expired, purged after 90 days of this controller's clock and
            // the boxes' signed time (accounts.md, Closing an account)
            for c in &accounts.closing {
                use commonty_accounts_worker::closing::Status;
                match c.status {
                    Status::Open => e.compute.reopen_owner(&c.account, now),
                    Status::Closed { index, .. } => e.compute.close_owner(&c.account, index, now),
                    Status::Expired { index, .. } => {
                        e.compute.close_owner(&c.account, index, now);
                        e.compute.purge_owner(&c.account, now);
                    }
                }
            }
            // a ban's terminal purge: its computers purged at once
            for p in &accounts.policies {
                if matches!(p.status, commonty_accounts_core::policy::Status::Purged { .. }) {
                    e.compute.purge_banned(&p.account, now);
                }
            }
            // what a member who is one no more chipped in to game servers
            // goes; it cannot fail, so it never undoes the steps around it
            let policy = e.compute_policy.clone();
            e.set_allowances(None, now, &tagger(signer));
            e.compute.drop_chips(|g| authority::key(g).is_ok_and(|k| accounts.access(&k, Purpose::JobSubmit, now)), &policy, now);
            e.state.authority_until = e.state.authority_until.max(until);
            let canceled: Vec<_> = e.state.jobs.iter()
                .filter(|(_, j)| !matches!(j.status, JobStatus::Accepted | JobStatus::Canceled))
                .filter(|(_, j)| authority::key(&j.scope.account).map_or(true, |a| !accounts.access(&a, Purpose::JobSubmit, now)))
                .map(|(id, _)| id.clone()).collect();
            for id in canceled {
                let j = &e.state.jobs[&id];
                let hold = quota::hold_id(&id, j.attempt.saturating_add(1));
                if j.status == JobStatus::Queued && e.quota.holds.contains_key(&hold) {
                    e.quota.settle(&hold, None)?;
                }
                e.state.cancel_job(&id)?;
            }
            e.reconcile(now)
        })
    }
    fn settle_retired(&mut self) -> Result<(), String> {
        // These destinations are the durable state itself: route reads and
        // verified result inspection observe the same published manifest.
        // An alert has no recipient that acknowledges it; an Assign or Stop for a box
        // no longer in the fleet has none at all. Unacknowledged, either kept
        // the alarm busy and the outbox growing for good.
        let nodes = &self.state.nodes;
        for event in &mut self.state.outbox {
            let settled = match &event.kind {
                crate::scheduler::EventKind::Route { .. } | crate::scheduler::EventKind::Result { .. } => true,
                crate::scheduler::EventKind::Alert { .. } => true,
                crate::scheduler::EventKind::Assign { box_id, .. } | crate::scheduler::EventKind::Stop { box_id, .. } => !nodes.contains_key(box_id),
            };
            if settled {
                event.acknowledged = true;
            }
        }
        for job in self
            .state
            .jobs
            .values_mut()
            .filter(|j| j.status == JobStatus::Held)
        {
            let receipt = self.receiver.fences.contains_key(&job.submission.id);
            let effect = match job.scope.effect {
                crate::protocol::EffectClass::Fenced => {
                    commonty_control_core::Effect::ReceiverFenced
                }
                crate::protocol::EffectClass::Idempotent => {
                    commonty_control_core::Effect::ReceiverIdempotent
                }
                _ => commonty_control_core::Effect::Unknown,
            };
            if commonty_control_core::retry_allowed(effect, receipt) {
                job.status = JobStatus::Queued;
                job.queued_reason = "recipient fenced; awaiting fresh attempt authority".into();
            }
        }
        for assignment in self.state.assignments.values().filter(|a| !a.desired) {
            if let Some(job) = &assignment.job {
                // the controller's own window, capped by the hold (a job that
                // never reported pays the time it was placed, no more)
                let id = quota::hold_id(&job.job, job.attempt);
                let minutes = self.quota.holds.get(&id).and_then(|h| quota::terminal_minutes(h, self.state.last_clock).ok());
                self.quota.settle(&id, minutes)?;
            }
        }
        Ok(())
    }
    pub fn reconcile(&mut self, now: u64) -> Result<(), String> {
        self.transaction(|engine| {
            engine.state.computers = engine.compute.held_by_box();
            engine
                .state
                .withdrawals
                .extend(engine.releases.withdrawn.iter().copied());
            for service in engine.state.services.values_mut() {
                service.paused = engine.releases.paused.contains(&service.release_counter);
            }
            let referenced = engine
                .state
                .assignments
                .values()
                .filter_map(|a| a.job.as_ref())
                .map(|j| quota::hold_id(&j.job, j.attempt))
                .collect();
            engine.quota.prune(now, &referenced);
            let pending: Vec<_> = engine
                .state
                .jobs
                .iter()
                .filter(|(_, j)| j.status == JobStatus::Queued)
                .map(|(id, j)| (id.clone(), j.submission.clone()))
                .collect();
            for (id, submission) in pending {
                let contract = &engine
                    .state
                    .services
                    .get(&submission.service)
                    .ok_or("queued service absent")?
                    .digest;
                let targets = engine
                    .state
                    .nodes
                    .values()
                    .filter(|node| {
                        engine
                            .resources
                            .permits(&submission, contract, node, now)
                            .is_ok()
                    })
                    .map(|node| node.id)
                    .collect();
                engine
                    .state
                    .jobs
                    .get_mut(&id)
                    .ok_or("queued job absent")?
                    .scope
                    .resource_targets = targets;
            }
            engine.forget(now);
            let generation = engine.state.generation;
            engine.state.computers = engine.compute.held_by_box();
            engine.state.reconcile(now)?;
            let replacements: Vec<_> = engine
                .state
                .assignments
                .values()
                .filter(|a| a.generation > generation)
                .filter_map(|a| a.job.as_ref())
                .filter(|j| {
                    matches!(
                        j.effect,
                        crate::protocol::EffectClass::Fenced
                            | crate::protocol::EffectClass::Idempotent
                    )
                })
                .map(|j| (j.job.clone(), j.generation))
                .collect();
            for (job, generation) in replacements {
                engine
                    .receiver
                    .install_fence(&job, engine.state.epoch, generation)?;
            }
            engine.settle_retired()
        })
    }
    pub fn report(
        &mut self,
        config: &Config,
        req: &Envelope,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        config.validate(signer)?;
        let node = self
            .state
            .nodes
            .get(&req.sender)
            .ok_or("unknown box identity")?;
        req.verify(&node.key, &config.fleet, "control-v2", now)?;
        if req.operation != "report-v2" || req.epoch != node.epoch || req.sequence == 0 {
            return Err("wrong report scope".into());
        }
        let fingerprint = digest(&req.bytes()?);
        let journal = format!("box/{}", req.sender);
        if let Some(old) = self.replay.get(&journal) {
            if old.request == fingerprint {
                return Ok(old.reply.clone());
            }
        }
        if req.sequence <= node.sequence {
            return Err("replayed box report".into());
        }
        // a box that floods the controller with reports is refused for the
        // rest of the minute; its assignments stand, others are not slowed
        if now / 60 == node.report_minute && node.reports >= REPORTS_PER_MINUTE {
            return Err(crate::admin::refuse(429, "report-budget", "too many reports this minute"));
        }
        let report: Report = serde_json::from_str(&req.payload).map_err(|_| "invalid report")?;
        if report.failed.len() > 32
            || report.applied.len() > 64
            || report.stopped.len() > 64
            || report.candidates.len() > 32
            || report.acknowledged_events.len() > 64
        {
            return Err("report bounds".into());
        }
        self.transaction(|engine| {
            let node = engine.state.nodes.get_mut(&req.sender).ok_or("box missing")?;
            node.sequence = req.sequence; node.seen = now;
            if node.report_minute != now / 60 {
                node.report_minute = now / 60;
                node.reports = 0;
            }
            node.reports = node.reports.saturating_add(1);
            if let Some(mut observed) = report.observed.clone() {
                match take_power(&mut observed) {
                    Some(left) => engine.on_battery.insert(req.sender, left),
                    None => engine.on_battery.remove(&req.sender),
                };
                engine.state.observe(req.sender, observed)?;
            }
            let unknown_applied: Vec<_> = report.applied.iter().copied().filter(|id|!engine.state.assignments.contains_key(id)).collect();
            for id in report.applied {
                let Some(a) = engine.state.assignments.get_mut(&id) else { continue };
                if a.box_id != req.sender || a.box_epoch != req.epoch { return Err("wrong applied assignment".into()); }
                if a.desired { a.applied = true; }
            }
            for failed in report.failed {
                let Some(a) = engine.state.assignments.get(&failed.assignment) else { continue };
                if a.box_id != req.sender || a.box_epoch != req.epoch || a.generation != failed.generation || a.job.is_none() { return Err("failed attempt outside box scope".into()); }
                engine.state.retire(failed.assignment,"executor lost execution; outcome unknown")?;
            }
            for id in report.stopped { engine.state.stopped(req.sender, req.epoch, id)?; }
            for result in report.candidates { if engine.state.assignments.get(&result.assignment).is_some_and(|a|a.desired) { engine.state.result_candidate(req.sender, req.epoch, result)?; } }
            for id in report.acknowledged_events {
                let Some(event) = engine.state.outbox.iter_mut().find(|e| e.id == id) else { continue };
                match event.kind {
                    crate::scheduler::EventKind::Assign { box_id, .. } | crate::scheduler::EventKind::Stop { box_id, .. } if box_id == req.sender => event.acknowledged = true,
                    _ => return Err("event belongs to another recipient".into()),
                }
            }
            if report.pressure||report.emergency {
                let background_pending=engine.state.assignments.values().any(|a|a.box_id==req.sender&&a.service==crate::protocol::GIT_SERVICE&&(a.desired||a.applied));
                let lost=engine.state.assignments.values().filter(|a|a.box_id==req.sender&&a.desired).filter_map(|a|a.job.as_ref()).filter_map(|j|engine.quota.holds.get(&crate::quota::hold_id(&j.job,j.attempt)).and_then(|h|h.started_at)).map(|t|now.saturating_sub(t)).max().unwrap_or(0);
                engine.state.pressure(req.sender,report.emergency,!background_pending,now,lost)?;
            }
            // read before the alarm's work: that forgets a box taken out
            // once its last stop is told, the very box reporting here
            let release = engine.state.nodes.get(&req.sender).map(|n| n.release.clone()).unwrap_or_default();
            engine.reconcile(now)?;
            let descriptor = engine.releases.history.values().find(|r|r.release == release)
                .map(|r|digest(r.signed.message.as_bytes())).unwrap_or_default();
            let plan = BoxPlan { release_descriptor: descriptor, report_sequence: req.sequence, epoch: engine.state.epoch,
                assignments: engine.state.assignments.values().filter(|a| a.box_id == req.sender && a.desired).cloned().collect(),
                stops: engine.state.assignments.values().filter(|a| a.box_id == req.sender && !a.desired).map(|a| a.id).chain(unknown_applied).take(64).collect(),
                events: engine.state.outbox.iter().filter(|e| !e.acknowledged && matches!(e.kind, crate::scheduler::EventKind::Assign { box_id, .. } | crate::scheduler::EventKind::Stop { box_id, .. } if box_id == req.sender)).map(|e| e.id).take(64).collect(),
                slow_until: if engine.slow(now) { engine.slow_until } else { 0 } };
            let reply = engine.reply(config, format!("box/{}", req.sender), "plan-v2".into(), serde_json::to_string(&plan).map_err(|e| e.to_string())?, now, signer)?;
            engine.record(journal, fingerprint, reply, now)
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceAdmin {
    pub command: commonty_accounts_worker::fleet::AdminCommand,
    pub action: crate::resources::Action,
}
impl Engine {
    pub fn resource_admin(
        &mut self,
        config: &Config,
        req: &ClientRequest,
        accounts: &commonty_accounts_worker::service::State,
        count: u64,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        req.verify(&config.fleet, now)?;
        if req.operation != "resource-admin" || count < self.accounts_count {
            return Err("invalid admin operation or names log rollback".into());
        }
        let admin: ResourceAdmin =
            serde_json::from_str(&req.payload).map_err(|_| "resource admin encoding")?;
        if req.subject != hex::encode(admin.command.by) {
            return Err("admin command/client signer mismatch".into());
        }
        self.transaction(|engine| {
            engine.challenges.consume(&req.subject, &req.nonce, now)?;
            engine.resources.apply_admin(
                accounts,
                count,
                &admin.command,
                &config.fleet,
                admin.action.clone(),
                now,
            )?;
            engine.sync_resources();
            if let crate::resources::Action::Revoke { grant } = &admin.action {
                let affected: Vec<_> = engine
                    .state
                    .assignments
                    .values()
                    .filter(|a| {
                        a.desired
                            && a.resources
                                .named
                                .iter()
                                .any(|r| r.grant.as_ref() == Some(grant))
                    })
                    .map(|a| a.id)
                    .collect();
                for id in affected {
                    engine
                        .state
                        .retire(id, "resource grant explicitly revoked")?;
                }
            }
            engine.accounts_count = count;
            engine.reconcile(now)?;
            let reply = engine.reply(
                config,
                req.subject.clone(),
                "client-v2".into(),
                "\"applied\"".into(),
                now,
                signer,
            )?;
            engine.record(
                format!("client/{}/{}", req.subject, req.nonce),
                digest(&req.bytes(&config.fleet)?),
                reply,
                now,
            )
        })
    }
}

impl Engine {
    pub fn heartbeat_only(&self, box_id: u64, payload: &str) -> bool {
        let Ok(report) = serde_json::from_str::<Report>(payload) else {
            return false;
        };
        // new observations go through the durable path
        if report.observed.clone().is_some_and(|mut o| {
            take_power(&mut o) != self.on_battery.get(&box_id).copied()
                || self.state.nodes.get(&box_id).is_none_or(|n| n.observed != o)
        }) {
            return false;
        }
        // a stop already taken (its assignment kept, neither desired nor
        // applied, or gone): the box repeats it until its plan drops it, and
        // there is nothing to record (live 2026-12-09: two boxes' kept
        // storage stops made every report a durable write)
        let settled = |a: &crate::scheduler::Assignment| !a.desired && !a.applied;
        let stops_taken = report.stopped.iter().all(|id| {
            self.state.assignments.get(id).is_none_or(|a| a.box_id == box_id && settled(a))
        });
        if report.pressure
            || report.emergency
            || !report.failed.is_empty()
            || !stops_taken
            || !report.candidates.is_empty()
            || !report.acknowledged_events.is_empty()
            || report.applied.len() > 64
        {
            return false;
        }
        let current: std::collections::BTreeSet<_> = self
            .state
            .assignments
            .values()
            .filter(|a| a.box_id == box_id && a.desired && a.applied)
            .map(|a| a.id)
            .collect();
        let reported: std::collections::BTreeSet<_> = report.applied.iter().copied().collect();
        reported.len()==report.applied.len() && reported==current
            && !self.state.assignments.values().any(|a|a.box_id==box_id&&(!a.applied||!a.desired)&&!settled(a))
            && !self.state.outbox.iter().any(|e|!e.acknowledged&&matches!(e.kind,crate::scheduler::EventKind::Assign{box_id:id,..}|crate::scheduler::EventKind::Stop{box_id:id,..} if id==box_id))
    }
}

/// The fleet owner's app claims a pinned box nobody owns
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinClaim {
    pub box_key: String,
    pub owner_key: String,
    pub record: commonty_accounts_worker::ownership::Record,
    pub sealed: Vec<commonty_accounts_worker::ownership::Sealed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_box: Option<String>,
}
impl Engine {
    /// `device` speaks for `account` now, and `account` is the fleet owner
    /// (the names log's owner) in good standing
    pub fn fleet_owner_check(&self, accounts: &Accounts, account: &str, device: &str, open: bool, now: u64) -> Result<(), String> {
        authority::member_asks(accounts, account, device, Purpose::FleetParticipation, open, now)
            .map_err(|e| crate::admin::refuse(403, "not-member", &e))?;
        if accounts.names.owner != authority::key(account)? {
            return Err(crate::admin::refuse(403, "not-fleet-owner", "only the fleet owner claims pinned boxes"));
        }
        Ok(())
    }
}

/// An owner request's proof and its own payload (owner.rs); an app that
/// sends none is refused.
fn proven(payload: &str) -> Result<(crate::owner::Proof, String), String> {
    let p: crate::owner::Proven = serde_json::from_str(payload)
        .map_err(|_| crate::admin::refuse(400, "proof-required", "an owner request needs a fresh proof from one of the account's devices"))?;
    Ok((p.proof, p.body))
}

impl Engine {
    /// The admins' named resources as the catalog has them, beside the boxes'
    /// observed ones, which only reports change
    pub fn sync_resources(&mut self) {
        self.state.resources.retain(|_, r| r.observed);
        for (id, r) in &self.resources.resources {
            self.state.resources.entry(id.clone()).or_insert_with(|| r.clone());
        }
    }
}

/// How far a coarse clock (the controller's last clock, a service's demand
/// window) may run ahead of what storage holds before it is written
pub const COARSE_SECONDS: u64 = 3600;
impl Engine {
    /// What of this engine is written to storage, against what storage holds
    /// (`stored`): the parts that change on every request stay in the
    /// object's memory and are not written each time (rows written are the
    /// free plan's scarcest budget, docs/internal/cloudflare-budget.md):
    /// - the replay journal and pending challenges: a retry after the object
    ///   restarted is refused (its challenge is gone) and asks again;
    /// - the reply sequence: never below a thousand a second of the clock;
    /// - each box's report counter for the minute;
    /// - `seen` and `sequence` of a box on a live socket (its attachment
    ///   keeps them; a closing socket's are written, glue.rs);
    /// - the last clock and services' demand windows, written when an hour
    ///   ahead of storage, and not at all in slow mode.
    pub fn persisted_form(&mut self, stored: Option<&Engine>, live: &std::collections::BTreeSet<u64>) {
        self.replay.clear();
        self.challenges.pending.clear();
        let Some(stored) = stored else {
            return;
        };
        self.replies = stored.replies;
        self.challenges.counter = stored.challenges.counter;
        // in slow mode nothing optional is written: the coarse clocks wait
        let coarse = if self.slow(self.state.last_clock) { u64::MAX } else { COARSE_SECONDS };
        if self.state.last_clock < stored.state.last_clock.saturating_add(coarse) {
            self.state.last_clock = stored.state.last_clock;
        }
        for (id, n) in self.state.nodes.iter_mut() {
            let Some(s) = stored.state.nodes.get(id) else { continue };
            if n.epoch != s.epoch {
                continue;
            }
            n.report_minute = s.report_minute;
            n.reports = s.reports;
            if live.contains(id) {
                n.seen = s.seen;
                n.sequence = s.sequence;
            }
        }
        for (id, v) in self.state.services.iter_mut() {
            let Some(s) = stored.state.services.get(id) else { continue };
            if v.window_start < s.window_start.saturating_add(coarse) {
                v.window_start = s.window_start;
                v.window_count = s.window_count;
                v.demand = s.demand;
            }
        }
    }
}

impl Engine {
    /// Whether the controller has work in hand or a box may be going, so its
    /// alarm should come back soon: jobs waiting, unacknowledged plans,
    /// assignments not yet applied, a box between suspect and lost, a
    /// recovery window, or the names log's window nearly over. Otherwise the
    /// alarm comes back in ten to fifteen minutes; requests, reports and a
    /// socket closing bring it back sooner.
    pub fn busy(&self, now: u64) -> bool {
        self.busy_reason(now).is_some()
    }
    /// What keeps the controller busy (`busy`), for its log
    pub fn busy_reason(&self, now: u64) -> Option<&'static str> {
        if self.state.jobs.values().any(|j| j.status == JobStatus::Queued) {
            Some("a job queued")
        } else if self.state.outbox.iter().any(|e| !e.acknowledged && self.can_hear(e, now)) {
            Some("an event unacknowledged")
        } else if self.state.assignments.values().any(|a| a.desired && !a.applied) {
            Some("an assignment not applied")
        } else if self.state.nodes.values().any(|n| {
            n.lifecycle == crate::scheduler::Lifecycle::Active && n.seen > 0 && now.saturating_sub(n.seen) >= 300 && now.saturating_sub(n.seen) <= 900
        }) {
            Some("a box suspect")
        } else if self.state.recovery_until > now {
            Some("recovery")
        } else if self.state.authority_until <= now.saturating_add(300) {
            Some("the names log window")
        } else {
            None
        }
    }
    /// Whether an unacknowledged event's box can take it now: an Assign or
    /// Stop waits for its box's next report, so only a box heard in the last
    /// five minutes keeps the alarm busy. A box away hears it when it comes
    /// back (its report arms the alarm); counted, one box down kept the alarm
    /// at 30 s for as long as it was down.
    fn can_hear(&self, e: &crate::scheduler::Event, now: u64) -> bool {
        use crate::scheduler::EventKind as K;
        match e.kind {
            K::Assign { box_id, .. } | K::Stop { box_id, .. } => self.state.nodes.get(&box_id).is_some_and(|n| {
                n.lifecycle == crate::scheduler::Lifecycle::Active && n.seen > 0 && now.saturating_sub(n.seen) < 300
            }),
            _ => true,
        }
    }
    /// The unacknowledged events, for the alarm's log: id, kind, box
    pub fn unacknowledged(&self) -> String {
        use crate::scheduler::EventKind as K;
        let open: Vec<_> = self.state.outbox.iter().filter(|e| !e.acknowledged).collect();
        let mut out = format!("{} of {}:", open.len(), self.state.outbox.len());
        for e in open.iter().take(8) {
            let live = |b: &u64| self.state.nodes.get(b).map_or("gone".to_string(), |n| format!("{:?} seen {}", n.lifecycle, n.seen));
            out += &match &e.kind {
                K::Assign { assignment, box_id } => format!(" #{} assign {assignment} box {box_id} ({});", e.id, live(box_id)),
                K::Stop { assignment, box_id, reason } => format!(" #{} stop {assignment} box {box_id} ({}) {reason};", e.id, live(box_id)),
                K::Route { service } => format!(" #{} route {service};", e.id),
                K::Result { job, .. } => format!(" #{} result {};", e.id, &job[..job.len().min(12)]),
                K::Alert { box_id, cause } => format!(" #{} alert box {box_id} {cause};", e.id),
            };
        }
        out
    }
    /// Read from SQLite after a restart (no box's socket left): live boxes' last-seen times were
    /// kept in memory and on their sockets, both gone, so what is stored can
    /// be an hour old. Every box gets the six minutes it would have to
    /// report before it counts as lost; until 2026-12-10 the first box to
    /// reconnect made the others look lost, and each deploy moved git.
    pub fn restarted(&mut self, now: u64) {
        self.state.recovery_until = self.state.recovery_until.max(now.saturating_add(360));
    }
    /// Whether box `id` has something to hear: an unacknowledged event for
    /// it, an assignment it has not applied, or one it must stop. Only such
    /// a box is asked to report after an alarm.
    pub fn has_work_for(&self, id: u64) -> bool {
        self.state.outbox.iter().any(|e| {
            !e.acknowledged
                && matches!(e.kind, crate::scheduler::EventKind::Assign { box_id, .. } | crate::scheduler::EventKind::Stop { box_id, .. } if box_id == id)
        }) || self.state.assignments.values().any(|a| a.box_id == id && a.desired != a.applied)
    }
}

/// How long a box not heard from still counts in its owner's allowance
/// (proposed, compute.md, Allowance)
pub const BOX_GRACE: u64 = 7 * 86400;

/// The owner tagger, keyed from this controller's signing seed.
pub fn tagger(signer: &SigningKey) -> crate::fleet::Tagger {
    crate::fleet::Tagger::new(&signer.to_bytes())
}

#[cfg(test)]
mod closing_tests {
    use super::*;
    use crate::compute::tests::{ask, cand};
    use crate::compute::Done;
    use commonty_accounts_core::policy::{Policy, Status as Ban};
    use commonty_accounts_worker::closing::{Closing, Status, CLOSE_SECONDS};

    // what box 4 is asked from `from` on, each as (do, closed)
    fn sent(e: &Engine, from: usize) -> Vec<(String, bool)> {
        e.compute.boxes["4"].waiting[from..].iter().map(|w| {
            let v: serde_json::Value = serde_json::from_str(&w.order).unwrap();
            (v["do"].as_str().unwrap().to_string(), v["closed"] == true)
        }).collect()
    }

    fn all_done(e: &mut Engine) {
        let done: Vec<Done> = e.compute.boxes["4"].waiting.iter().map(|w| Done { seq: w.seq, error: None, unknown: false }).collect();
        for chunk in done.chunks(crate::compute::MOST_DONE) {
            e.compute.outcomes(4, chunk).unwrap();
        }
    }

    // The users log's word reaches the computers: a ban's purge at once,
    // through its own path and no close; a close to Trash; an expired close
    // purged only once this controller saw the close 90 days ago by its own
    // clock, whatever the log's times say
    #[test]
    fn closes_and_ban_purges_reach_the_computers() {
        let signer = SigningKey::from_bytes(&[250; 32]);
        let mut e = Engine::new(1, 100).unwrap();
        let (ann, bob) = ([1u8; 32], [2u8; 32]);
        e.compute.create(&ann, "ann", &ask("0123456789abcdef", "dev"), &cand(4, false, true), 100).unwrap();
        e.compute.create(&bob, "bob", &ask("1123456789abcdef", "dev"), &cand(4, false, true), 100).unwrap();
        all_done(&mut e);
        let mut st = Accounts::new([6; 32]);
        st.policies.push(Policy { account: bob, revision: 2, status: Ban::Purged { since: 50, deadline: 60 } });
        let n = e.compute.boxes["4"].waiting.len();
        e.accounts_changed("f", &st, 1, 200, 800, &signer).unwrap();
        assert_eq!(sent(&e, n), vec![("delete".into(), false), ("purge".into(), false)], "bob's at once");
        all_done(&mut e);
        assert!(!e.compute.kept.contains_key("1123456789abcdef"));
        // ann closed long ago by the log, seen here only now (at 300)
        st.closing.push(Closing { account: ann, revision: 1, status: Status::Closed { since: 0, index: 7 } });
        let n = e.compute.boxes["4"].waiting.len();
        e.accounts_changed("f", &st, 2, 300, 900, &signer).unwrap();
        assert_eq!(sent(&e, n), vec![("delete".into(), false)]);
        all_done(&mut e);
        st.closing[0].status = Status::Expired { since: 0, index: 7, at: CLOSE_SECONDS };
        let n = e.compute.boxes["4"].waiting.len();
        e.accounts_changed("f", &st, 3, 300 + CLOSE_SECONDS - 1, 900 + CLOSE_SECONDS, &signer).unwrap();
        assert!(sent(&e, n).is_empty(), "not before 90 days of this controller's clock");
        e.accounts_changed("f", &st, 4, 300 + CLOSE_SECONDS, 900 + CLOSE_SECONDS, &signer).unwrap();
        assert_eq!(sent(&e, n), vec![("purge".into(), true)]);
    }
}

#[cfg(test)]
mod allowance_tests {
    use super::*;
    use crate::scheduler::{Lifecycle, Node};
    use commonty_compute_core::placement::Res;

    // a box counts while it is its owner's, in the signed inventory, active
    // and heard from; each at its signed size, and nobody's twice
    #[test]
    fn the_boxes_that_count_in_an_allowance() {
        let mut e = Engine::new(1, 100).unwrap();
        let signer = SigningKey::from_bytes(&[1; 32]);
        let tag = tagger(&signer);
        let (me, other, now) = ([1u8; 32], [2u8; 32], 100 + 2 * BOX_GRACE);
        for (id, owner, pinned, seen, lifecycle) in [
            (1u64, me, true, now, Lifecycle::Active),
            (2, me, true, now - BOX_GRACE + 1, Lifecycle::Active),
            (3, me, false, now, Lifecycle::Active),
            (4, me, true, now - BOX_GRACE, Lifecycle::Active),
            (5, me, true, now, Lifecycle::Departing),
            (6, other, true, now, Lifecycle::Active),
        ] {
            let key = hex::encode([id as u8; 32]);
            // box 1's release says its whole size; box 2's, older, only what
            // it gives computers. Both report far more
            let signed: &[&str] = if id == 2 { &["compute", "compute-cpu:3000", "compute-memory:4096"] } else { &["box-cpu:4000", "box-memory:8192"] };
            let node: Node = serde_json::from_value(serde_json::json!({
                "id": id, "epoch": 1, "key": key, "architecture": "x86_64", "capabilities": signed,
                "capacity": { "cpu_millis": 64000, "memory_bytes": 1u64 << 40, "scratch_bytes": 0, "named": [] },
                "headroom": { "cpu_millis": 0, "memory_bytes": 0, "scratch_bytes": 0, "named": [] },
                "installed": {}, "release": "", "release_counter": 1, "lifecycle": "Active",
                "sequence": 0, "seen": seen, "admission_backoff": 0,
            }))
            .unwrap();
            e.state.nodes.insert(id, Node { lifecycle, ..node });
            if pinned {
                e.pinned.insert(key.clone());
            }
            let joined = serde_json::from_value(serde_json::json!({
                "owner_key": "", "record_digest": "", "owner_tag": tag.tag(&key, &owner), "sealed": [],
                "sealed_for": [], "lifecycle": "Active", "joined_at": 100, "names_count": 0,
            }))
            .unwrap();
            e.fleet.boxes.insert(key, joined);
        }
        e.set_allowances(Some(&me), now, &tag);
        let mine = &e.compute.allowances[&hex::encode(me)];
        assert_eq!(mine.boxes, [1, 2].into());
        assert_eq!(mine.all.core(), Res { cpu_millis: 7000, memory: 12 << 30 });
        // their own box outside the inventory (3) counts in what they may
        // reserve on their own, and not in what may run elsewhere
        assert_eq!(mine.own.core(), Res { cpu_millis: 11000, memory: 20 << 30 });
        // a member with no box has the least
        e.set_allowances(Some(&[9; 32]), now, &tag);
        assert_eq!(e.compute.allowances[&hex::encode([9u8; 32])].all, e.compute_policy.always_on);
    }
}
