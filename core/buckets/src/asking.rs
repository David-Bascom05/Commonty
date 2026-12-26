//! A key that asks first (docs/design/limited-keys.md, Asking): a step that
//! needs the person's yes waits in the queue of `commonty_accounts_limited`
//! while the program is told to try again. A yes lets that key do that kind of
//! step in that bucket for ten minutes. Silence is no, and none of it is kept
//! past the server.

use commonty_accounts_limited::asks::Queue;
use std::collections::BTreeMap;

/// How long a yes holds.
pub const YES_LASTS: u64 = 600;

/// The key, the action and the thing: what one question is about.
type About = (String, &'static str, [u8; 32]);

/// A question the person has not answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: u64,
    pub key: String,
    pub what: String,
    pub ends: u64,
}

pub enum Held {
    /// Still up, or could not be put: what to tell the program.
    Waits(&'static str),
    Refused,
}

#[derive(Default)]
pub struct Asks {
    queue: Queue,
    put: BTreeMap<About, u64>,
    yes: BTreeMap<About, u64>,
}

const WAITS: &str = "Waiting for your answer in Commonty (Files, Buckets): run it again once allowed";

impl Asks {
    /// Whether the step may be taken now; if not, it is asked.
    pub fn step(&mut self, key: &str, action: &'static str, thing: [u8; 32], what: impl FnOnce() -> String, now: u64) -> Result<(), Held> {
        let about = (key.to_string(), action, thing);
        if self.yes.get(&about).is_some_and(|&until| now < until) {
            return Ok(());
        }
        if let Some(&id) = self.put.get(&about) {
            return match self.queue.take(key, id, now) {
                None => Err(Held::Waits(WAITS)),
                Some(yes) => {
                    self.put.remove(&about);
                    if !yes {
                        return Err(Held::Refused);
                    }
                    self.yes.insert(about, now + YES_LASTS);
                    Ok(())
                }
            };
        }
        let id = self.queue.post(key, &what(), now).map_err(Held::Waits)?;
        self.put.insert(about, id);
        Err(Held::Waits(WAITS))
    }

    pub fn waiting(&self, now: u64) -> Vec<Waiting> {
        self.queue.waiting(now).map(|(id, q)| Waiting { id, key: q.asker.clone(), what: q.what.clone(), ends: q.ends }).collect()
    }

    /// The person's answer; false if the question is gone.
    pub fn answer(&mut self, id: u64, yes: bool, now: u64) -> bool {
        self.queue.answer(id, yes, now)
    }

    /// Forgets the questions and the yeses `keeps` does not hold with: of a
    /// key, about a bucket.
    pub fn keep_only(&mut self, keeps: impl Fn(&str, &[u8; 32]) -> bool) {
        let queue = &mut self.queue;
        self.put.retain(|a, id| {
            let kept = keeps(&a.0, &a.2);
            if !kept {
                queue.close(*id);
            }
            kept
        });
        self.yes.retain(|a, _| keeps(&a.0, &a.2));
    }
}
