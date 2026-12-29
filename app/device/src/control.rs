//! The control Worker from the app (docs/design/control-plane.md, Joining
//! codes; accounts.md, Ownership and moderation): adding a box by the code
//! its screen shows, the owner's own view of it, and an admin's published
//! key and list of joined boxes. Every request is signed by this device, or
//! by the key this device made for one box; every answer is checked against
//! the controller's key from fleet.json.
use crate::away;
use crate::box_keys::{BoxKeys, Step};
use crate::device::{now, Device};
use crate::signin::{Speak, fleet};
use commonty_accounts::ownership;
use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    fleet::{order_scope, AdminOrder, Claim},
    wire::Envelope,
};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use zeroize::Zeroizing;

/// The controller as fleet.json names it
pub struct Control {
    endpoint: String,
    pub fleet: String,
    pub key: String,
    pub epoch: u64,
}

impl Control {
    pub fn from_fleet() -> Result<Control, String> {
        let f = fleet();
        let text = |k: &str| f[k].as_str().map(str::to_string).ok_or(format!("fleet.json names no {k}"));
        Ok(Control {
            // refused in a test (signin.rs): no request is made without one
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
            .map_err(|e| away::asking("the control service did not answer", &e))?;
        let status = r.status().as_u16();
        let body = r.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| away::asking("the control service's answer", &e))?;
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

/// The Worker's refusal, as words a person reads
fn refusal(body: &str) -> String {
    let t = body.trim();
    if t.is_empty() || t.len() > 300 || t.contains('<') {
        "the control service refused it".into()
    } else {
        t.trim_start_matches("Error: ").to_string()
    }
}

/// A box of this account: its key, and the key made for it when it was added,
/// which every device of the account has (box_keys.rs)
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Added {
    pub box_key: String,
    pub seed: String,
    pub(crate) added: u64,
    /// added from one of this device's sticks without its key known in
    /// advance: shown until the member keeps or removes it
    #[serde(default)]
    from_stick: bool,
}

impl Added {
    /// What is known without the control service, or when it has none of it
    fn without(&self, lifecycle: &str) -> JoinedBox {
        JoinedBox {
            key: self.box_key.clone(), added: self.added, lifecycle: lifecycle.into(), seen: 0, release: 0, placed: 0, on_battery: false, battery_percent: None, notice: None,
        }
    }
}

/// What Settings shows of a box of this account
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedBox {
    pub key: String,
    pub added: u64,
    /// active, paused, retired, removed; "unknown" when the service is away,
    /// "gone" when it says it has no such box of this account
    pub lifecycle: String,
    /// when the box last reported, seconds since 1970; 0 not yet
    pub seen: u64,
    pub release: u64,
    pub placed: u64,
    /// it has a battery and no mains, and what the battery had left
    pub on_battery: bool,
    pub battery_percent: Option<u8>,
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

/// the claim tickets this device signed for install sticks
const TICKETS: &str = "control-tickets";

/// The controller's words for a key that is not the box's owner's, after its
/// reason code where it gives one
const NOT_YOURS: &str = "no such box of yours";

fn lifecycle(v: &serde_json::Value) -> String {
    v.as_str().unwrap_or("unknown").to_ascii_lowercase()
}

fn seed_signer(seed: &[u8; 32]) -> (SigningKey, String) {
    let k = SigningKey::from_bytes(seed);
    let public = hex::encode(k.verifying_key().to_bytes());
    (k, public)
}

impl Device {
    pub fn device_signer(&self) -> Result<(std::sync::Arc<dyn commonty_storage::keys::DeviceKey>, String), String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let public = hex::encode(key.public());
        Ok((key, public))
    }

    /// An owner request for box `a`. When more than one key was made for the
    /// box, the one the controller names as the owner's stands: a request it
    /// refuses for the key, before it does anything, is made with the next
    pub fn owner_call(&self, control: &Control, a: &Added, op: &str, body: String) -> Result<String, String> {
        let (keys, _) = self.box_keys()?;
        let mut tried = keys.keys_of(&a.box_key);
        if tried.is_empty() {
            return Err("not a box of this account".into());
        }
        let stands = self.known_keys().stands.get(&a.box_key).cloned();
        tried.sort_by_key(|(public, _)| Some(public) != stands.as_ref());
        let mut refused = String::new();
        for (public, a) in &tried {
            match self.owner_call_with(control, a, op, body.clone()) {
                Err(e) if e.ends_with(NOT_YOURS) => refused = e,
                Err(e) => return Err(e),
                Ok(v) => {
                    self.known_keys().stands.insert(a.box_key.clone(), public.clone());
                    return Ok(v);
                }
            }
        }
        Err(refused)
    }

    /// Signed with the key made for the box, with a proof from this device
    /// that the account owning it still stands
    /// (core/control/worker/src/owner.rs), bound to this one request
    fn owner_call_with(&self, control: &Control, a: &Added, op: &str, body: String) -> Result<String, String> {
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

    /// The account's boxes, whichever of its devices added them
    pub fn added(&self) -> Result<Vec<Added>, String> {
        Ok(self.box_keys()?.0.list())
    }

    /// The public half of a key made for the box: one the account has for it
    /// already, so a claim whose answer was lost is made again with the same,
    /// or a new one, kept before the claim. Never one taken off the list: the
    /// box added again is on it
    fn key_for(&self, box_key: &str, from_stick: bool) -> Result<String, String> {
        if let Some(public) = self.box_keys()?.0.to_claim_with(box_key) {
            return Ok(public);
        }
        self.new_key_for(box_key, from_stick).map(|(public, _)| public)
    }

    fn new_key_for(&self, box_key: &str, from_stick: bool) -> Result<(String, Added), String> {
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(seed.as_mut()).map_err(|e| e.to_string())?;
        let a = Added { box_key: box_key.into(), seed: hex::encode(*seed), added: now(), from_stick };
        self.add_own_box(&a)?;
        Ok((seed_signer(&seed).1, a))
    }

    /// A box onto this account by the code its screen shows: the box's key
    /// from the code, an ownership record sealed to every current admin
    /// (checked here against the names log, not taken on the Worker's word),
    /// and a key made for this box, kept with the account's others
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
        let (owner_key, a) = self.new_key_for(&found.box_key, false)?;
        let to_box = Some(self.to_box(&record, me.as_ref())?);
        let claim = Claim { code, box_key: found.box_key.clone(), owner_key, record, sealed, to_box };
        control.call(&sign, &subject, "pair-claim", serde_json::to_string(&claim).map_err(|e| e.to_string())?)?;
        self.joined_box(&control, &a)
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
            if !self.publish_admin_key()? {
                return Err("the key for box records goes onto a box first".into());
            }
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
            let owner_key = self.key_for(&box_hex, false)?;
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
            // a box whose key nobody saw before is shown with a notice
            let owner_key = self.key_for(&w.box_key, !w.bound)?;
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
            on_battery: v["on_battery"].as_bool().unwrap_or(false),
            battery_percent: v["battery_percent"].as_u64().and_then(|p| u8::try_from(p).ok()),
            notice: a.from_stick.then(|| format!("Joined from your stick: box {}… (its key). Retire it if it is not yours.", &a.box_key[..16])),
        })
    }

    /// After unlocking: each box this device added before boxes got their
    /// own copy of whose they are (`to_box`) gets one now. The record is
    /// signed again as at joining (same device, same log position: Ed25519
    /// signs alike), so its digest is the one the controller keeps; any
    /// other is refused there. Returns the boxes sealed to
    pub fn seal_to_old_boxes(&self) -> Result<Vec<String>, String> {
        let own = self.own_boxes()?;
        let mut added = self.added()?;
        added.retain(|a| own.iter().any(|o| o.box_key == a.box_key));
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

    /// The account's boxes, each as the controller has it now. One that is
    /// retired there is done with, whichever way that was heard of
    pub fn joined_boxes(&self) -> Result<Vec<JoinedBox>, String> {
        let control = Control::from_fleet()?;
        let (keys, _) = self.box_keys()?;
        // one taken off the list shows again only when the controller says it
        // is the account's after all
        let mut list: Vec<JoinedBox> = keys.list().iter().filter_map(|a| match self.joined_box(&control, a) {
            Ok(b) => Some(b),
            Err(_) if keys.is_off(&a.box_key) => None,
            Err(e) => Some(a.without(if e.ends_with(NOT_YOURS) { "gone" } else { "unknown" })),
        }).collect();
        for b in list.extract_if(.., |b| b.lifecycle == "retired") {
            self.done_with(&b.key)?;
        }
        Ok(list)
    }

    // a retired box's keys, gone on every device
    fn done_with(&self, box_key: &str) -> Result<(), String> {
        self.change_box_keys(|keys, _| {
            keys.keys_of(box_key).iter().for_each(|(public, _)| keys.drop_key(public));
            Ok(())
        })
    }

    /// Pause, resume or retire a box of this account. A retired one is done
    /// with, on every device: its keys go for good
    pub fn change_box(&self, box_key: &str, change: &str) -> Result<JoinedBox, String> {
        if !matches!(change, "pause" | "resume" | "retire" | "takeOff") {
            return Err("pause, resume, retire or takeOff".into());
        }
        let control = Control::from_fleet()?;
        let a = self.added()?.into_iter().find(|a| a.box_key == box_key).ok_or("not a box of this account")?;
        // off the list: only one the controller says now is not the account's
        if change == "takeOff" {
            return match self.joined_box(&control, &a) {
                Ok(_) => Err("this box is yours: retire it instead".into()),
                Err(e) if e.ends_with(NOT_YOURS) => {
                    self.change_box_keys(|keys, _| {
                        keys.take_off(box_key);
                        Ok(())
                    })?;
                    Ok(a.without("gone"))
                }
                Err(e) => Err(e),
            };
        }
        self.owner_call(&control, &a, "box-owner",
            serde_json::json!({ "box_key": box_key, "change": change }).to_string())?;
        let after = self.joined_box(&control, &a)?;
        if after.lifecycle == "retired" {
            self.done_with(box_key)?;
        }
        Ok(after)
    }

    fn admin_only(&self) -> Result<([u8; 32], commonty_accounts_worker::service::State), String> {
        let account = self.account_key()?;
        let st = self.fresh_state()?;
        if !st.current_admin(&account) {
            return Err("only admins do this".into());
        }
        Ok((account, st))
    }

    /// The admin asks for the account's key for box records to be published:
    /// members' apps seal each new box's record to it. False while it still
    /// has to reach a box; the next sync's look publishes it then
    pub fn publish_admin_key(&self) -> Result<bool, String> {
        let (account, _) = self.admin_only()?;
        let v = self.admin_order("boxes", vec![], BTreeMap::new())?;
        if let Some((held, _)) = held_key(&v, &account) {
            self.change_box_keys(|keys, _| {
                if !keys.secrets().contains_key(&held) {
                    keys.replace(&held);
                }
                Ok(())
            })?;
        }
        Ok(matches!(self.settle_admin_key(&account, &v, true)?, AdminKey::Published { .. }))
    }

    /// The account's key at the controller made to be the one it should be
    /// (box-keys.md, points 9 to 12). `asked`: the person wants one, so the
    /// first is made
    fn settle_admin_key(&self, account: &[u8; 32], v: &serde_json::Value, asked: bool) -> Result<AdminKey, String> {
        let held = held_key(v, account);
        let held = held.as_ref().map(|(k, at)| (k.as_str(), *at));
        // a sync at once only for what is new: the look after a sync that did
        // not reach a box waits for the loop's next, and asks for none itself
        let mut new = asked;
        loop {
            let (keys, generation) = self.box_keys()?;
            let mut landed = self.known_keys().landed.clone();
            // with no box at all there is only the device to keep it on
            if self.with_client(|c| Ok(c.places().is_empty()))? {
                landed.extend(keys.secrets().keys().cloned());
            }
            match keys.step(held, generation, &landed, now()) {
                Step::Nothing => return Ok(AdminKey::Published { now: false }),
                Step::Make if held.is_none() && keys.secrets().is_empty() && !asked => return Ok(AdminKey::None),
                Step::Make => {
                    let mut s = Zeroizing::new([0u8; 32]);
                    getrandom::getrandom(s.as_mut()).map_err(|e| e.to_string())?;
                    self.change_box_keys(|keys, generation| Ok(keys.add_secret(&s, generation)))?;
                    new = true;
                }
                Step::Wait => {
                    if new {
                        self.sync_soon();
                    }
                    return Ok(AdminKey::Waits);
                }
                Step::Publish { public, at } => {
                    self.send_admin_key(account, &public, at)?;
                    return Ok(AdminKey::Published { now: true });
                }
                Step::Other => {
                    let (known, first) = held.map_or((false, false), |(k, _)| self.known_keys().an_older_apps(k));
                    if first {
                        self.sync_soon();
                    }
                    return Ok(AdminKey::Other { known });
                }
            }
        }
    }

    fn send_admin_key(&self, account: &[u8; 32], public: &str, at: u64) -> Result<(), String> {
        let control = Control::from_fleet()?;
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let public = commonty_accounts::users::hex32(public)?;
        let (me, subject) = self.device_signer()?;
        let k = ownership::sign_admin_key(&fleet, account, &Speak(me.as_ref()), &public, at);
        let sign = |m: &[u8]| me.sign(m);
        control.call(&sign, &subject, "admin-key", serde_json::to_string(&k).map_err(|e| e.to_string())?).map(|_| ())
    }

    /// After a sync, on a thread of its own and one at a time: the admin's
    /// key looked after when something it depends on changed. An account that
    /// holds no secret asks nothing
    pub(crate) fn admin_key_behind(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        let due = self.box_keys().is_ok_and(|(keys, generation)| {
            let known = self.known_keys();
            !keys.secrets().is_empty() && known.looked != Some(looked(&keys, generation, &known.landed))
        });
        if !due || self.admin_looking.swap(true, SeqCst) {
            return;
        }
        let d = self.clone();
        let begun = std::thread::Builder::new().name("admin key".into()).spawn(move || {
            struct Ends(Device);
            impl Drop for Ends {
                fn drop(&mut self) {
                    self.0.admin_looking.store(false, SeqCst);
                }
            }
            let d = Ends(d);
            if let Err(e) = d.0.admin_key_turn() {
                eprintln!("the key for box records: looked at again after the next sync: {e}");
            }
        });
        if begun.is_err() {
            self.admin_looking.store(false, SeqCst);
        }
    }

    pub(crate) fn admin_key_turn(&self) -> Result<(), String> {
        let account = self.account_key()?;
        if !self.fresh_state()?.current_admin(&account) {
            return self.change_box_keys(|keys, _| {
                let all: Vec<String> = keys.secrets().keys().cloned().collect();
                all.iter().for_each(|k| keys.drop_key(k));
                Ok(())
            });
        }
        if self.look_at_boxes()?.1 {
            self.tell_page("settings");
            // what waited for the key
            self.claim_pinned()?;
            self.complete_claims()?;
        }
        Ok(())
    }

    fn admin_order(&self, action: &str, remove: Vec<String>, reseal: BTreeMap<String, Vec<ownership::Sealed>>) -> Result<serde_json::Value, String> {
        let (account, _) = self.admin_only()?;
        let control = Control::from_fleet()?;
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let (me, subject) = self.device_signer()?;
        // one order at a time, each with a higher number than the last:
        // milliseconds, or the next when two fall in one. The look after a
        // sync and the page's own would else overtake each other
        static LAST: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis() as u64;
        *last = ms.max(*last + 1);
        let at = now();
        let mut command = commonty_accounts_worker::fleet::AdminCommand {
            fleet,
            account,
            by: me.public(),
            names_count: self.users()?.count(),
            sequence: *last,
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
        self.look_at_boxes().map(|(view, _)| view)
    }

    // and whether the account's key was published on the way
    fn look_at_boxes(&self) -> Result<(serde_json::Value, bool), String> {
        let (account, st) = self.admin_only()?;
        let control = Control::from_fleet()?;
        let fleet = commonty_accounts::users::hex32(&control.fleet)?;
        let mut v = self.admin_order("boxes", vec![], BTreeMap::new())?;
        let standing = self.settle_admin_key(&account, &v, false).unwrap_or_else(|e| {
            eprintln!("the key for box records not published yet: {e}");
            AdminKey::Waits
        });
        if standing == (AdminKey::Published { now: true }) {
            v = self.admin_order("boxes", vec![], BTreeMap::new())?;
        }
        let (keys, generation) = self.box_keys()?;
        let secrets = keys.secrets().values().map(|s| s.open()).collect::<Result<Vec<_>, _>>()?;
        let users = self.users()?;
        let mut judge = ownership::Judge::new(&users, &st, &fleet);
        let admins: Vec<String> = serde_json::from_value(v["admins"].clone()).unwrap_or_default();
        let published: Vec<ownership::AdminKey> = serde_json::from_value(v["admin_keys"].clone()).unwrap_or_default();
        // sealed only to keys the names log backs, and only when the
        // controller's list is exactly those
        let targets = ownership::seal_targets(&published, &admins, &st, &fleet);
        let mut reseal = BTreeMap::new();
        // the keys the records are sealed to, once those due are sealed again
        let mut sealed_to = BTreeSet::new();
        let mut out = Vec::new();
        for b in v["boxes"].as_array().into_iter().flatten() {
            let key = b["box"].as_str().unwrap_or_default().to_string();
            let sealed: Vec<ownership::Sealed> = serde_json::from_value(b["sealed"].clone()).unwrap_or_default();
            let copies: BTreeSet<String> = sealed.iter().map(|s| s.admin.clone()).collect();
            let mut opened = Err("publish your admin key to read whose boxes are whose".to_string());
            for s in &secrets {
                opened = ownership::open(&sealed, s);
                if opened.is_ok() {
                    break;
                }
            }
            let opened = opened
                .and_then(|r| {
                    let box_key = commonty_accounts::users::hex32(&key)?;
                    // where the controller took it, not where the log is today
                    let at = b["names_count"].as_u64().ok_or("the control service does not say when the box was added")?;
                    judge.owner(&r, &box_key, at).map(|account| (r, account))
                });
            let (owner, problem) = match &opened {
                Ok((_, account)) => (name_of(&st, account), None),
                Err(e) => (None, Some(e.clone())),
            };
            // only once the account's own key is the shared one: nothing is
            // sealed again to an older app's, or to one about to be replaced
            let due = b["reseal"].as_bool() == Some(true) && matches!(standing, AdminKey::Published { .. });
            let again = match (&opened, &targets) {
                (Ok((record, _)), Ok(to)) if due => ownership::seal(record, to).ok(),
                _ => None,
            };
            match again {
                Some(s) => {
                    reseal.insert(key.clone(), s);
                }
                None => sealed_to.extend(copies),
            }
            out.push(AdminBox { key, lifecycle: lifecycle(&b["lifecycle"]), owner, problem });
        }
        if let Err(e) = &targets {
            eprintln!("box records not re-sealed: {e}");
        }
        let mut sealed = true;
        if !reseal.is_empty() {
            if let Err(e) = self.admin_order("reseal", vec![], reseal) {
                eprintln!("re-sealing box records: {e}");
                sealed = false;
            }
        }
        // secrets no record is sealed to any more, once their successor stands
        let held = held_key(&v, &account).filter(|_| sealed && matches!(standing, AdminKey::Published { .. }));
        if let Some((held, _)) = held {
            let unused = keys.unused(&held, generation, &sealed_to);
            if !unused.is_empty() {
                self.change_box_keys(|keys, _| {
                    unused.iter().for_each(|k| keys.drop_key(k));
                    Ok(())
                })?;
            }
        }
        let (keys, generation) = self.box_keys()?;
        {
            let mut known = self.known_keys();
            let now_known = looked(&keys, generation, &known.landed);
            known.looked = (sealed && standing != AdminKey::Waits).then_some(now_known);
        }
        let view = serde_json::json!({
            "published": matches!(standing, AdminKey::Published { .. } | AdminKey::Other { known: false }),
            "publishing": standing == AdminKey::Waits,
            "olderApp": standing == (AdminKey::Other { known: true }),
            "boxes": out,
        });
        // kept for the next time Settings opens, which draws from it at once
        if let Ok(account) = self.account_key() {
            if let Ok(b) = serde_json::to_vec(&serde_json::json!({ "account": hex::encode(account), "view": view })) {
                let _ = commonty_storage::boxes::atomic_write(&self.dir, ADMIN_BOXES, &b, None);
            }
        }
        Ok((view, standing == (AdminKey::Published { now: true })))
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

/// How the account's key for box records stands at the controller
#[derive(Debug, PartialEq)]
enum AdminKey {
    /// none, and nobody asked for one
    None,
    /// the shared one is held there; `now`: published just now
    Published { now: bool },
    /// to be published once it is on a box
    Waits,
    /// one that is not in the account's file. `known`: an older app's; until
    /// a whole sync says so, another device's still on its way
    Other { known: bool },
}

/// The account's own key as the controller answered it, and the time it was
/// signed for
fn held_key(v: &serde_json::Value, account: &[u8; 32]) -> Option<(String, u64)> {
    let published: Vec<ownership::AdminKey> = serde_json::from_value(v["admin_keys"].clone()).ok()?;
    let account = hex::encode(account);
    published.into_iter().find(|k| k.account == account).map(|k| (k.key, k.at))
}

fn looked(keys: &BoxKeys, generation: u64, landed: &BTreeSet<String>) -> crate::box_keys::Looked {
    let secrets = keys.generations();
    let landed = landed.iter().filter(|k| secrets.contains_key(*k)).cloned().collect();
    (generation, secrets, landed)
}

/// The fleet's boxes as last read, in the app's folder (admin_boxes_kept)
const ADMIN_BOXES: &str = "admin-boxes.json";

/// held while the list of private CI jobs (commonty-app-git's ci.rs) is read,
/// changed and written: a job sent while others are collected is not lost
pub static PENDING_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn name_of(st: &commonty_accounts_worker::service::State, account: &[u8; 32]) -> Option<String> {
    st.names.accounts.iter().find(|m| &m.key == account).map(|m| String::from_utf8_lossy(m.name.bytes()).into_owned())
}
