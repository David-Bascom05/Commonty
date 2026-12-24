//! The control Worker from the app (docs/design/control-plane.md, Joining
//! codes; accounts.md, Ownership and moderation): adding a box by the code
//! its screen shows, the owner's own view of it, and an admin's published
//! key and list of joined boxes. Every request is signed by this device, or
//! by the key this device made for one box; every answer is checked against
//! the controller's key from fleet.json.
use crate::device::{now, Device};
use crate::signin::{Speak, FLEET};
use commonty_accounts::ownership;
use commonty_ci_workflow::images::{Capacity, Load, Size};
use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    fleet::{order_scope, AdminOrder, Claim},
    wire::Envelope,
};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;
use zeroize::Zeroizing;

/// The controller as fleet.json names it
pub struct Control {
    endpoint: String,
    fleet: String,
    key: String,
    epoch: u64,
}

impl Control {
    pub fn from_fleet() -> Result<Control, String> {
        let f: serde_json::Value = serde_json::from_str(FLEET).map_err(|e| e.to_string())?;
        let text = |k: &str| f[k].as_str().map(str::to_string).ok_or(format!("fleet.json names no {k}"));
        Ok(Control {
            endpoint: text("controlUrl")?,
            fleet: text("usersOwner")?,
            key: text("controlKey")?,
            epoch: f["controlEpoch"].as_u64().unwrap_or(1),
        })
    }

    fn post(&self, req: &ClientRequest) -> Result<Envelope, String> {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .build()
            .new_agent();
        let mut r = agent
            .post(format!("{}/v2/client", self.endpoint))
            .header("content-type", "application/json")
            .send(serde_json::to_vec(req).map_err(|e| e.to_string())?)
            .map_err(|e| format!("the control service did not answer: {e}"))?;
        let status = r.status().as_u16();
        let body = r.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(refusal(&String::from_utf8_lossy(&body)));
        }
        let reply: Envelope = serde_json::from_slice(&body).map_err(|_| "the control service answered oddly")?;
        reply.verify(&self.key, &self.fleet, &req.subject, now())?;
        if reply.sender != 0 || reply.epoch != self.epoch || reply.operation != "client-v2" {
            return Err("the control service's answer is for something else".into());
        }
        Ok(reply)
    }

    fn signed(&self, signer: &dyn Fn(&[u8]) -> [u8; 64], subject: &str, nonce: String, op: &str, payload: String) -> Result<ClientRequest, String> {
        let mut req = ClientRequest {
            subject: subject.to_string(),
            nonce,
            expires: now() + 25,
            operation: op.into(),
            payload,
            signature: String::new(),
        };
        req.signature = hex::encode(signer(&req.bytes(&self.fleet)?));
        Ok(req)
    }

    /// One operation under a fresh challenge, signed by `signer` (whose
    /// public key is `subject`): the answer's payload
    pub fn call(&self, signer: &dyn Fn(&[u8]) -> [u8; 64], subject: &str, op: &str, payload: String) -> Result<String, String> {
        self.call_with(signer, subject, op, &|_| Ok(payload.clone()))
    }

    /// The same, the controller's whole signed answer (a start permit is it)
    pub fn call_envelope(&self, signer: &dyn Fn(&[u8]) -> [u8; 64], subject: &str, op: &str, payload: String) -> Result<Envelope, String> {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
        let ask = self.signed(signer, subject, hex::encode(seed), "challenge", "null".into())?;
        let challenge: Challenge = serde_json::from_str(&self.post(&ask)?.payload).map_err(|e| e.to_string())?;
        let req = self.signed(signer, subject, challenge.nonce, op, payload)?;
        self.post(&req)
    }

    /// The same, the payload made once the challenge is known (an owner's
    /// proof is bound to it)
    pub fn call_with(&self, signer: &dyn Fn(&[u8]) -> [u8; 64], subject: &str, op: &str, payload: &dyn Fn(&str) -> Result<String, String>) -> Result<String, String> {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
        let ask = self.signed(signer, subject, hex::encode(seed), "challenge", "null".into())?;
        let challenge: Challenge = serde_json::from_str(&self.post(&ask)?.payload).map_err(|e| e.to_string())?;
        let body = payload(&challenge.nonce)?;
        let req = self.signed(signer, subject, challenge.nonce, op, body)?;
        Ok(self.post(&req)?.payload)
    }
}

// the controller has this job from another device
fn taken(e: &str) -> bool {
    e.contains("job-taken")
}

/// The Worker's refusal, as words a person reads
fn refusal(body: &str) -> String {
    let t = body.trim();
    if t.is_empty() || t.len() > 300 || t.contains('<') {
        "the control service refused it".into()
    } else {
        t.trim_start_matches("Error: ").to_string()
    }
}

/// A box this device added: its key, and the key made for it, which only
/// this device holds (kept sealed to the device's own key)
#[derive(Clone, Serialize, Deserialize)]
struct Added {
    box_key: String,
    seed: String,
    added: u64,
    /// added from one of this device's sticks without its key known in
    /// advance: shown until the member keeps or removes it
    #[serde(default)]
    from_stick: bool,
}

/// What Settings shows of a box this device added
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedBox {
    pub key: String,
    pub added: u64,
    /// active, paused, retired, removed; "unknown" when the service is away
    pub lifecycle: String,
    /// when the box last reported, seconds since 1970; 0 not yet
    pub seen: u64,
    pub release: u64,
    pub placed: u64,
    /// "joined from your stick": a box added by a stick's ticket whose key
    /// nobody saw before; the member keeps it or retires it
    pub notice: Option<String>,
}

/// What an admin sees of a joined box: whose, from the record sealed to them
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminBox {
    pub key: String,
    pub lifecycle: String,
    /// the owner's username, or why it could not be read
    pub owner: Option<String>,
    pub problem: Option<String>,
}

const ADDED: &str = "control-boxes";
/// the claim tickets this device signed for install sticks
const TICKETS: &str = "control-tickets";
const ADMIN_SECRET: &str = "control-admin-key";

fn lifecycle(v: &serde_json::Value) -> String {
    v.as_str().unwrap_or("unknown").to_ascii_lowercase()
}

fn seed_signer(seed: &[u8; 32]) -> (SigningKey, String) {
    let k = SigningKey::from_bytes(seed);
    let public = hex::encode(k.verifying_key().to_bytes());
    (k, public)
}

