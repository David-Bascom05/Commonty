//! The control Worker from the app (docs/design/control-plane.md, Joining
//! codes; accounts.md, Ownership and moderation): adding a box by the code
//! its screen shows, the owner's own view of it, and an admin's published
//! key and list of joined boxes. Every request is signed by this device, or
//! by the key this device made for one box; every answer is checked against
//! the controller's key from fleet.json.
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
use std::collections::BTreeMap;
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
        self.asked(req).map_err(|e| e.said)
    }

    fn asked(&self, req: &ClientRequest) -> Result<Envelope, Unsent> {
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
            return Err(Unsent { said: refusal(&String::from_utf8_lossy(&body)), refused: (400..500).contains(&status) });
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
        self.call_told(signer, subject, op, payload).map_err(|e| e.said)
    }

    fn call_told(&self, signer: &dyn Fn(&[u8]) -> [u8; 64], subject: &str, op: &str, payload: &dyn Fn(&str) -> Result<String, String>) -> Result<String, Unsent> {
        // nothing was asked for before the last step
        let before = |said| Unsent { said, refused: true };
        let req = self.prepared(signer, subject, op, payload).map_err(before)?;
        Ok(self.asked(&req)?.payload)
    }

    fn prepared(&self, signer: &dyn Fn(&[u8]) -> [u8; 64], subject: &str, op: &str, payload: &dyn Fn(&str) -> Result<String, String>) -> Result<ClientRequest, String> {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
        let ask = self.signed(signer, subject, hex::encode(seed), "challenge", "null".into())?;
        let challenge: Challenge = serde_json::from_str(&self.post(&ask)?.payload).map_err(|e| e.to_string())?;
        let body = payload(&challenge.nonce)?;
        self.signed(signer, subject, challenge.nonce, op, body)
    }
}

/// Why something asked of the control service did not go through
pub struct Unsent {
    pub said: String,
    /// it was not done, for certain: refused, or never asked. False when the
    /// answer was lost, or the service failed on the way
    pub refused: bool,
}
impl From<String> for Unsent {
    fn from(said: String) -> Unsent {
        Unsent { said, refused: false }
    }
}
impl From<&str> for Unsent {
    fn from(said: &str) -> Unsent {
        said.to_string().into()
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

/// A box this device added: its key, and the key made for it, which only
/// this device holds (kept sealed to the device's own key)
#[derive(Clone, Serialize, Deserialize)]
pub struct Added {
    pub box_key: String,
    pub seed: String,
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
    pub fn device_signer(&self) -> Result<(std::sync::Arc<dyn commonty_storage::keys::DeviceKey>, String), String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let public = hex::encode(key.public());
        Ok((key, public))
    }

    /// An owner request for box `a`: signed with the key made for it, with
    /// a proof from this device that the account owning it still stands
    /// (core/control/worker/src/owner.rs), bound to this one request
    pub fn owner_call(&self, control: &Control, a: &Added, op: &str, body: String) -> Result<String, String> {
        self.owner_call_told(control, a, op, body).map_err(|e| e.said)
    }

    /// The same, and whether a failure is a clear no
    pub fn owner_call_told(&self, control: &Control, a: &Added, op: &str, body: String) -> Result<String, Unsent> {
        let seed: [u8; 32] = commonty_accounts::users::hex32(&a.seed)?;
        let (k, owner) = seed_signer(&seed);
        let sign = |m: &[u8]| Signer::sign(&k, m).to_bytes();
        let account = hex::encode(self.account_key()?);
        let (me, device) = self.device_signer()?;
        control.call_told(&sign, &owner, op, &|nonce| {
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

    pub fn added(&self) -> Result<Vec<Added>, String> {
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
            key: a.box_key.clone(), added: a.added, lifecycle: "unknown".into(), seen: 0, release: 0, placed: 0, on_battery: false, battery_percent: None, notice: None,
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
        let users = self.users()?;
        let mut judge = ownership::Judge::new(&users, &st, &fleet);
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
                    // where the controller took it, not where the log is today
                    let at = b["names_count"].as_u64().ok_or("the control service does not say when the box was added")?;
                    judge.owner(&r, &box_key, at).map(|account| (r, account))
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

/// held while the list of private CI jobs (commonty-app-git's ci.rs) is read,
/// changed and written: a job sent while others are collected is not lost
pub static PENDING_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn name_of(st: &commonty_accounts_worker::service::State, account: &[u8; 32]) -> Option<String> {
    st.names.accounts.iter().find(|m| &m.key == account).map(|m| String::from_utf8_lossy(m.name.bytes()).into_owned())
}

#[cfg(test)]
mod told_tests {
    use super::*;
    use std::io::{Read, Write};

    // a control service that hands out a challenge and answers what is asked
    // next with `answer`: a whole HTTP reply, or nothing at all
    fn service(challenge: bool, answer: &'static str) -> Control {
        let key = SigningKey::from_bytes(&[5; 32]);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let control = Control {
            endpoint: format!("http://{}", listener.local_addr().unwrap()),
            fleet: "66".repeat(32),
            key: hex::encode(key.verifying_key().to_bytes()),
            epoch: 1,
        };
        let fleet = control.fleet.clone();
        std::thread::spawn(move || {
            for first in [challenge, false] {
                let Ok((mut s, _)) = listener.accept() else { return };
                let (mut got, mut buf) = (Vec::new(), [0; 4096]);
                let req: ClientRequest = loop {
                    let n = s.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let body = got.windows(4).position(|w| w == b"\r\n\r\n").map(|at| &got[at + 4..]);
                    if let Some(req) = body.and_then(|b| serde_json::from_slice(b).ok()) {
                        break req;
                    }
                };
                if !first {
                    s.write_all(answer.as_bytes()).unwrap();
                    return;
                }
                let payload = serde_json::json!({ "subject": req.subject, "nonce": "ab", "expires": now() + 60 }).to_string();
                let reply = Envelope {
                    fleet: fleet.clone(), audience: req.subject, sender: 0, epoch: 1, sequence: 1, expires: now() + 60,
                    operation: "client-v2".into(), payload, signature: String::new(),
                };
                let reply = serde_json::to_string(&reply.sign(&key).unwrap()).unwrap();
                write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
            }
        });
        control
    }

    fn told(challenge: bool, answer: &'static str) -> (String, bool) {
        let me = SigningKey::from_bytes(&[7; 32]);
        let subject = hex::encode(me.verifying_key().to_bytes());
        let sign = |m: &[u8]| Signer::sign(&me, m).to_bytes();
        let e = service(challenge, answer).call_told(&sign, &subject, "job-send", &|_| Ok("{}".into())).err().unwrap();
        (e.said, e.refused)
    }

    #[test]
    fn a_refusal_is_told_from_a_lost_answer() {
        let taken = "HTTP/1.1 409 Conflict\r\nContent-Length: 9\r\nConnection: close\r\n\r\njob-taken";
        assert_eq!(told(true, taken), ("job-taken".into(), true));
        // the service fell over: it may have done it
        assert!(!told(true, "HTTP/1.1 500 Oops\r\nContent-Length: 4\r\nConnection: close\r\n\r\noops").1);
        // no answer, or one not signed by it
        assert!(!told(true, "").1);
        assert!(!told(true, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").1);
        // it never came to asking
        assert!(told(false, "").1);
    }
}
