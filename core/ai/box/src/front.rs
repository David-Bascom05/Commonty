//! The box's front (docs/design/ai.md, Box inference service): what the
//! transport hands it after it has checked the token. The caller's class
//! comes from that check, never from the request; the request is rewritten
//! into the fixed shape (`shape`), queued by class (`queue`), and its body
//! is held only until it finishes, then dropped: the box keeps nothing.
use crate::queue::{Asked, Queue, Refused as QueueRefused, Start};
use crate::shape::{self, Refused as ShapeRefused};
use commonty_ai::allowance::Class;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// What a device sends: the random per-chat-per-day session id and the
/// request. Nothing else is read, least of all a class or a slot.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    session: String,
    request: Value,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    BadWire,
    Request(ShapeRefused),
    Queue(QueueRefused),
}

pub struct Front {
    pub queue: Queue,
    next: u64,
    bodies: BTreeMap<u64, Value>,
}

fn session_of(hex: &str) -> Option<[u8; 16]> {
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

impl Front {
    pub fn new(queue: Queue) -> Front {
        Front { queue, next: 0, bodies: BTreeMap::new() }
    }

    /// A request from a caller of `class` (as the token check found it)
    pub fn intake(&mut self, class: Class, wire: &[u8], now: u64, hour: u32) -> Result<u64, Refusal> {
        let w: Wire = serde_json::from_slice(wire).map_err(|_| Refusal::BadWire)?;
        let session = session_of(&w.session).ok_or(Refusal::BadWire)?;
        let body = shape::rewrite(&w.request).map_err(Refusal::Request)?;
        // a rough size for the abuse limits: four bytes to a token
        let context = (body["messages"].to_string().len() / 4) as u32;
        let output = body["max_tokens"].as_u64().map_or(self.queue.limits.output, |n| n.min(u64::from(u32::MAX)) as u32);
        let id = self.next + 1;
        self.queue.ask(Asked { id, class, session, context, output, images: 0 }, now, hour).map_err(Refusal::Queue)?;
        self.next = id;
        self.bodies.insert(id, body);
        Ok(id)
    }

    /// The next request to run, with the body to send llama-server and the
    /// slot it goes to (cleared first when another session used it)
    pub fn start(&mut self, hour: u32) -> Option<(Start, Value)> {
        let s = self.queue.next(hour)?;
        let mut body = self.bodies.get(&s.id)?.clone();
        // the slot is ours to name: the client never could
        body["id_slot"] = Value::from(s.slot);
        body["cache_prompt"] = Value::Bool(!s.clear);
        Some((s, body))
    }

    /// Done: the slot frees, the session is charged, and the body is gone
    pub fn finish(&mut self, id: u64, output: u32) {
        self.queue.done(id, output);
        self.bodies.remove(&id);
    }

    /// Bodies held now, which is what is waiting or running and nothing else
    pub fn held(&self) -> usize {
        self.bodies.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{Cap, Limits};
    use serde_json::json;

    fn front() -> Front {
        Front::new(Queue::new(2, Limits::default(), Cap::All))
    }
    const S1: &str = "00112233445566778899aabbccddeeff";

    fn wire(extra: Value) -> Vec<u8> {
        let mut r = json!({ "messages": [{ "role": "user", "content": "hi" }] });
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        json!({ "session": S1, "request": r }).to_string().into_bytes()
    }

    #[test]
    fn a_request_is_queued_and_started_into_a_slot_the_front_names() {
        let mut f = front();
        let id = f.intake(Class::Earned, &wire(json!({ "id_slot": 7, "cache_prompt": true })), 1, 12).unwrap();
        let (s, body) = f.start(12).unwrap();
        assert_eq!(s.id, id);
        assert_eq!(body["id_slot"], s.slot, "the client's slot never reaches the engine");
        assert_eq!(f.held(), 1);
    }

    #[test]
    fn a_client_cannot_claim_a_class_or_send_anything_but_the_two_fields() {
        let mut f = front();
        let w = json!({ "session": S1, "class": "owner", "request": { "messages": [{ "role": "user", "content": "x" }] } }).to_string();
        assert_eq!(f.intake(Class::Base, w.as_bytes(), 1, 12), Err(Refusal::BadWire));
        assert_eq!(f.intake(Class::Base, b"nope", 1, 12), Err(Refusal::BadWire));
        let short = json!({ "session": "abcd", "request": {} }).to_string();
        assert_eq!(f.intake(Class::Base, short.as_bytes(), 1, 12), Err(Refusal::BadWire));
        assert_eq!(f.held(), 0);
    }

    #[test]
    fn a_refused_request_leaves_nothing_behind() {
        let mut f = front();
        let big = wire(json!({ "max_tokens": 30000 }));
        assert_eq!(f.intake(Class::Earned, &big, 1, 12), Err(Refusal::Queue(QueueRefused::TooMuchOutput)));
        assert_eq!(f.intake(Class::Earned, &wire(json!({ "temperature": "hot" })), 1, 12), Err(Refusal::Request(ShapeRefused::BadNumber("temperature"))));
        assert_eq!(f.held(), 0);
        assert_eq!(f.queue.waiting(), 0);
    }

    #[test]
    fn finishing_drops_the_body_so_the_box_keeps_nothing() {
        let mut f = front();
        let id = f.intake(Class::Owner, &wire(json!({})), 1, 12).unwrap();
        let (s, _) = f.start(12).unwrap();
        assert_eq!(s.id, id);
        f.finish(id, 5);
        assert_eq!(f.held(), 0);
        assert!(f.start(12).is_none());
    }

    #[test]
    fn a_session_another_used_the_slot_of_gets_its_prompt_cache_off() {
        let mut f = Front::new(Queue::new(1, Limits::default(), Cap::All));
        let a = f.intake(Class::Owner, &wire(json!({})), 1, 12).unwrap();
        f.start(12).unwrap();
        f.finish(a, 1);
        let other = json!({ "session": "ffeeddccbbaa99887766554433221100", "request": { "messages": [{ "role": "user", "content": "y" }] } });
        f.intake(Class::Owner, other.to_string().as_bytes(), 2, 12).unwrap();
        let (s, body) = f.start(12).unwrap();
        assert!(s.clear);
        assert_eq!(body["cache_prompt"], false);
    }
}
