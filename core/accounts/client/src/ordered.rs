//! A member's key lists and public buckets, ordered by the users Worker
//! (commonty_accounts_limited::ordered). A device orders each next one; a
//! checker asks with a fresh nonce and takes only the names key's answer to
//! it.

use crate::users::hex32;
use crate::{Speaker, Users};
use commonty_accounts_limited::ordered::{self as rule, Order};
use serde_json::{json, Value};

type Key = [u8; 32];

fn head(said: &Value) -> Result<Option<Order>, String> {
    if said.is_null() {
        return Ok(None);
    }
    Ok(Some(Order {
        number: said["number"].as_u64().ok_or("an ordered list without a number")?,
        digest: hex32(said["digest"].as_str().ok_or("an ordered list without a digest")?)?,
        public: said["public"].as_bool().ok_or("an ordered list without its visibility")?,
    }))
}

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
        let order = head(&answer["head"])?;
        let at = answer["at"].as_u64().ok_or("the answer has no time")?;
        let mut signature = [0; 64];
        hex::decode_to_slice(answer["signature"].as_str().unwrap_or(""), &mut signature).map_err(|e| e.to_string())?;
        let signed = rule::view_bytes(&self.owner(), account, id, order.as_ref(), &nonce, at);
        if !rule::viewed(&names, &signed, &signature) {
            return Err("the answer is not the users service's".into());
        }
        Ok((order, at))
    }

    /// Many lists (account, id) in one question, in the order asked, with the
    /// Worker's time of the answer.
    pub fn read_lists(&self, lists: &[(Key, Key)]) -> Result<(Vec<Option<Order>>, u64), String> {
        let names = self.names_key.lock().unwrap_or_else(|e| e.into_inner()).ok_or("the fleet has no pinned users names key")?;
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let asked: Vec<[String; 2]> = lists.iter().map(|(a, i)| [hex::encode(a), hex::encode(i)]).collect();
        let body = json!({ "lists": asked, "nonce": hex::encode(nonce) });
        let answer = self.raw("POST", "/v1/ordered/read-many", body.to_string().as_bytes())?;
        let heads = answer["heads"].as_array().filter(|h| h.len() == lists.len()).ok_or("the answer is not to what was asked")?;
        let orders = heads.iter().map(head).collect::<Result<Vec<_>, _>>()?;
        let at = answer["at"].as_u64().ok_or("the answer has no time")?;
        let mut signature = [0; 64];
        hex::decode_to_slice(answer["signature"].as_str().unwrap_or(""), &mut signature).map_err(|e| e.to_string())?;
        let views: Vec<rule::View> = lists.iter().zip(&orders).map(|((a, i), o)| (*a, *i, *o)).collect();
        if !rule::viewed(&names, &rule::views_bytes(&self.owner(), &views, &nonce, at), &signature) {
            return Err("the answer is not the users service's".into());
        }
        Ok((orders, at))
    }
}
