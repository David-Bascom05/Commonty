// Recovery contacts at the users Worker (docs/design/recovery-contacts.md): a
// person's steps, their contact's, and the Worker's part of a space's key
use crate::users::{Speaker, Users};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::contact_parts::{put_bytes, take_bytes, Putting};
use commonty_accounts_worker::recovery_contacts::{proof_bytes, Change, Entry, Proof};
use commonty_accounts_worker::service::State;
use commonty_accounts_worker::wire::{accept_contact_bytes, signed_bytes, Act, Signed};
use serde_json::{json, Value};

/// Who a contact is, beside the key they act with: shown to the Worker and the
/// boxes, and written to no log.
pub struct Who<'a> {
    /// the contact's own account, and the salt the person gave them
    pub account: Key,
    pub salt: Key,
    /// a device of that account
    pub device: &'a dyn Speaker,
}

/// What the Worker made of a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    Took,
    /// it has another of this number, from another device
    Newer(u64),
}

impl Who<'_> {
    pub fn proof(&self, fleet: &Key, person: &Key, message: &[u8]) -> Proof {
        let m = proof_bytes(fleet, person, &self.account, message);
        Proof { account: self.account, salt: self.salt, by: self.device.public(), signature: self.device.sign(&m) }
    }
}

impl Users {
    /// Whether the fleet takes recovery contacts at all.
    pub fn contacts_open(&self) -> Result<bool, String> {
        Ok(self.info()?["contacts"].as_bool().unwrap_or(false))
    }

    fn contact_step(&self, st: &State, account: &Key, by: &Key, change: Change) -> Act {
        let seq = st.contact(account).revision.saturating_add(1);
        Act::Contact(Entry { account: *account, by: *by, seq, change, at: 0 })
    }

    /// One of the person's own steps, signed: a stopping one goes to each of
    /// their boxes as well, as it is.
    pub fn sign_contact(&self, st: &State, account: &Key, by: &dyn Speaker, change: Change) -> Result<Signed, String> {
        if change.by_contact() {
            return Err("that is the contact's to do".into());
        }
        Ok(self.signed(&self.contact_step(st, account, &by.public(), change), by))
    }

    pub fn send_contact(&self, step: Signed) -> Result<(), String> {
        self.submit(vec![step], json!({})).map(|_| ())
    }

    // a step of the contact's, with who they are shown beside it
    fn as_contact(&self, person: &Key, act: &Act, by: &dyn Speaker, who: &Who, proof: Option<String>) -> Result<(), String> {
        let mut s = self.signed(act, by);
        s.proof = proof;
        let shown = who.proof(&self.owner(), person, &signed_bytes(&self.owner(), act, &by.public()));
        self.submit(vec![s], json!({ "contact": shown })).map(|_| ())
    }

    /// The contact answers the invitation: with the one-off key it held, for a
    /// key of their own and the one their part is sealed to.
    pub fn accept_contact(&self, person: &Key, invited: &dyn Speaker, own: &dyn Speaker, seal: &Key, who: &Who) -> Result<(), String> {
        let st = self.state()?;
        let key = own.public();
        let act = self.contact_step(&st, person, &invited.public(), Change::Accept { key, seal: *seal });
        let Act::Contact(e) = &act else { return Err("not a contact's step".into()) };
        let proof = hex::encode(own.sign(&accept_contact_bytes(&self.owner(), person, &invited.public(), &key, seal, e.seq)));
        self.as_contact(person, &act, invited, who, Some(proof))
    }

    /// The contact asks (`Ask`), or opens once the wait is over (`Take`).
    pub fn contact_act(&self, person: &Key, own: &dyn Speaker, who: &Who, change: Change) -> Result<(), String> {
        if !matches!(change, Change::Ask | Change::Take) {
            return Err("not the contact's to do".into());
        }
        let act = self.contact_step(&self.state()?, person, &own.public(), change);
        self.as_contact(person, &act, own, who, None)
    }

    /// The Worker's time, which its waits go by.
    pub fn worker_time(&self) -> Result<u64, String> {
        self.info()?["now"].as_u64().ok_or_else(|| "users service omitted its time".into())
    }

    /// The Worker's part of an app's key, put by the person's device; none:
    /// the app is out.
    pub fn put_contact_part(&self, account: &Key, by: &dyn Speaker, app: &str, naming: u64, number: u64, part: Option<&Key>) -> Result<Put, String> {
        let at = self.worker_time()?;
        let p = Putting { account: *account, app, naming, number, part: part.copied(), at };
        let signature = by.sign(&put_bytes(&self.owner(), &by.public(), &p));
        let body = json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "app": app, "naming": naming,
            "number": number, "part": part.map(hex::encode), "at": at, "signature": hex::encode(signature) });
        let r = self.send("POST", "/v1/contacts/part", body.to_string().as_bytes())?;
        if r.status == 409 {
            if let Some(n) = serde_json::from_slice::<Value>(&r.body).ok().and_then(|v| v["number"].as_u64()) {
                return Ok(Put::Newer(n));
            }
        }
        crate::users::answer(r).map(|_| Put::Took)
    }

    /// The Worker's part, taken by the contact while it is open: the key's
    /// number and the part. None: nothing of this app.
    pub fn take_contact_part(&self, person: &Key, own: &dyn Speaker, who: &Who, app: &str, naming: u64) -> Result<Option<(u64, Key)>, String> {
        let at = self.worker_time()?;
        let msg = take_bytes(&self.owner(), person, app, naming, at);
        let body = json!({ "account": hex::encode(person), "app": app, "naming": naming, "at": at,
            "signature": hex::encode(own.sign(&msg)), "proof": who.proof(&self.owner(), person, &msg) });
        let r = self.send("POST", "/v1/contacts/part/take", body.to_string().as_bytes())?;
        if r.status == 404 {
            return Ok(None);
        }
        let v = crate::users::answer(r)?;
        let mut part = [0u8; 32];
        hex::decode_to_slice(v["part"].as_str().unwrap_or_default(), &mut part).map_err(|_| "an odd answer")?;
        Ok(Some((v["number"].as_u64().ok_or("an odd answer")?, part)))
    }
}