impl Device {
    fn device_signer(&self) -> Result<(std::sync::Arc<dyn commonty_storage::keys::DeviceKey>, String), String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let public = hex::encode(key.public());
        Ok((key, public))
    }

    /// An owner request for box `a`: signed with the key made for it, with
    /// a proof from this device that the account owning it still stands
    /// (core/control/worker/src/owner.rs), bound to this one request
    fn owner_call(&self, control: &Control, a: &Added, op: &str, body: String) -> Result<String, String> {
        let seed: [u8; 32] = commonty_accounts::users::hex32(&a.seed)?;
        let (k, owner) = seed_signer(&seed);
        let sign = |m: &[u8]| Signer::sign(&k, m).to_bytes();
        let account = hex::encode(self.account_key()?);
        let (me, device) = self.device_signer()?;
        control.call_with(&sign, &owner, op, &|nonce| {
            let bytes = commonty_control_worker::owner::proof_bytes(&control.fleet, &a.box_key, &owner, &account, nonce);
            serde_json::to_string(&commonty_control_worker::owner::Proven {
                proof: commonty_control_worker::owner::Proof {
                    account: account.clone(),
                    device: device.clone(),
                    signature: hex::encode(me.sign(&bytes)),
                },
                body: body.clone(),
            })
            .map_err(|e| e.to_string())
        })
    }

    /// The record, with the account's storage space, sealed to the box it
    /// is about (commonty_control_worker::boxowner): the box tells this
    /// account's devices of itself from its first look, before any job
    fn to_box(&self, record: &ownership::Record, me: &dyn commonty_storage::keys::DeviceKey) -> Result<String, String> {
        use base64::Engine;
        let space = hex::encode(self.with_client(|c| Ok(c.owner()))?);
        let box_key = commonty_accounts::users::hex32(&record.box_key)?;
        let copy = commonty_control_worker::boxowner::ToBox::new(record.clone(), &space, |m| me.sign(m));
        let plain = Zeroizing::new(serde_json::to_vec(&copy).map_err(|e| e.to_string())?);
        let to = commonty_storage::keys::box_seal_public(&box_key).map_err(|e| e.to_string())?;
        let sealed = commonty_storage::keys::seal_to(&to, &plain).map_err(|e| e.to_string())?;
        Ok(base64::engine::general_purpose::STANDARD.encode(sealed))
    }

    fn added(&self) -> Result<Vec<Added>, String> {
        let (key, _) = self.device_signer()?;
        match self.ownership_open(key.as_ref(), ADDED)? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            None => Ok(vec![]),
        }
    }

    fn save_added(&self, list: &[Added]) -> Result<(), String> {
        let (key, _) = self.device_signer()?;
        let bytes = Zeroizing::new(serde_json::to_vec(list).map_err(|e| e.to_string())?);
        self.ownership_save(key.as_ref(), ADDED, &bytes)
    }

    /// A box onto this account by the code its screen shows: the box's key
    /// from the code, an ownership record sealed to every current admin
    /// (checked here against the names log, not taken on the Worker's word),
    /// and a key made for this box, kept on this device only
    pub fn claim_box(&self, code: &str) -> Result<JoinedBox, String> {
        let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
        if code.len() < 6 || code.len() > 16 {
            return Err("type the code the box shows, letters and digits".into());
        }
        let control = Control::from_fleet()?;
        let account = self.account_key()?;
        let st = self.fresh_state()?;
        let count = self.users()?.count();
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let (me, subject) = self.device_signer()?;
        let sign = |m: &[u8]| me.sign(m);
        #[derive(Deserialize)]
        struct Found {
            box_key: String,
            admin_keys: Vec<ownership::AdminKey>,
        }
        let found: Found = serde_json::from_str(&control.call(&sign, &subject, "pair-lookup",
            serde_json::json!({ "account": hex::encode(account), "code": code }).to_string())?)
            .map_err(|_| "the control service answered oddly")?;
        let admins = ownership::current_admin_keys(&found.admin_keys, &st, &fleet);
        if admins.is_empty() {
            return Err("no admin has published a key for box records yet: ask an admin to open Settings, Admin".into());
        }
        let box_key = commonty_accounts::users::hex32(&found.box_key)?;
        let record = ownership::sign_record(&fleet, &box_key, &account, &Speak(me.as_ref()), count);
        let sealed = ownership::seal(&record, &admins)?;
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(seed.as_mut()).map_err(|e| e.to_string())?;
        let (_, owner_key) = seed_signer(&seed);
        // kept before the claim: a claim whose answer is lost still has its key
        let mut list = self.added()?;
        list.retain(|a| a.box_key != found.box_key);
        list.push(Added { box_key: found.box_key.clone(), seed: hex::encode(*seed), added: now(), from_stick: false });
        self.save_added(&list)?;
        let to_box = Some(self.to_box(&record, me.as_ref())?);
        let claim = Claim { code, box_key: found.box_key.clone(), owner_key, record, sealed, to_box };
        control.call(&sign, &subject, "pair-claim", serde_json::to_string(&claim).map_err(|e| e.to_string())?)?;
        self.joined_box(&control, list.last().ok_or("lost")?)
    }

    /// Pins the controller for statements of who owns a check's runner and
    /// lets git ask it with this device's key (commonty_git::checks)
    pub fn ask_runner_owners(&self) {
        let Ok(control) = Control::from_fleet() else { return };
        commonty_git::checks::pin_controller(&control.key, &control.fleet);
        let Ok((me, subject)) = self.device_signer() else { return };
        commonty_git::checks::set_asker(Box::new(move |runner: &str, author: &str| {
            let control = Control::from_fleet()?;
            let sign = |m: &[u8]| me.sign(m);
            let ask = serde_json::json!({ "runner": runner, "author": author }).to_string();
            serde_json::from_str(&control.call(&sign, &subject, "runner-owner", ask)?).map_err(|e| e.to_string())
        }));
    }

    /// The fleet owner's app, unlocked, claims the pinned boxes nobody owns
    /// yet (the admin's boxes, pinned by their keys before owners existed):
    /// for each, an ownership record sealed to every current admin and a key
    /// made for it, as for a box added by its code, with no screen, code or
    /// tap. Any other account does nothing here. Returns the boxes claimed
    pub fn claim_pinned(&self) -> Result<Vec<String>, String> {
        let account = self.account_key()?;
        let st = self.fresh_state()?;
        if st.names.owner != account {
            return Ok(vec![]);
        }
        let control = Control::from_fleet()?;
        let count = self.users()?.count();
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let (me, subject) = self.device_signer()?;
        let sign = |m: &[u8]| me.sign(m);
        #[derive(Deserialize)]
        struct Unowned {
            boxes: Vec<String>,
            #[serde(default)]
            names: BTreeMap<String, String>,
            admin_keys: Vec<ownership::AdminKey>,
        }
        let ask = || -> Result<Unowned, String> {
            serde_json::from_str(&control.call(&sign, &subject, "pin-unowned",
                serde_json::to_string(&hex::encode(account)).map_err(|e| e.to_string())?)?)
                .map_err(|_| "the control service answered oddly".to_string())
        };
        let mut found = ask()?;
        // the pinned boxes this device holds already are on the account's
        // own list of boxes (Settings, Hardware: Your boxes) too
        self.list_owned_pinned(&found.names);
        if found.boxes.is_empty() {
            return Ok(vec![]);
        }
        // records are sealed to the admins' published keys: with none yet,
        // the fleet owner (an admin) publishes this device's, no tap needed
        if ownership::current_admin_keys(&found.admin_keys, &st, &fleet).is_empty() && st.current_admin(&account) {
            self.publish_admin_key()?;
            found = ask()?;
        }
        let admins = ownership::current_admin_keys(&found.admin_keys, &st, &fleet);
        if admins.is_empty() {
            return Err("no admin has published a key for box records yet: open Settings, Admin".into());
        }
        let mut claimed = Vec::new();
        for box_hex in found.boxes {
            let box_key = commonty_accounts::users::hex32(&box_hex)?;
            let record = ownership::sign_record(&fleet, &box_key, &account, &Speak(me.as_ref()), count);
            let sealed = ownership::seal(&record, &admins)?;
            // kept before the claim: a claim whose answer was lost is made
            // again with the same key
            let mut list = self.added()?;
            let owner_key = match list.iter().find(|a| a.box_key == box_hex) {
                Some(a) => seed_signer(&commonty_accounts::users::hex32(&a.seed)?).1,
                None => {
                    let mut seed = Zeroizing::new([0u8; 32]);
                    getrandom::getrandom(seed.as_mut()).map_err(|e| e.to_string())?;
                    list.push(Added { box_key: box_hex.clone(), seed: hex::encode(*seed), added: now(), from_stick: false });
                    self.save_added(&list)?;
                    seed_signer(&seed).1
                }
            };
            let to_box = Some(self.to_box(&record, me.as_ref())?);
            let claim = commonty_control_worker::engine::PinClaim { box_key: box_hex.clone(), owner_key, record, sealed, to_box };
            control.call(&sign, &subject, "pin-claim", serde_json::to_string(&claim).map_err(|e| e.to_string())?)?;
            claimed.push(box_hex);
        }
        self.list_owned_pinned(&found.names);
        Ok(claimed)
    }

    /// Each pinned box this device owns (claimed above, or before) onto the
    /// account's own list of boxes by its name, once
    fn list_owned_pinned(&self, names: &BTreeMap<String, String>) {
        let Ok(added) = self.added() else { return };
        let have: Vec<String> = self.my_boxes().map(|l| l.into_iter().map(|b| b.id).collect()).unwrap_or_default();
        for a in added {
            if let Some(name) = names.get(&a.box_key) {
                if !have.contains(name) {
                    if let Err(e) = self.add_box(name) {
                        eprintln!("{name} not on the account's boxes yet: {e}");
                    }
                }
            }
        }
    }

    /// A claim ticket for an install stick (core/control/worker/src/ticket.rs):
    /// signed by this device for this account, single use, three days. Kept
    /// here (the app completes the claim with it) and written beside the
    /// user's files for `commonty stick --claim`. Returns where it went
    pub fn make_claim_ticket(&self) -> Result<String, String> {
        let control = Control::from_fleet()?;
        let account = hex::encode(self.account_key()?);
        let (me, device) = self.device_signer()?;
        let mut id = [0u8; 32];
        getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
        // the stick's one-time secret: the box shows it when it offers the
        // ticket; only its digest is signed into the ticket
        let mut secret = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(secret.as_mut()).map_err(|e| e.to_string())?;
        let secret = hex::encode(*secret);
        let mut ticket = commonty_control_worker::ticket::Ticket {
            fleet: control.fleet.clone(),
            account,
            device,
            id: hex::encode(id),
            expires: now() + 3 * 24 * 60 * 60,
            secret: commonty_control_worker::wire::digest(secret.as_bytes()),
            bound: None,
            signature: String::new(),
        };
        ticket.signature = hex::encode(me.sign(&ticket.bytes()));
        let mut list = self.tickets()?;
        list.retain(|t| t.expires > now());
        list.push(ticket.clone());
        let bytes = Zeroizing::new(serde_json::to_vec(&list).map_err(|e| e.to_string())?);
        self.ownership_save(me.as_ref(), TICKETS, &bytes)?;
        // in the member's own home, never a shared temporary directory:
        // created new, readable by the member alone
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or("no home directory to write the ticket to")?;
        let path = home.join(format!("commonty-claim-{}.json", &ticket.id[..8]));
        let offer = commonty_control_worker::ticket::Offer { ticket, secret };
        let mut file = {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            o.open(&path).map_err(|e| e.to_string())?
        };
        std::io::Write::write_all(&mut file, &Zeroizing::new(serde_json::to_vec(&offer).map_err(|e| e.to_string())?))
            .map_err(|e| e.to_string())?;
        Ok(path.to_string_lossy().into_owned())
    }

    fn tickets(&self) -> Result<Vec<commonty_control_worker::ticket::Ticket>, String> {
        let (key, _) = self.device_signer()?;
        match self.ownership_open(key.as_ref(), TICKETS)? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            None => Ok(vec![]),
        }
    }

    /// After unlocking: the boxes installed from this device's sticks and
    /// waiting for it are added to this account, each with an ownership
    /// record sealed to every current admin and a key made for it. Returns
    /// the boxes added
    pub fn complete_claims(&self) -> Result<Vec<String>, String> {
        let tickets = self.tickets()?;
        if tickets.iter().all(|t| t.expires <= now()) {
            return Ok(vec![]);
        }
        let control = Control::from_fleet()?;
        let account = self.account_key()?;
        let st = self.fresh_state()?;
        let count = self.users()?.count();
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let (me, subject) = self.device_signer()?;
        let sign = |m: &[u8]| me.sign(m);
        #[derive(Deserialize)]
        struct Waiting {
            ticket: String,
            box_key: String,
            #[serde(default)]
            bound: bool,
        }
        #[derive(Deserialize)]
        struct Pending {
            claims: Vec<Waiting>,
            admin_keys: Vec<ownership::AdminKey>,
        }
        let found: Pending = serde_json::from_str(&control.call(&sign, &subject, "ticket-pending", "null".into())?)
            .map_err(|_| "the control service answered oddly")?;
        let admins = ownership::current_admin_keys(&found.admin_keys, &st, &fleet);
        let mut added = Vec::new();
        for w in found.claims {
            // only a ticket this device made, for this account
            let Some(ticket) = tickets.iter().find(|t| t.id == w.ticket && t.account == hex::encode(account)) else { continue };
            if admins.is_empty() {
                return Err("no admin has published a key for box records yet".into());
            }
            let box_key = commonty_accounts::users::hex32(&w.box_key)?;
            let record = ownership::sign_record(&fleet, &box_key, &account, &Speak(me.as_ref()), count);
            let sealed = ownership::seal(&record, &admins)?;
            let mut list = self.added()?;
            let owner_key = match list.iter().find(|a| a.box_key == w.box_key) {
                Some(a) => seed_signer(&commonty_accounts::users::hex32(&a.seed)?).1,
                None => {
                    let mut seed = Zeroizing::new([0u8; 32]);
                    getrandom::getrandom(seed.as_mut()).map_err(|e| e.to_string())?;
                    // a box whose key nobody saw before is shown with a notice
                    list.push(Added { box_key: w.box_key.clone(), seed: hex::encode(*seed), added: now(), from_stick: !w.bound });
                    self.save_added(&list)?;
                    seed_signer(&seed).1
                }
            };
            let to_box = Some(self.to_box(&record, me.as_ref())?);
            let completion = commonty_control_worker::ticket::Completion {
                ticket: ticket.clone(), box_key: w.box_key.clone(), owner_key, record, sealed, to_box,
            };
            control.call(&sign, &subject, "ticket-claim", serde_json::to_string(&completion).map_err(|e| e.to_string())?)?;
            added.push(w.box_key);
        }
        Ok(added)
    }

    fn joined_box(&self, control: &Control, a: &Added) -> Result<JoinedBox, String> {
        let v: serde_json::Value = serde_json::from_str(&self.owner_call(control, a, "box-status",
            serde_json::to_string(&a.box_key).map_err(|e| e.to_string())?)?).map_err(|e| e.to_string())?;
        Ok(JoinedBox {
            key: a.box_key.clone(),
            added: a.added,
            lifecycle: lifecycle(&v["lifecycle"]),
            seen: v["seen"].as_u64().unwrap_or(0),
            release: v["release"].as_u64().unwrap_or(0),
            placed: v["placed"].as_u64().unwrap_or(0),
            notice: a.from_stick.then(|| format!("Joined from your stick: box {}… (its key). Retire it if it is not yours.", &a.box_key[..16])),
        })
    }

    /// After unlocking: each box this device added before boxes got their
    /// own copy of whose they are (`to_box`) gets one now. The record is
    /// signed again as at joining (same device, same log position: Ed25519
    /// signs alike), so its digest is the one the controller keeps; any
    /// other is refused there. Returns the boxes sealed to
    pub fn seal_to_old_boxes(&self) -> Result<Vec<String>, String> {
        let added = self.added()?;
        if added.is_empty() {
            return Ok(vec![]);
        }
        let control = Control::from_fleet()?;
        let account = self.account_key()?;
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let (me, _) = self.device_signer()?;
        let mut sealed = Vec::new();
        for a in &added {
            let status: serde_json::Value = match self.owner_call(&control, a, "box-status", serde_json::to_string(&a.box_key).map_err(|e| e.to_string())?)
                .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
            {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("box {}…: {e}", &a.box_key[..12]);
                    continue;
                }
            };
            let (Some(false), Some(count)) = (status["sealed_to_box"].as_bool(), status["names_count"].as_u64()) else { continue };
            let box_key = commonty_accounts::users::hex32(&a.box_key)?;
            let record = ownership::sign_record(&fleet, &box_key, &account, &Speak(me.as_ref()), count);
            let to_box = self.to_box(&record, me.as_ref())?;
            let body = serde_json::to_string(&commonty_control_worker::boxowner::Backfill { box_key: a.box_key.clone(), record, to_box })
                .map_err(|e| e.to_string())?;
            match self.owner_call(&control, a, "box-seal", body) {
                Ok(_) => sealed.push(a.box_key.clone()),
                Err(e) => eprintln!("box {}… not sealed to: {e}", &a.box_key[..12]),
            }
        }
        Ok(sealed)
    }

    /// The boxes this device added, each as the controller has it now
    pub fn joined_boxes(&self) -> Result<Vec<JoinedBox>, String> {
        let control = Control::from_fleet()?;
        Ok(self.added()?.iter().map(|a| self.joined_box(&control, a).unwrap_or(JoinedBox {
            key: a.box_key.clone(), added: a.added, lifecycle: "unknown".into(), seen: 0, release: 0, placed: 0, notice: None,
        })).collect())
    }

    /// Pause, resume or retire a box this device added
    pub fn change_box(&self, box_key: &str, change: &str) -> Result<JoinedBox, String> {
        if !matches!(change, "pause" | "resume" | "retire") {
            return Err("pause, resume or retire".into());
        }
        let control = Control::from_fleet()?;
        let a = self.added()?.into_iter().find(|a| a.box_key == box_key).ok_or("not a box this device added")?;
        self.owner_call(&control, &a, "box-owner",
            serde_json::json!({ "box_key": box_key, "change": change }).to_string())?;
        self.joined_box(&control, &a)
    }

    fn admin_secret(&self, make: bool) -> Result<Option<crypto_box::SecretKey>, String> {
        let (key, _) = self.device_signer()?;
        if let Some(b) = self.ownership_open(key.as_ref(), ADMIN_SECRET)? {
            let s: [u8; 32] = b.as_slice().try_into().map_err(|_| "the admin key kept here is damaged")?;
            return Ok(Some(crypto_box::SecretKey::from(s)));
        }
        if !make {
            return Ok(None);
        }
        let mut s = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(s.as_mut()).map_err(|e| e.to_string())?;
        self.ownership_save(key.as_ref(), ADMIN_SECRET, s.as_ref())?;
        Ok(Some(crypto_box::SecretKey::from(*s)))
    }

    fn admin_only(&self) -> Result<([u8; 32], commonty_accounts_worker::service::State), String> {
        let account = self.account_key()?;
        let st = self.fresh_state()?;
        if !st.current_admin(&account) {
            return Err("only admins do this".into());
        }
        Ok((account, st))
    }

    /// An admin's key for box records, made on this device and published:
    /// members' apps seal each new box's record to it
    pub fn publish_admin_key(&self) -> Result<String, String> {
        let (account, _) = self.admin_only()?;
        let control = Control::from_fleet()?;
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let secret = self.admin_secret(true)?.ok_or("no admin key")?;
        let public = *secret.public_key().as_bytes();
        let (me, subject) = self.device_signer()?;
        let k = ownership::sign_admin_key(&fleet, &account, &Speak(me.as_ref()), &public, now());
        let sign = |m: &[u8]| me.sign(m);
        control.call(&sign, &subject, "admin-key", serde_json::to_string(&k).map_err(|e| e.to_string())?)?;
        Ok(hex::encode(public))
    }

    fn admin_order(&self, action: &str, remove: Vec<String>, reseal: BTreeMap<String, Vec<ownership::Sealed>>) -> Result<serde_json::Value, String> {
        let (account, _) = self.admin_only()?;
        let control = Control::from_fleet()?;
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let (me, subject) = self.device_signer()?;
        let at = now();
        let mut command = commonty_accounts_worker::fleet::AdminCommand {
            fleet,
            account,
            by: me.public(),
            names_count: self.users()?.count(),
            // each order a higher number than the last: milliseconds
            sequence: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis() as u64,
            issued_at: at,
            expires_at: at + 25,
            scope: order_scope(&fleet, action, &remove, &reseal),
            signature: String::new(),
        };
        command.signature = hex::encode(me.sign(&commonty_accounts_worker::fleet::admin_bytes(&command)));
        let order = AdminOrder { command, action: action.into(), remove, reseal };
        let sign = |m: &[u8]| me.sign(m);
        serde_json::from_str(&control.call(&sign, &subject, "admin-boxes", serde_json::to_string(&order).map_err(|e| e.to_string())?)?)
            .map_err(|e| e.to_string())
    }

    /// The fleet's joined boxes as an admin sees them: each one's owner read
    /// from the record sealed to this admin and checked against the names
    /// log. Records sealed to admins no longer current are sealed again to
    /// those who are now, on the way.
    pub fn admin_boxes(&self) -> Result<serde_json::Value, String> {
        let (_, st) = self.admin_only()?;
        let control = Control::from_fleet()?;
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let secret = self.admin_secret(false)?;
        let mine = secret.as_ref().map(|s| hex::encode(s.public_key().as_bytes()));
        let v = self.admin_order("boxes", vec![], BTreeMap::new())?;
        let count = self.users()?.count();
        let admins: Vec<String> = serde_json::from_value(v["admins"].clone()).unwrap_or_default();
        let published: Vec<ownership::AdminKey> = serde_json::from_value(v["admin_keys"].clone()).unwrap_or_default();
        // sealed only to keys the names log backs, and only when the
        // controller's list is exactly those
        let targets = ownership::seal_targets(&published, &admins, &st, &fleet);
        let mut reseal = BTreeMap::new();
        let mut out = Vec::new();
        for b in v["boxes"].as_array().into_iter().flatten() {
            let key = b["box"].as_str().unwrap_or_default().to_string();
            let sealed: Vec<ownership::Sealed> = serde_json::from_value(b["sealed"].clone()).unwrap_or_default();
            let opened = secret.as_ref().ok_or("publish your admin key to read whose boxes are whose".to_string())
                .and_then(|s| ownership::open(&sealed, s))
                .and_then(|r| {
                    let box_key = commonty_accounts::users::hex32(&key)?;
                    r.check_current(&st, count, &fleet, &box_key).map(|account| (r, account))
                });
            let (owner, problem) = match &opened {
                Ok((_, account)) => (name_of(&st, account), None),
                Err(e) => (None, Some(e.clone())),
            };
            if let (Ok((record, _)), true, Ok(keys)) = (&opened, b["reseal"].as_bool() == Some(true), &targets) {
                if let Ok(s) = ownership::seal(record, keys) {
                    reseal.insert(key.clone(), s);
                }
            }
            out.push(AdminBox { key, lifecycle: lifecycle(&b["lifecycle"]), owner, problem });
        }
        if let Err(e) = &targets {
            eprintln!("box records not re-sealed: {e}");
        }
        if !reseal.is_empty() {
            if let Err(e) = self.admin_order("reseal", vec![], reseal) {
                eprintln!("re-sealing box records: {e}");
            }
        }
        let view = serde_json::json!({ "published": mine.is_some_and(|m| admins.contains(&m)), "boxes": out });
        // kept for the next time Settings opens, which draws from it at once
        if let Ok(account) = self.account_key() {
            if let Ok(b) = serde_json::to_vec(&serde_json::json!({ "account": hex::encode(account), "view": view })) {
                let _ = commonty_storage::boxes::atomic_write(&self.dir, ADMIN_BOXES, &b, None);
            }
        }
        Ok(view)
    }

    /// The fleet's boxes as this device last read them for this account,
    /// with no call to the controller, the users service or the boxes:
    /// Settings draws them at once and reads them again behind. Null when
    /// none were read here
    pub fn admin_boxes_kept(&self) -> Result<serde_json::Value, String> {
        self.unlocked_now()?;
        let account = hex::encode(self.account_key()?);
        let kept: serde_json::Value = std::fs::read(self.dir.join(ADMIN_BOXES))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Ok(if kept["account"] == account.as_str() { kept["view"].clone() } else { serde_json::Value::Null })
    }

    /// An admin takes a box out of the fleet for good
    pub fn admin_remove_box(&self, box_key: &str) -> Result<(), String> {
        commonty_accounts::users::hex32(box_key)?;
        self.admin_order("remove", vec![box_key.to_string()], BTreeMap::new()).map(|_| ())
    }
}

