//! A member's key lists and public buckets, ordered by the users Worker
//! (commonty_accounts_limited::ordered). A device orders each next one; a
//! checker asks with a fresh nonce and takes only the names key's answer to
//! it.

use crate::users::hex32;
use crate::{Speaker, Users};
use commonty_accounts_limited::ordered::{self as rule, Order};
use serde_json::{json, Value};

type Key = [u8; 32];

impl Users {
    /// Orders `next` as list `id`'s. An error if the Worker holds a list this
    /// one does not follow: read it, and order from there.
    pub fn order_list(&self, account: &Key, by: &dyn Speaker, id: &Key, next: &Order) -> Result<(), String> {
        let time = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        let signature = by.sign(&rule::order_bytes(&self.owner(), account, id, next, time));
        let body = json!({
            "account": hex::encode(account), "by": hex::encode(by.public()), "id": hex::encode(id),
            "number": next.number, "digest": hex::encode(next.digest), "public": next.public,
            "time": time, "signature": hex::encode(signature),
        });
        self.raw("POST", "/v1/ordered", body.to_string().as_bytes())?;
        Ok(())
    }

    /// List `id` as the Worker holds it now (None: never ordered), with the
    /// Worker's time of the answer.
    pub fn read_list(&self, account: &Key, id: &Key) -> Result<(Option<Order>, u64), String> {
        let names = self.names_key.lock().unwrap_or_else(|e| e.into_inner()).ok_or("the fleet has no pinned users names key")?;
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let body = json!({ "account": hex::encode(account), "id": hex::encode(id), "nonce": hex::encode(nonce) });
        let answer = self.raw("POST", "/v1/ordered/read", body.to_string().as_bytes())?;
        let order = match &answer["head"] {
            Value::Null => None,
            head => Some(Order {
                number: head["number"].as_u64().ok_or("an ordered list without a number")?,
                digest: hex32(head["digest"].as_str().ok_or("an ordered list without a digest")?)?,
                public: head["public"].as_bool().ok_or("an ordered list without its visibility")?,
            }),
        };
        let at = answer["at"].as_u64().ok_or("the answer has no time")?;
        let mut signature = [0; 64];
        hex::decode_to_slice(answer["signature"].as_str().unwrap_or(""), &mut signature).map_err(|e| e.to_string())?;
        let signed = rule::view_bytes(&self.owner(), account, id, order.as_ref(), &nonce, at);
        if !rule::viewed(&names, &signed, &signature) {
            return Err("the answer is not the users service's".into());
        }
        Ok((order, at))
    }
}