/// The fleet's boxes as last read, in the app's folder (admin_boxes_kept)
const ADMIN_BOXES: &str = "admin-boxes.json";

fn name_of(st: &commonty_accounts_worker::service::State, account: &[u8; 32]) -> Option<String> {
    st.names.accounts.iter().find(|m| &m.key == account).map(|m| String::from_utf8_lossy(m.name.bytes()).into_owned())
}

/// A private job this device sent and waits on
#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    kept: commonty_ci_client::private::Kept,
    repo: String,
    box_key: String,
    revision: String,
    workflow: String,
    job_name: String,
    sent: u64,
    /// the queued job it was, for its run and its check; None for one run by
    /// hand
    #[serde(default)]
    spec: Option<commonty_git::dispatch::JobSpec>,
    /// what it takes of its box, and whether it holds the Windows slot; none
    /// (sent by hand, or by an older app) is the whole box
    #[serde(default)]
    takes: Option<(Size, bool)>,
    /// the job's token, stopped when it is no longer out
    #[serde(default)]
    token: Option<crate::jobtoken::Token>,
}
const PENDING: &str = "control-jobs";
/// held while the list is read, changed and written: a job sent while others
/// are collected is not lost
static PENDING_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Device {
    fn pending(&self) -> Result<Vec<Pending>, String> {
        let (key, _) = self.device_signer()?;
        match self.ownership_open(key.as_ref(), PENDING)? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            None => Ok(vec![]),
        }
    }
    fn save_pending(&self, list: &[Pending]) -> Result<(), String> {
        let (key, _) = self.device_signer()?;
        let bytes = Zeroizing::new(serde_json::to_vec(list).map_err(|e| e.to_string())?);
        self.ownership_save(key.as_ref(), PENDING, &bytes)
    }

    /// A private repository's workflow job run on one of this account's own
    /// boxes (docs/design/ci.md, Carrying a private job): the repository at
    /// the branch's tip bundled, sealed to the box with a new key for the
    /// job's results, put in the owner's space on the boxes, and the box told
    /// through the controller. Returns the job's id
    pub fn run_private_job(&self, repo: &str, branch: &str, workflow: &str, job_name: &str, box_key: &str) -> Result<String, String> {
        use commonty_ci_client::{Architecture, Input, Os, Target};
        let control = Control::from_fleet()?;
        let a = self.added()?.into_iter().find(|a| a.box_key == box_key).ok_or("not a box this device added")?;
        let offer = self.job_offer(&control, &a)?;

        // the repository at the branch's tip, from this device's mirror
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        let local = crate::gitlocal::local(self, &self.dir.join("git"), &me);
        // the copy is read below: not taken away meanwhile (mirrors.rs)
        let _use = commonty_git::mirrors::using();
        let (_, refs) = self.with_client_mut(|c| local.mirror(c, repo))?;
        let revision = refs.get(&format!("refs/heads/{branch}")).or_else(|| refs.get(branch)).cloned().ok_or("no such branch")?;
        let bare = local.bare(repo);
        let workflow_bytes = git_in(&bare, &["show", &format!("{revision}:{workflow}")])?;
        // the image the job's runs-on names, as the box has it ready
        let parsed = commonty_ci_workflow::workflow::parse(workflow, &workflow_bytes)?;
        let job = parsed.jobs.iter().find(|j| j.id == job_name).ok_or("no such job in the workflow")?;
        let all = commonty_ci_workflow::images::builtin();
        let image = commonty_ci_workflow::images::pick(&all, &job.runs_on).ok_or("no runner image answers the job's runs-on")?;
        let input = Input {
            version: 1,
            job: String::new(),
            source: String::new(),
            revision: revision.clone(),
            workflow: workflow.into(),
            workflow_digest: commonty_ci_client::digest(&workflow_bytes),
            job_name: job_name.into(),
            engine_revision: commonty_ci_client::ENGINE_REV.into(),
            target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: image.name.clone(), entitlements: vec![] },
            requirements: Default::default(),
            timeout_seconds: OWN_SECONDS,
            private: true,
            deployment: false,
            fork: false,
            network: commonty_ci_client::Network::Outbound,
            effect: commonty_control_worker::protocol::EffectClass::Unknown,
            event: "workflow_dispatch".into(),
            branch: branch.into(),
            secrets: vec![],
            context: None,
            actions: None,
            resolved: None, cache: None,
        };
        let input = for_box(input, image, &job.runs_on, &offer, box_key)?;
        let (kept, sent) = self.send_to_box(&control, &a, &offer, input, &bare, String::new(), &[], false)?;
        let job = kept.job.clone();
        self.remember(Pending {
            kept, repo: repo.into(), box_key: box_key.into(), revision,
            workflow: workflow.into(), job_name: job_name.into(), sent, spec: None, takes: None, token: None,
        })?;
        Ok(job)
    }

    fn remember(&self, pending: Pending) -> Result<(), String> {
        let _held = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = self.pending()?;
        list.push(pending);
        self.save_pending(&list)
    }

    /// The box's CI key, the images it has ready and the most it gives a
    /// job, as it published them for its owner
    fn job_offer(&self, control: &Control, a: &Added) -> Result<Offer, String> {
        let status: serde_json::Value = serde_json::from_str(&self.owner_call(control, a, "job-status",
            serde_json::to_string(&a.box_key).map_err(|e| e.to_string())?)?).map_err(|e| e.to_string())?;
        let transport: serde_json::Value = serde_json::from_str(status["transport"].as_str().ok_or("the box has not published its CI key")?)
            .map_err(|e| e.to_string())?;
        Offer::read(&transport)
    }

    /// Seals the job and its source to the box, puts them in the owner's space
    /// there and tells the box; returns what opens its results, and when
    #[allow(clippy::too_many_arguments)]
    fn send_to_box(
        &self,
        control: &Control,
        a: &Added,
        offer: &Offer,
        input: commonty_ci_client::Input,
        bare: &std::path::Path,
        assignment: String,
        secrets: &[(String, Zeroizing<String>, String)],
        once: bool,
    ) -> Result<(commonty_ci_client::private::Kept, u64), String> {
        use commonty_ci_client::private;
        let box_key = a.box_key.as_str();
        let seed: [u8; 32] = commonty_accounts::users::hex32(&a.seed)?;
        let owner = SigningKey::from_bytes(&seed);
        let tmp = self.dir.join("ci-tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let bundle_path = tmp.join(format!("{}.bundle", std::process::id()));
        // a bundle names refs, and the commit may be no branch's tip now
        let named = "refs/heads/commonty-ci-send";
        git_in(bare, &["update-ref", named, &input.revision])?;
        // and what the run's earlier jobs uploaded, when the job is told of it
        let inherited = "refs/heads/commonty-ci-artifacts";
        let artifacts = input.resolved.as_ref().and_then(|r| r.artifacts.clone());
        let mut create = vec!["bundle".to_string(), "create".into(), bundle_path.to_string_lossy().into_owned(), named.into()];
        if let Some(commit) = &artifacts {
            git_in(bare, &["update-ref", inherited, commit])?;
            create.push(inherited.into());
        }
        let made = git_in(bare, &create.iter().map(String::as_str).collect::<Vec<_>>());
        if artifacts.is_some() {
            let _ = git_in(bare, &["update-ref", "-d", inherited]);
        }
        let _ = git_in(bare, &["update-ref", "-d", named]);
        let bundle = made.and_then(|_| std::fs::read(&bundle_path).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&bundle_path);
        let pins = commonty_ci_client::start::Pins {
            fleet: control.fleet.clone(),
            controller: control.key.clone(),
            controller_epoch: control.epoch,
            target: box_key.into(),
        };
        let mut subject_seed = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(subject_seed.as_mut()).map_err(|e| e.to_string())?;
        let subject = SigningKey::from_bytes(&subject_seed);
        let at = now();
        let prepared = private::prepare(input, &bundle?, &subject, &owner, &offer.info, &pins, at, at, secrets)?;
        let (delivery, source, space) = self.with_client(|c| {
            let stores: Vec<_> = c.places().iter().filter_map(|p| c.store(p.id).cloned()).collect();
            let refs: Vec<&dyn commonty_storage::boxes::PieceStore> = stores.iter().map(|s| s.as_ref()).collect();
            Ok((
                commonty_ci_client::objects::put(&refs, &prepared.deliveries)?,
                commonty_ci_client::objects::put(&refs, &prepared.source)?,
                hex::encode(c.owner()),
            ))
        })?;
        let notice = commonty_control_worker::jobs::JobNotice {
            job: prepared.kept.job.clone(), box_key: box_key.into(), space, delivery, source, assignment, sent: 0, once,
        };
        self.owner_call(control, a, "job-send", serde_json::to_string(&notice).map_err(|e| e.to_string())?)?;
        Ok((prepared.kept.clone(), at))
    }

    /// What a queued job may read: the secrets its text names that its ref
    /// and workflow may have. None for a fork's pull request
    fn secret_names(&self, local: &commonty_git::app::Local, spec: &commonty_git::dispatch::JobSpec) -> Result<std::collections::BTreeSet<String>, String> {
        let source = git_in(&local.bare(&spec.repo), &["show", &format!("{}:{}", spec.commit, spec.workflow)])?;
        commonty_ci_workflow::secrets::referenced(&source, &spec.job_name)
    }

    /// What a job about to be sent gets. The caller has passed it through
    /// `gated`, which is what lets it have its environment's
    fn secrets_of(&self, local: &commonty_git::app::Local, spec: &commonty_git::dispatch::JobSpec) -> Result<Vec<(String, Zeroizing<String>, String)>, String> {
        if spec.fork || spec.secrets == "none" {
            return Ok(vec![]);
        }
        let names = self.secret_names(local, spec)?;
        let git_ref = spec.context.github["ref"].as_str().unwrap_or_default();
        let given = self.with_client_mut(|c| commonty_git::secrets::for_job(c, &spec.repo, &names, git_ref, &spec.workflow, spec.fork, spec.environment.as_deref()))?;
        Ok(given.into_iter().map(|g| (g.name, g.value, g.reference)).collect())
    }

    /// The waiting jobs that may be sent (environments.rs). A refused one
    /// fails, saying why
    fn gated(&self, queue: &commonty_git::dispatch::Queue, waiting: Vec<commonty_git::dispatch::JobSpec>) -> Result<Vec<commonty_git::dispatch::JobSpec>, String> {
        if waiting.iter().all(|s| s.environment.is_none()) {
            return Ok(waiting);
        }
        let (go, refused) = self.with_client_mut(|c| commonty_git::environments::sift(c, queue, waiting))?;
        for (spec, why) in refused {
            self.unrun_run(&spec, "failure", &why)?;
            queue.take(&spec.job)?;
            self.report_run(&spec, false, BTreeMap::new())?;
        }
        Ok(go)
    }

    /// The queued jobs that run on this account's own hardware, each sent to
    /// a box that has its image and nothing of ours to run
    fn send_queued(&self, control: &Control, local: &commonty_git::app::Local) -> Result<(), String> {
        let queue = commonty_git::dispatch::Queue::at(&local.dir);
        let runs = queue.runs();
        let waiting = self.gated(&queue, queue.list().into_iter().filter(goes_home).filter(|s| !runs.waits(s)).collect())?;
        if waiting.is_empty() {
            return Ok(());
        }
        let (key, _) = self.device_signer()?;
        let sign = |m: &[u8]| key.sign(m);
        let mut loads: BTreeMap<String, Load> = BTreeMap::new();
        for p in self.pending()? {
            // the whole box for one of unknown size
            let (size, windows) = p.takes.unwrap_or((Size { cpu_millis: u64::MAX, memory_bytes: u64::MAX, scratch_bytes: 0 }, false));
            loads.entry(p.box_key).or_default().add(size, windows);
        }
        let mut free = Vec::new();
        for a in self.added()? {
            match self.job_offer(control, &a) {
                Ok(offer) => free.push((a, offer)),
                Err(e) => eprintln!("CI on a box: {e}"),
            }
        }
        let images = commonty_ci_workflow::images::builtin();
        for spec in waiting {
            // the image asked for on any free box, before one standing in
            let mut wanted = commonty_ci_workflow::images::candidates(&images, &spec.runs_on);
            // an image the steps chose, not the labels (the emulator's)
            if !wanted.iter().any(|i| Some(&i.name) == spec.image.as_ref()) {
                wanted = images.iter().filter(|i| Some(&i.name) == spec.image.as_ref()).collect();
            }
            let Some((image, a, offer)) = wanted.into_iter().find_map(|image| {
                // the emptiest box it fits: jobs spread before they share
                let (a, offer) = free
                    .iter()
                    .filter(|(a, o)| {
                        let load = loads.get(&a.box_key).copied().unwrap_or_default();
                        o.named.contains_key(&image.name) && load.takes(o.capacity, size_on(image, &spec.runs_on, o), image.box_licence)
                    })
                    .min_by_key(|(a, _)| loads.get(&a.box_key).map_or(0, |l| l.jobs))?;
                Some((image, a, offer))
            }) else { continue };
            let spec = commonty_git::dispatch::JobSpec { image: Some(image.name.clone()), ..spec };
            let sent = (|| -> Result<(), String> {
                let _use = commonty_git::mirrors::using();
                let fork = spec.pull.filter(|_| spec.fork);
                let bare = match fork {
                    Some(n) => {
                        if !commonty_git::pulls::fork_head_is(local, &spec.repo, n, &spec.commit) {
                            return Err("the fork's branch has moved on".into());
                        }
                        commonty_git::pulls::fork_copy(local, &spec.repo, n)
                    }
                    None => {
                        self.with_client_mut(|c| local.mirror(c, &spec.repo))?;
                        local.bare(&spec.repo)
                    }
                };
                let mut input = public_input(&spec).ok_or("no runner image")?;
                if spec.once.is_some() {
                    input.job = spec.job.clone();
                }
                input.private = true;
                input.cache = cache_of(&spec);
                input.network = commonty_ci_client::Network::Outbound;
                input.effect = commonty_control_worker::protocol::EffectClass::Unknown;
                input.target.os = os_of(image.os);
                input.timeout_seconds = spec.timeout_minutes.map_or(OWN_SECONDS, |m| m.saturating_mul(60).min(24 * 3600));
                let mut input = for_box(input, image, &spec.runs_on, offer, &a.box_key)?;
                if let Some(r) = input.resolved.as_mut().filter(|r| r.artifacts.is_some()) {
                    r.artifacts = queue.runs().artifacts_commit(&spec, &bare)?;
                }
                // the run's check, for the box to sign
                let check = commonty_git::dispatch::assignment(&spec, &local.username, &a.box_key, now()).sign_with(key.public(), &sign)?;
                let stub = serde_json::json!({ "assignment": check, "event": spec.event }).to_string();
                let mut secrets = self.secrets_of(local, &spec)?;
                let mut token = None;
                if !spec.fork {
                    if let Some((made, value)) = self.job_token(local, &spec, GIVE_UP_SECONDS)? {
                        let mut reference = [0u8; 32];
                        getrandom::getrandom(&mut reference).map_err(|e| e.to_string())?;
                        secrets.push((commonty_ci_workflow::secrets::JOB_TOKEN.into(), value, hex::encode(reference)));
                        token = Some(made);
                    }
                }
                let (kept, sent) = match self.send_to_box(control, a, offer, input, &bare, stub, &secrets, spec.once.is_some()) {
                    Ok(sent) => sent,
                    Err(e) => {
                        self.stop_token(&token)?;
                        return Err(e);
                    }
                };
                self.remember(Pending {
                    kept, repo: spec.repo.clone(), box_key: a.box_key.clone(), revision: spec.commit.clone(),
                    workflow: spec.workflow.clone(), job_name: spec.job_name.clone(), sent, spec: Some(spec.clone()),
                    takes: Some((size_on(image, &spec.runs_on, offer), image.box_licence)),
                    token,
                })
            })();
            match sent {
                Ok(()) => {
                    loads.entry(a.box_key.clone()).or_default().add(size_on(image, &spec.runs_on, offer), image.box_licence);
                    queue.take(&spec.job)?;
                }
                // another device sent it: the run is that device's
                Err(e) if spec.once.is_some() && taken(&e) => queue.runs().leave(&spec, &queue)?,
                Err(e) => eprintln!("job {} of {}: not sent: {e}", spec.job_name, spec.repo),
            }
        }
        Ok(())
    }

    /// The private jobs this device waits on: each one the box reported done
    /// is opened and stored as a CI run of its repository (its log and
    /// artifacts, encrypted like the repository); returns what is still out
    pub fn collect_private_jobs(&self) -> Result<serde_json::Value, String> {
        let control = Control::from_fleet()?;
        let mut still = Vec::new();
        let mut done = Vec::new();
        let _held = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let out = self.pending()?;
        let tokens: Vec<(String, Option<crate::jobtoken::Token>)> = out.iter().map(|p| (p.kept.job.clone(), p.token.clone())).collect();
        for p in out {
            let Some(a) = self.added()?.into_iter().find(|a| a.box_key == p.box_key) else {
                self.moved_on(&p, false, Default::default())?;
                continue;
            };
            let status: serde_json::Value = serde_json::from_str(&self.owner_call(&control, &a, "job-status",
                serde_json::to_string(&p.box_key).map_err(|e| e.to_string())?)?).map_err(|e| e.to_string())?;
            let report = status["reports"].as_array().into_iter().flatten().find(|r| r["job"] == p.kept.job.as_str()).cloned();
            let Some(report) = report else {
                // a box that never took it, or went away, is not waited on
                // for ever
                if now().saturating_sub(p.sent) < GIVE_UP_SECONDS {
                    still.push(p);
                } else {
                    done.push(serde_json::json!({ "job": p.kept.job, "conclusion": "failure" }));
                    self.moved_on(&p, false, Default::default())?;
                }
                continue;
            };
            let report: commonty_control_worker::jobs::JobReport = serde_json::from_value(report).map_err(|e| e.to_string())?;
            match report.state.as_str() {
                "candidate" => {
                    let run = self.store_private_run(&p, &report)?;
                    done.push(run);
                }
                "failing" => {
                    if let Some(spec) = &p.spec {
                        self.failing_run(spec)?;
                    }
                    still.push(p);
                }
                "failed" => {
                    done.push(serde_json::json!({ "job": p.kept.job, "conclusion": "failure" }));
                    self.moved_on(&p, false, Default::default())?;
                }
                _ => still.push(p),
            }
        }
        // jobs a failure stops: their boxes are freed at once
        let mut kept = Vec::new();
        for p in still {
            let stop = p.spec.as_ref().and_then(|s| Some((s, self.run_queue().ok()?.runs().to_stop(s)?)));
            let Some((spec, because)) = stop else {
                kept.push(p);
                continue;
            };
            let Some(a) = self.added()?.into_iter().find(|a| a.box_key == p.box_key) else {
                self.halt(spec, because.as_deref())?;
                continue;
            };
            let body = serde_json::to_string(&(&p.box_key, &p.kept.job)).map_err(|e| e.to_string())?;
            match self.owner_call(&control, &a, "job-stop", body) {
                Ok(_) => {
                    done.push(serde_json::json!({ "job": p.kept.job, "conclusion": "stopped" }));
                    self.halt(spec, because.as_deref())?;
                }
                Err(e) => {
                    eprintln!("CI: a job not stopped: {e}");
                    kept.push(p);
                }
            }
        }
        self.save_pending(&kept)?;
        for (job, token) in tokens {
            if !kept.iter().any(|p| p.kept.job == job) {
                self.stop_token(&token)?;
            }
        }
        Ok(serde_json::json!({ "done": done, "waiting": kept.len() }))
    }

    fn store_private_run(&self, p: &Pending, report: &commonty_control_worker::jobs::JobReport) -> Result<serde_json::Value, String> {
        let get = |name: &str| -> Result<Vec<u8>, String> {
            let o = report.outputs.iter().find(|o| o.name == name).ok_or("an output is missing")?;
            self.with_client(|c| {
                let mut last = "no box gives it back".to_string();
                for p in c.places() {
                    if let Some(s) = c.store(p.id) {
                        match commonty_ci_client::objects::get(s.as_ref(), &o.object) {
                            Ok(bytes) => return Ok(bytes),
                            Err(e) => last = e,
                        }
                    }
                }
                Err(last)
            })
        };
        let (mut output, log, artifacts) =
            commonty_ci_client::private::open_results(&p.kept, &get("result")?, &get("log")?, &get("artifacts")?)?;
        let name = p.spec.as_ref().and_then(|s| s.name.as_deref()).unwrap_or(&p.job_name);
        // the log is masked again here, before it is stored; an output that
        // holds a secret is not passed on (GitHub drops it too)
        let held: Vec<String> = match &p.spec {
            Some(spec) => {
                let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
                let local = crate::gitlocal::local(self, &self.dir.join("git"), &me);
                if spec.fork || spec.secrets == "none" {
                    vec![]
                } else {
                    let names = self.secret_names(&local, spec)?;
                    let values = self.with_client_mut(|c| commonty_git::secrets::values(c, &spec.repo, &names, spec.environment.as_deref()))?;
                    values.into_iter().map(|v| v.to_string()).collect()
                }
            }
            None => vec![],
        };
        let mut masked = Vec::new();
        commonty_git::ci::mask(&log[..], &mut masked, &held)?;
        // no part of the job's token is kept, however it was broken up
        let token = p.token.as_ref().map(|t| t.secret.as_str()).unwrap_or_default();
        let holds_token = |bytes: &[u8]| !token.is_empty() && commonty_ci_workflow::secrets::holds_part(bytes, token);
        if holds_token(&masked) {
            masked = commonty_ci_workflow::secrets::mask_parts(&masked, token);
        }
        // a public repository's artifacts are public: ones that hold a
        // secret are not kept
        let leaked = holds_token(&artifacts) || held.iter().any(|s| s.len() >= 4 && artifacts.windows(s.len()).any(|w| w == s.as_bytes()));
        let kept_artifacts: &[u8] = if leaked {
            masked.extend_from_slice(b"\ncommonty: the job's artifacts and summaries held a secret and were not kept\n");
            &[]
        } else {
            &artifacts
        };
        // what the job asked for, before its run is written: one that fails
        // makes the run red, and the box's passing check is not kept
        let mut refused = Vec::new();
        if let Some(spec) = &p.spec {
            let passed = output.verdict == commonty_ci_client::Verdict::Verified;
            refused = self.job_asks(spec, &p.kept.job, &p.token, passed, &artifacts)?;
        }
        for line in &refused {
            let line = format!("\ncommonty: {line}");
            let line = if token.is_empty() { line.into_bytes() } else { commonty_ci_workflow::secrets::mask_parts(line.as_bytes(), token) };
            masked.extend_from_slice(&line);
        }
        if !refused.is_empty() {
            output.verdict = commonty_ci_client::Verdict::Failed;
        }
        let run = self.store_run(&p.repo, &p.kept.job, &p.revision, &p.workflow, name, p.sent, &output, &masked, kept_artifacts)?;
        if refused.is_empty() && report.outputs.iter().any(|o| o.name == "check") {
            self.keep_check(&p.repo, &p.box_key, &get("check")?)?;
        }
        let passed = output.verdict == commonty_ci_client::Verdict::Verified;
        let mut outputs = commonty_git::runs::report_of(&artifacts).outputs;
        outputs.retain(|_, v| !holds_token(v.as_bytes()) && !held.iter().any(|s| !s.is_empty() && v.contains(s.as_str())));
        if let Some(spec) = &p.spec {
            self.keep_artifacts(spec, &artifacts)?;
        }
        self.moved_on(p, passed, outputs)?;
        Ok(run)
    }

    /// The box's check of a run kept beside the repository's records, when it
    /// is this box's
    fn keep_check(&self, repo: &str, box_key: &str, bytes: &[u8]) -> Result<(), String> {
        let check: commonty_ci_workflow::checks::Check = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if check.assignment.runner != box_key {
            return Ok(());
        }
        self.with_client_mut(|c| {
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            commonty_git::checks::store(c, repo, &check, &fresh)
        })
    }

    /// A queued job is done: its run queues what may start now
    fn moved_on(&self, p: &Pending, passed: bool, outputs: BTreeMap<String, String>) -> Result<(), String> {
        let Some(spec) = &p.spec else { return Ok(()) };
        self.report_run(spec, passed, outputs)
    }

    fn keep_artifacts(&self, spec: &commonty_git::dispatch::JobSpec, artifacts: &[u8]) -> Result<(), String> {
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        let queue = commonty_git::dispatch::Queue::at(&crate::gitlocal::local(self, &self.dir.join("git"), &me).dir);
        queue.runs().keep_artifacts(spec, artifacts)
    }

    fn run_queue(&self) -> Result<commonty_git::dispatch::Queue, String> {
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        Ok(commonty_git::dispatch::Queue::at(&crate::gitlocal::local(self, &self.dir.join("git"), &me).dir))
    }

    /// A step of a running job failed: its run has failed now
    fn failing_run(&self, spec: &commonty_git::dispatch::JobSpec) -> Result<(), String> {
        let queue = self.run_queue()?;
        let moved = queue.runs().failing(spec, &queue, now())?;
        self.act_on(&queue, moved)
    }

    /// A job ended by us, not by its own doing
    fn halt(&self, spec: &commonty_git::dispatch::JobSpec, because: Option<&str>) -> Result<(), String> {
        use commonty_ci_workflow::graph::Conclusion;
        let queue = self.run_queue()?;
        if let Some(job) = because {
            self.stopped_run(spec, job)?;
        }
        let moved = queue.runs().report(spec, Conclusion::Cancelled, BTreeMap::new(), &queue, now())?;
        self.act_on(&queue, moved)
    }

    /// What a run's move asks of the queue: queued legs to drop (one on a box
    /// is stopped by the next collection) and jobs that never start
    fn act_on(&self, queue: &commonty_git::dispatch::Queue, moved: commonty_git::runs::Moved) -> Result<(), String> {
        if let Some(job) = &moved.because {
            for spec in &moved.stopped {
                self.stopped_run(spec, job)?;
            }
        }
        for job in moved.cancel {
            if let Some(waiting) = queue.list().into_iter().find(|s| s.job == job) {
                queue.take(&job)?;
                self.halt(&waiting, queue.runs().to_stop(&waiting).flatten().or_else(|| moved.because.clone()).as_deref())?;
            }
        }
        Ok(())
    }

    /// The record of a job stopped for another's failure: neither cancelled
    /// nor failed, so nobody looks for a second fault
    fn stopped_run(&self, spec: &commonty_git::dispatch::JobSpec, because: &str) -> Result<(), String> {
        self.unrun_run(spec, "stopped", &format!("stopped, because {because} failed"))
    }

    /// The record of a job that was never sent, its log saying why
    fn unrun_run(&self, spec: &commonty_git::dispatch::JobSpec, conclusion: &str, why: &str) -> Result<(), String> {
        let tmp = self.dir.join("ci-tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let log = tmp.join(format!("{}.stopped", &spec.job[..16]));
        std::fs::write(&log, format!("{why}\n")).map_err(|e| e.to_string())?;
        let run = commonty_git::ci::Run {
            run: spec.job[..32].to_string(),
            commit: spec.commit.clone(),
            workflow: spec.workflow.clone(),
            job: spec.name.clone().unwrap_or_else(|| spec.job_name.clone()),
            conclusion: conclusion.into(),
            started: now(),
            finished: now(),
        };
        let files = [commonty_git::ci::File { name: "log".into(), kind: commonty_git::record::OutputKind::Log, path: log.clone() }];
        let stored = self.with_client_mut(|c| {
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            commonty_git::ci::store(c, &spec.repo, run, &files, &[], &fresh)
        });
        let _ = std::fs::remove_file(log);
        stored.map(|_| ())
    }

    fn report_run(&self, spec: &commonty_git::dispatch::JobSpec, passed: bool, outputs: BTreeMap<String, String>) -> Result<(), String> {
        use commonty_ci_workflow::graph::Conclusion;
        let queue = self.run_queue()?;
        let conclusion = if passed { Conclusion::Success } else { Conclusion::Failure };
        let moved = queue.runs().report(spec, conclusion, outputs, &queue, now())?;
        self.act_on(&queue, moved)
    }

    /// A job's opened results stored as the repository's CI run (Logs)
    #[allow(clippy::too_many_arguments)]
    fn store_run(&self, repo: &str, job: &str, revision: &str, workflow: &str, job_name: &str, started: u64,
        output: &commonty_ci_client::Output, log: &[u8], artifacts: &[u8]) -> Result<serde_json::Value, String> {
        let tmp = self.dir.join("ci-tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let log_path = tmp.join(format!("{}.log", &job[..16]));
        let art_path = tmp.join(format!("{}.tar", &job[..16]));
        std::fs::write(&log_path, log).map_err(|e| e.to_string())?;
        std::fs::write(&art_path, artifacts).map_err(|e| e.to_string())?;
        let conclusion = if output.verdict == commonty_ci_client::Verdict::Verified { "success" } else { "failure" };
        let run = commonty_git::ci::Run {
            run: job[..32].to_string(),
            commit: revision.to_string(),
            workflow: workflow.to_string(),
            job: job_name.to_string(),
            conclusion: conclusion.into(),
            started,
            finished: now(),
        };
        let mut files = vec![
            commonty_git::ci::File { name: "log".into(), kind: commonty_git::record::OutputKind::Log, path: log_path.clone() },
            commonty_git::ci::File { name: "artifacts.tar".into(), kind: commonty_git::record::OutputKind::Artifact, path: art_path.clone() },
        ];
        let summary_path = tmp.join(format!("{}.md", &job[..16]));
        if let Some(page) = commonty_git::runs::summary(log, artifacts) {
            std::fs::write(&summary_path, page).map_err(|e| e.to_string())?;
            files.push(commonty_git::ci::File { name: "summary.md".into(), kind: commonty_git::record::OutputKind::Artifact, path: summary_path.clone() });
        }
        let r = self.with_client_mut(|c| {
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            commonty_git::ci::store(c, repo, run, &files, &[], &fresh)
        });
        let _ = std::fs::remove_file(&log_path);
        let _ = std::fs::remove_file(&art_path);
        let _ = std::fs::remove_file(&summary_path);
        let rec = r?;
        Ok(serde_json::json!({ "job": job, "run": rec.run, "conclusion": conclusion, "image": output.image }))
    }
}

/// A public job this device submitted (docs/design/ci.md, Carrying a public
/// job) and waits on
#[derive(Clone, Serialize, Deserialize)]
struct PublicPending {
    spec: commonty_git::dispatch::JobSpec,
    made: commonty_ci_client::public::Made,
    submitted: u64,
    /// when the deliveries were last sent, 0 not yet
    sent: u64,
    /// where they were sent: the assignment, the box's key and name
    placed: Option<(commonty_control_worker::protocol::JobAssignment, String, String)>,
}
const PUBLIC: &str = "control-public-jobs";
/// A public job's run, at most (its minutes are reserved from the account's)
const PUBLIC_SECONDS: u64 = 1800;
/// The deliveries are sent again when the box has not taken them by then
/// (the permits stand 90 seconds)
const RESEND_SECONDS: u64 = 150;
/// A public job is given up a day after it was submitted
const GIVE_UP_SECONDS: u64 = 86_400;

/// What a public job asks when its workflow says nothing: GitHub's smaller
/// standard runner, for half an hour (the minutes are reserved from the
/// account's month on other people's boxes)
const PUBLIC_SIZE: Size = Size { cpu_millis: 2000, memory_bytes: 7 << 30, scratch_bytes: 16 << 30 };
/// The most a public job runs, whatever its workflow says
const PUBLIC_MOST_SECONDS: u64 = 6 * 3600;
/// What a job asks of the owner's own box when its workflow says nothing:
/// GitHub's standard runner and time limit, held to the box's limits
const OWN_SIZE: Size = Size { cpu_millis: 4000, memory_bytes: 16 << 30, scratch_bytes: 32 << 30 };
const OWN_SECONDS: u64 = 6 * 3600;
/// for a box whose release publishes no limits
const UNSTATED: Size = Size { cpu_millis: 1000, memory_bytes: 1536 << 20, scratch_bytes: 64 << 30 };

fn requirements(size: Size, named: Vec<commonty_control_worker::protocol::ResourceUse>) -> commonty_control_worker::protocol::ResourceRequest {
    commonty_control_worker::protocol::ResourceRequest {
        cpu_millis: size.cpu_millis,
        memory_bytes: size.memory_bytes,
        scratch_bytes: size.scratch_bytes,
        named,
    }
}

/// What a box offers its owner's jobs
struct Offer {
    info: commonty_ci_client::transport::TransportInfo,
    /// image name -> the hash of the current one
    named: BTreeMap<String, String>,
    most: Option<Size>,
    capacity: Option<Capacity>,
}

impl Offer {
    fn read(transport: &serde_json::Value) -> Result<Offer, String> {
        Ok(Offer {
            info: serde_json::from_value(transport["info"].clone()).map_err(|e| e.to_string())?,
            named: serde_json::from_value(transport["named"].clone()).unwrap_or_default(),
            most: serde_json::from_value(transport["limits"].clone()).ok(),
            capacity: serde_json::from_value(transport["capacity"].clone()).ok(),
        })
    }
}

fn os_of(os: commonty_ci_workflow::images::Os) -> commonty_ci_client::Os {
    use commonty_ci_workflow::images::Os;
    match os {
        Os::Linux => commonty_ci_client::Os::Linux,
        Os::Windows => commonty_ci_client::Os::Windows,
        Os::MacOs => commonty_ci_client::Os::MacOs,
        // the emulator runs in a Linux guest
        Os::Android => commonty_ci_client::Os::Linux,
    }
}

fn size_on(image: &commonty_ci_workflow::images::Image, runs_on: &[String], offer: &Offer) -> Size {
    let standard = if offer.most.is_some() { OWN_SIZE } else { UNSTATED };
    commonty_ci_workflow::images::size(image, runs_on, standard, offer.most)
}

/// The job sized for the owner's box: what its labels ask within the box's
/// limits, and for Windows the box's licence and its one Windows slot
fn for_box(
    mut input: commonty_ci_client::Input,
    image: &commonty_ci_workflow::images::Image,
    runs_on: &[String],
    offer: &Offer,
    box_key: &str,
) -> Result<commonty_ci_client::Input, String> {
    if !offer.named.contains_key(&image.name) {
        return Err(format!("the box has no {} image ready yet", image.name));
    }
    let size = size_on(image, runs_on, offer);
    let mut named = vec![];
    input.target.os = os_of(image.os);
    if image.box_licence {
        let grant = commonty_ci_client::digest(format!("commonty-ci/windows-licence/v1\0{box_key}").as_bytes());
        input.target.entitlements = vec![grant.clone()];
        named.push(commonty_control_worker::protocol::ResourceUse {
            id: commonty_control_worker::protocol::windows_slot(box_key),
            units: 1,
            grant: Some(grant),
        });
    }
    input.requirements = requirements(size, named);
    Ok(input)
}

/// The repository's cache on the owner's box for a queued job: none for a
/// fork's, a tag's or a release's (what ships is built from its commit
/// alone), and written only by the default branch's own runs
fn cache_of(spec: &commonty_git::dispatch::JobSpec) -> Option<commonty_ci_client::Cache> {
    let git_ref = spec.context.github["ref"].as_str().unwrap_or_default();
    if spec.fork || spec.event == "release" || git_ref.starts_with("refs/tags/") {
        return None;
    }
    let default = spec.context.github["event"]["repository"]["default_branch"].as_str();
    let own = matches!(spec.event.as_str(), "push" | "schedule" | "workflow_dispatch");
    let write = own && default.is_some_and(|b| git_ref.strip_prefix("refs/heads/") == Some(b));
    Some(commonty_ci_client::Cache { repo: spec.repo.clone(), write })
}

fn git_in(dir: &std::path::Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned());
    }
    Ok(o.stdout)
}

fn public_input(spec: &commonty_git::dispatch::JobSpec) -> Option<commonty_ci_client::Input> {
    use commonty_ci_client::{Architecture, Input, Os, Target};
    let images = commonty_ci_workflow::images::builtin();
    let image = images.iter().find(|i| Some(&i.name) == spec.image.as_ref())?;
    let size = commonty_ci_workflow::images::size(image, &spec.runs_on, PUBLIC_SIZE, None);
    Some(Input {
        version: 1,
        job: String::new(),
        source: String::new(),
        revision: spec.commit.clone(),
        workflow: spec.workflow.clone(),
        workflow_digest: spec.workflow_digest.clone(),
        job_name: spec.job_name.clone(),
        engine_revision: commonty_ci_client::ENGINE_REV.into(),
        target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: image.name.clone(), entitlements: vec![] },
        requirements: requirements(size, vec![]),
        timeout_seconds: spec.timeout_minutes.map_or(PUBLIC_SECONDS, |m| m.saturating_mul(60).min(PUBLIC_MOST_SECONDS)),
        private: false,
        deployment: false,
        // a fork's pull request: never a secret (the input refuses one)
        fork: spec.fork,
        // public jobs reach the network outward (the job VM's rule); what they
        // did outside is not known, so the controller charges the whole hold
        network: commonty_ci_client::Network::Outbound,
        effect: commonty_control_worker::protocol::EffectClass::Unknown,
        event: spec.event.clone(),
        branch: spec.branch.clone(),
        secrets: vec![],
        context: Some(spec.context.clone()),
        actions: spec.actions.clone(),
        resolved: spec.resolved.clone(),
        cache: None,
    })
}

/// Whether the dispatcher's spec goes to any box: a public repository's Linux
/// job with no secret, OIDC token or environment
fn goes_public(spec: &commonty_git::dispatch::JobSpec) -> bool {
    use commonty_ci_workflow::images::{builtin, Os};
    spec.public && spec.runs == "any-box" && spec.secrets == "none" && !spec.oidc && spec.environment.is_none()
        // only the owner's own box runs a job's virtual machines
        && !spec.kvm
        // a box building from the public repository has no earlier job's files
        && spec.resolved.as_ref().is_none_or(|r| r.artifacts.is_none())
        && builtin().iter().any(|i| Some(&i.name) == spec.image.as_ref() && i.os == Os::Linux)
}

/// Whether it goes to the owner's own hardware now: approved, with a runner
/// image, and needing nothing the sender cannot give yet (an OIDC token). A
/// secret goes only this way. One that names an environment then passes
/// `gated`
fn goes_home(spec: &commonty_git::dispatch::JobSpec) -> bool {
    spec.runs != "wait" && !goes_public(spec) && !spec.oidc && spec.image.is_some()
}

impl Device {
    fn public_pending(&self) -> Result<Vec<PublicPending>, String> {
        let (key, _) = self.device_signer()?;
        match self.ownership_open(key.as_ref(), PUBLIC)? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            None => Ok(vec![]),
        }
    }
    fn save_public_pending(&self, list: &[PublicPending]) -> Result<(), String> {
        let (key, _) = self.device_signer()?;
        let bytes = Zeroizing::new(serde_json::to_vec(list).map_err(|e| e.to_string())?);
        self.ownership_save(key.as_ref(), PUBLIC, &bytes)
    }

    /// The public CI sender, every tick while unlocked (docs/design/ci.md,
    /// Carrying a public job): the account's minutes left written for the
    /// dispatcher; each queued job that may go to any box submitted; once
    /// placed, its deliveries sealed to the placed box, put in this
    /// account's space on that box, and the box told; once the box reported,
    /// its results read back, the run stored, its check kept and the attempt
    /// approved.
    ///
    /// Public CI, behind the window: with `scan`, the repositories' pull
    /// requests read for jobs to queue (storage, so only as part of a sync);
    /// then queued and sent jobs moved on, which asks the controller only
    /// while there are any
    pub fn ci_tick(&self, scan: bool) -> Result<(), String> {
        let me = match self.bound().filter(|b| !b.joining) {
            Some(b) => b.username,
            None => return Ok(()),
        };
        let control = Control::from_fleet()?;
        let (key, subject) = self.device_signer()?;
        let sign = |m: &[u8]| key.sign(m);
        let account = hex::encode(self.account_key()?);
        let local = crate::gitlocal::local(self, &self.dir.join("git"), &me);
        let at = now();
        // the merge queues, on what a sync brought: the records and the
        // copies only, nothing asked of the controller (git.md, Merge queue)
        if scan {
            let repos: Vec<String> = self.with_client_mut(|c| Ok(commonty_git::repo::list(c).into_iter().filter(|m| m.rid.is_some()).map(|m| m.repo).collect()))?;
            for repo in repos {
                if let Err(e) = self.with_client_mut(|c| commonty_git::queue::run(c, &local, &repo)) {
                    eprintln!("merge queue of {repo}: {e}");
                }
                if let Err(e) = self.with_client_mut(|c| commonty_git::schedules::tick(c, &local, &repo, at)) {
                    eprintln!("schedules of {repo}: {e}");
                }
            }
        }
        // the scan asks the controller and reads the names log, each a
        // Cloudflare request: at most every SCAN_EVERY, with a sync
        // (docs/internal/cloudflare-budget.md)
        let scan = scan && {
            use std::sync::atomic::Ordering;
            let due = at.saturating_sub(SCANNED.load(Ordering::SeqCst)) >= SCAN_EVERY;
            if due {
                SCANNED.store(at, Ordering::SeqCst);
            }
            due
        };
        if scan {
            let left: u64 = serde_json::from_str(&control.call(&sign, &subject, "allowance", serde_json::to_string(&account).map_err(|e| e.to_string())?)?)
                .map_err(|e| e.to_string())?;
            commonty_git::dispatch::save_allowance(&local.dir, left, at)?;
            // pull requests and their approvals, from the collaboration records
            let names = self.users().and_then(|u| u.state()).ok();
            let name_of = |k: &[u8; 32]| -> Option<String> {
                let st = names.as_ref()?;
                st.names.accounts.iter().find(|a| {
                    commonty_accounts_core::signin::find(&st.signin, &a.key).is_some_and(|i| st.signin.accounts[i].storage == *k)
                        && st.member_named(&String::from_utf8_lossy(a.name.bytes())) == Some(a.key)
                }).map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned())
            };
            let repos: Vec<String> = self.with_client_mut(|c| Ok(commonty_git::repo::list(c).into_iter().filter(|m| m.rid.is_some()).map(|m| m.repo).collect()))?;
            for repo in repos {
                if let Err(e) = self.with_client_mut(|c| commonty_git::pulls::queue(c, &local, &repo, &name_of, left > 0, at)) {
                    eprintln!("pull requests of {repo}: {e}");
                }
            }
        }
        let queue = commonty_git::dispatch::Queue::at(&local.dir);
        // nothing queued and nothing sent: nothing to ask anyone (a pending
        // list that cannot be opened counts as none here)
        let pending = self.public_pending();
        if !self.pending().map_or(true, |p| p.is_empty()) {
            self.collect_private_jobs()?;
        }
        if let Err(e) = self.send_queued(&control, &local) {
            eprintln!("CI on own boxes: {e}");
        }
        if pending.as_ref().map_or(true, |p| p.is_empty()) && !queue.list().into_iter().any(|s| goes_public(&s)) {
            return Ok(());
        }
        let mut list = pending?;
        let runs = queue.runs();
        for mut spec in queue.list().into_iter().filter(goes_public).filter(|s| !runs.waits(s)) {
            // another's box is asked for what boxes carry
            let images = commonty_ci_workflow::images::builtin();
            if let Some(image) = commonty_ci_workflow::images::candidates(&images, &spec.runs_on).last() {
                spec.image = Some(image.name.clone());
            }
            let Some(input) = public_input(&spec) else { continue };
            // gone private, or its commit no longer on a tip: not sent
            if !self.with_client_mut(|c| commonty_git::dispatch::sendable_from(c, &local, &spec.repo, &spec.commit, spec.pull.filter(|_| spec.fork)))? {
                eprintln!("public job {}: the repository is not public now, or the commit is gone; not sent", spec.job_name);
                queue.take(&spec.job)?;
                self.report_run(&spec, false, BTreeMap::new())?;
                continue;
            }
            let made = commonty_ci_client::public::Made::new(input, key.as_ref())?;
            let submission = commonty_control_worker::protocol::JobSubmission {
                id: made.job.clone(),
                service: commonty_control_worker::protocol::CI_SERVICE,
                manifest: made.manifest_digest(),
                architecture: Some(made.input.architecture()),
                capabilities: made.input.capabilities(),
                requirements: made.input.requirements.clone(),
                effect: made.input.effect,
                account: account.clone(),
                minutes: made.input.timeout_seconds.div_ceil(60),
                needs: vec![],
            };
            match control.call(&sign, &subject, "submit", serde_json::to_string(&submission).map_err(|e| e.to_string())?) {
                Ok(_) => {
                    list.push(PublicPending { spec: spec.clone(), made, submitted: at, sent: 0, placed: None });
                    self.save_public_pending(&list)?;
                    queue.take(&spec.job)?;
                }
                Err(e) if spec.once.is_some() && taken(&e) => queue.runs().leave(&spec, &queue)?,
                Err(e) => eprintln!("public job {}: not submitted: {e}", spec.job_name),
            }
        }
        let mut still = Vec::new();
        for mut p in list {
            match self.public_step(&control, &sign, &subject, key.as_ref(), &me, &mut p, at) {
                Ok(true) => {}
                Ok(false) if at.saturating_sub(p.submitted) < GIVE_UP_SECONDS => still.push(p),
                Ok(false) => {
                    eprintln!("public job {}: given up", p.spec.job_name);
                    self.report_run(&p.spec, false, BTreeMap::new())?;
                }
                Err(e) => {
                    eprintln!("public job {}: {e}", p.spec.job_name);
                    if at.saturating_sub(p.submitted) < GIVE_UP_SECONDS {
                        still.push(p);
                    }
                }
            }
        }
        self.save_public_pending(&still)
    }

    /// One public job moved on; true once it is done with
    #[allow(clippy::too_many_arguments)]
    fn public_step(
        &self,
        control: &Control,
        sign: &dyn Fn(&[u8]) -> [u8; 64],
        subject: &str,
        key: &dyn commonty_storage::keys::DeviceKey,
        me: &str,
        p: &mut PublicPending,
        at: u64,
    ) -> Result<bool, String> {
        use commonty_control_worker::protocol::JobAssignment;
        // checked again before anything more goes out: gone private since,
        // the job is cancelled and dropped
        let local = crate::gitlocal::local(self, &self.dir.join("git"), me);
        if !self.with_client_mut(|c| commonty_git::dispatch::sendable_from(c, &local, &p.spec.repo, &p.spec.commit, p.spec.pull.filter(|_| p.spec.fork)))? {
            let _ = control.call(sign, subject, "cancel", serde_json::to_string(&p.made.job).map_err(|e| e.to_string())?);
            eprintln!("public job {}: the repository is not public now; cancelled", p.spec.job_name);
            self.report_run(&p.spec, false, BTreeMap::new())?;
            return Ok(true);
        }
        let placed: serde_json::Value =
            serde_json::from_str(&control.call(sign, subject, "job-placed", serde_json::to_string(&p.made.job).map_err(|e| e.to_string())?)?)
                .map_err(|e| e.to_string())?;
        if placed["assignment"].is_null() {
            return Ok(false);
        }
        let assignment: JobAssignment = serde_json::from_value(placed["assignment"].clone()).map_err(|e| e.to_string())?;
        let box_key = placed["box_key"].as_str().ok_or("no box")?.to_string();
        let name = placed["name"].as_str().unwrap_or_default().to_string();
        // placed again elsewhere, or as a new attempt: send it again
        let same = p.placed.as_ref().is_some_and(|(a, k, _)| a == &assignment && *k == box_key);
        let report = placed["report"].clone();
        if same && report["state"] == "candidate" {
            let report: commonty_control_worker::jobs::JobReport = serde_json::from_value(report).map_err(|e| e.to_string())?;
            self.collect_public(control, sign, subject, key, p, &assignment, &report)?;
            return Ok(true);
        }
        if same && report["state"] == "failed" {
            eprintln!("public job {}: the box could not run it", p.spec.job_name);
            self.report_run(&p.spec, false, BTreeMap::new())?;
            return Ok(true);
        }
        if same && report["state"] == "failing" {
            self.failing_run(&p.spec)?;
            return Ok(false);
        }
        // stopped for another job's failure: the box is told, the job over
        if let Some(because) = self.run_queue()?.runs().to_stop(&p.spec) {
            let _ = control.call(sign, subject, "cancel", serde_json::to_string(&p.made.job).map_err(|e| e.to_string())?);
            self.halt(&p.spec, because.as_deref())?;
            return Ok(true);
        }
        if same && (report["state"] == "running" || at.saturating_sub(p.sent) < RESEND_SECONDS) {
            return Ok(false);
        }
        let transport: serde_json::Value = serde_json::from_str(placed["transport"].as_str().ok_or("the box has not published its CI key")?)
            .map_err(|e| e.to_string())?;
        let info: commonty_ci_client::transport::TransportInfo =
            serde_json::from_value(transport["info"].clone()).map_err(|e| e.to_string())?;
        let input = p.made.input_digest()?;
        let permit = |op: &str| -> Result<Envelope, String> {
            let ask = serde_json::json!({ "assignment": assignment.id, "execute": op == "start", "input": input, "scope": "" });
            control.call_envelope(sign, subject, op, ask.to_string())
        };
        let (prepare, start) = (permit("prepare")?, permit("start")?);
        let pins = commonty_ci_client::start::Pins {
            fleet: control.fleet.clone(),
            controller: control.key.clone(),
            controller_epoch: control.epoch,
            target: box_key.clone(),
        };
        let deliveries = p.made.deliveries(&assignment, &prepare, &start, key, &info, &pins, now())?;
        // into this account's own space on the placed box, found by its name
        let (delivery, space) = self.with_client(|c| {
            let place = c.cat.boxes.iter().find(|b| b.name == name).map(|b| b.place).ok_or_else(|| format!("no box named {name} in storage"))?;
            let store = c.store(place).ok_or("that box is not reachable")?;
            Ok((commonty_ci_client::objects::put(&[store.as_ref()], &deliveries)?, hex::encode(c.owner())))
        })?;
        // the run's check assignment, for the box to sign its check with
        let check = commonty_git::dispatch::assignment(&p.spec, me, &box_key, at).sign_with(key.public(), sign)?;
        let notice = commonty_control_worker::jobs::PublicNotice {
            job: p.made.job.clone(),
            box_key: box_key.clone(),
            space,
            delivery,
            repo: p.spec.repo.clone(),
            commit: p.spec.commit.clone(),
            assignment: serde_json::json!({ "assignment": check, "event": p.spec.event }).to_string(),
            source: p.spec.source.as_ref().map(|(space, repo)| commonty_control_worker::jobs::Source { space: space.clone(), repo: repo.clone() }),
            sent: 0,
        };
        control.call(sign, subject, "job-public", serde_json::to_string(&notice).map_err(|e| e.to_string())?)?;
        p.sent = at;
        p.placed = Some((assignment, box_key, name));
        Ok(false)
    }

    /// The box's results: read from this account's space on the box, opened,
    /// stored as the repository's run, the box's check kept, and the attempt
    /// approved so the controller charges its minutes
    #[allow(clippy::too_many_arguments)]
    fn collect_public(
        &self,
        control: &Control,
        sign: &dyn Fn(&[u8]) -> [u8; 64],
        subject: &str,
        key: &dyn commonty_storage::keys::DeviceKey,
        p: &PublicPending,
        assignment: &commonty_control_worker::protocol::JobAssignment,
        report: &commonty_control_worker::jobs::JobReport,
    ) -> Result<(), String> {
        let name = p.placed.as_ref().map(|(_, _, n)| n.clone()).unwrap_or_default();
        let get = |what: &str| -> Result<Option<Vec<u8>>, String> {
            let Some(o) = report.outputs.iter().find(|o| o.name == what) else { return Ok(None) };
            self.with_client(|c| {
                let place = c.cat.boxes.iter().find(|b| b.name == name).map(|b| b.place).ok_or("the box is not in storage")?;
                let store = c.store(place).ok_or("that box is not reachable")?;
                commonty_ci_client::objects::get(store.as_ref(), &o.object).map(Some)
            })
        };
        let result = get("result")?.ok_or("no result")?;
        let (output, log, artifacts) = commonty_ci_client::private::open_results(
            &p.made.kept(assignment), &result, &get("log")?.ok_or("no log")?, &get("artifacts")?.ok_or("no artifacts")?,
        )?;
        let name = p.spec.name.as_deref().unwrap_or(&p.spec.job_name);
        self.store_run(&p.spec.repo, &p.made.job, &p.spec.commit, &p.spec.workflow, name, p.submitted, &output, &log, &artifacts)?;
        if let Some(bytes) = get("check")? {
            self.keep_check(&p.spec.repo, &assignment_runner(p), &bytes)?;
        }
        let mut attempt = commonty_control_worker::protocol::AttemptResult {
            job: output.job.clone(),
            assignment: output.assignment,
            attempt: output.attempt,
            generation: output.generation,
            result: commonty_ci_client::digest(&result),
            artifacts: output.artifacts.clone(),
            verification: vec![],
            effect_outcome: commonty_control_worker::protocol::EffectOutcome::Unknown,
        };
        commonty_ci_client::approve_candidate(&mut attempt, key)?;
        let approval = commonty_control_worker::engine::Approval { result: attempt };
        control.call(sign, subject, "approve", serde_json::to_string(&approval).map_err(|e| e.to_string())?)?;
        let passed = output.verdict == commonty_ci_client::Verdict::Verified;
        self.keep_artifacts(&p.spec, &artifacts)?;
        self.report_run(&p.spec, passed, commonty_git::runs::report_of(&artifacts).outputs)
    }
}

fn assignment_runner(p: &PublicPending) -> String {
    p.placed.as_ref().map(|(_, k, _)| k.clone()).unwrap_or_default()
}

static CI_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CI_LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// How often the public CI sender runs, at least this far apart
const CI_EVERY: u64 = 30;
/// how often the CI sender reads pull requests and the account's minutes,
/// at most (each sync otherwise)
const SCAN_EVERY: u64 = 30 * 60;
/// when it last did
static SCANNED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether the public CI sender is due: none running, the last a while ago;
/// true takes the turn
pub fn ci_due(now: u64) -> bool {
    use std::sync::atomic::Ordering;
    if now.saturating_sub(CI_LAST.load(Ordering::SeqCst)) < CI_EVERY {
        return false;
    }
    if CI_BUSY.swap(true, Ordering::SeqCst) {
        return false;
    }
    CI_LAST.store(now, Ordering::SeqCst);
    true
}

pub fn ci_done() {
    CI_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod sender_tests {
    use super::*;

    fn spec(runs_on: &[&str]) -> commonty_git::dispatch::JobSpec {
        let runs_on: Vec<String> = runs_on.iter().map(|l| l.to_string()).collect();
        let images = commonty_ci_workflow::images::builtin();
        let image = commonty_ci_workflow::images::pick(&images, &runs_on).map(|i| i.name.clone());
        serde_json::from_value(serde_json::json!({
            "job": "a".repeat(64), "repo": "tool", "public": true, "commit": "b".repeat(40),
            "workflow": ".commonty/workflows/ci.yml", "workflow_digest": "c".repeat(64), "workflow_name": "CI",
            "job_name": "test", "needs": [], "runs_on": runs_on, "image": image, "environment": null, "oidc": false,
            "audiences": [], "event": "push", "branch": "main", "runs": "any-box", "secrets": "none",
            "context": commonty_ci_workflow::context::Context::default(), "run_id": 1, "queued": 1,
        }))
        .unwrap()
    }

    #[test]
    fn a_public_linux_job_goes_to_any_box_and_the_rest_home() {
        let linux = spec(&["ubuntu-24.04"]);
        assert!(goes_public(&linux) && !goes_home(&linux));
        // the default branch's push writes the cache; a pull request only
        // reads it, a fork and a tag neither
        let mut on = spec(&["ubuntu-24.04"]);
        on.event = "push".into();
        on.context.github = serde_json::json!({ "ref": "refs/heads/main", "event": { "repository": { "default_branch": "main" } } });
        assert_eq!(cache_of(&on).map(|c| c.write), Some(true));
        on.event = "pull_request".into();
        assert_eq!(cache_of(&on).map(|c| c.write), Some(false));
        on.event = "push".into();
        on.context.github["ref"] = "refs/heads/topic".into();
        assert_eq!(cache_of(&on).map(|c| c.write), Some(false));
        on.context.github["ref"] = "refs/tags/v1".into();
        assert_eq!(cache_of(&on), None);
        on.context.github["ref"] = "refs/heads/main".into();
        on.fork = true;
        assert_eq!(cache_of(&on), None);
        // a job that reads a secret never goes to another's box
        let mut secret = spec(&["ubuntu-24.04"]);
        secret.secrets = "broker".into();
        assert!(!goes_public(&secret) && goes_home(&secret));
        // nor does one that runs virtual machines
        let mut vm = spec(&["ubuntu-24.04"]);
        vm.kvm = true;
        assert!(!goes_public(&vm) && goes_home(&vm));
        let windows = spec(&["windows-latest"]);
        assert!(!goes_public(&windows) && goes_home(&windows));
        // one that names an environment is never a public box's: it goes home,
        // where the environment's rules are asked
        let mut deploy = spec(&["ubuntu-24.04"]);
        deploy.environment = Some("production".into());
        assert!(!goes_public(&deploy) && goes_home(&deploy));
        for hold in ["wait", "oidc", "macos"] {
            let mut s = spec(if hold == "macos" { &["no-such-label"] } else { &["ubuntu-24.04"] });
            s.runs = "owner-hardware".into();
            match hold {
                "wait" => s.runs = "wait".into(),
                "oidc" => s.oidc = true,
                _ => {}
            }
            assert!(!goes_public(&s) && !goes_home(&s), "{hold}");
        }
    }

    #[test]
    fn size_and_time_come_from_the_workflow_within_the_boxs_limits() {
        let mut s = spec(&["ubuntu-24.04", "cpu-8"]);
        let public = public_input(&s).unwrap();
        assert_eq!((public.requirements.cpu_millis, public.requirements.memory_bytes), (8000, 7 << 30));
        assert_eq!(public.timeout_seconds, PUBLIC_SECONDS);
        s.timeout_minutes = Some(45);
        assert_eq!(public_input(&s).unwrap().timeout_seconds, 45 * 60);
        s.timeout_minutes = Some(u64::MAX);
        assert_eq!(public_input(&s).unwrap().timeout_seconds, PUBLIC_MOST_SECONDS);

        let images = commonty_ci_workflow::images::builtin();
        let offer = |limits: Option<Size>, ready: &str| Offer {
            info: serde_json::from_value(serde_json::json!({
                "fleet": "", "box_key": "", "box_epoch": 1, "release": "", "encryption_key": "", "protocol": 1, "signature": "",
            }))
            .unwrap(),
            named: [(ready.to_string(), "d".repeat(64))].into(),
            most: limits,
            capacity: None,
        };
        let image = |n: &str| images.iter().find(|i| i.name == n).unwrap();
        let limits = Size { cpu_millis: 6000, memory_bytes: 12 << 30, scratch_bytes: 100 << 30 };
        let sized = for_box(public.clone(), image("ubuntu-full"), &s.runs_on, &offer(Some(limits), "ubuntu-full"), "k").unwrap();
        assert_eq!((sized.requirements.cpu_millis, sized.requirements.memory_bytes), (6000, 12 << 30));
        // a box that says no limits is asked for little
        let old = for_box(public.clone(), image("ubuntu-full"), &[], &offer(None, "ubuntu-full"), "k").unwrap();
        assert_eq!(old.requirements.cpu_millis, 1000);
        assert!(for_box(public.clone(), image("ubuntu-full"), &[], &offer(None, "nixos"), "k").is_err());
        let windows = for_box(public, image("windows-lean"), &[], &offer(Some(limits), "windows-lean"), "k").unwrap();
        assert_eq!(windows.target.os, commonty_ci_client::Os::Windows);
        assert_eq!(windows.requirements.named[0].grant.as_ref(), Some(&windows.target.entitlements[0]));
    }
}
