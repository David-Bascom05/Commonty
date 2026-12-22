//! A service judging itself from the requests it is serving, and keeping the
//! errors it has with since when. Plain counts per kind of operation, in
//! memory: never who, which file or from where, and nothing written down

use crate::{Beat, Error, ErrorOf, Held, Kinds};

/// the window judged, in minutes
pub const WINDOW_MINUTES: u64 = 5;
/// fewer requests of a kind than this say nothing
pub const ENOUGH: u32 = 20;
/// percent failing for slow, and for not working
pub const SOME_FAILING: u32 = 10;
pub const FAILING: u32 = 50;
/// percent slow for slow
pub const SLOW: u32 = 25;

#[derive(Clone, Copy, Default)]
struct Minute {
    at: u64,
    total: u32,
    failed: u32,
    slow: u32,
}

/// One service's own book: the request counts and what is wrong now
pub struct Book<K: Kinds> {
    counts: Vec<[Minute; WINDOW_MINUTES as usize]>,
    held: Vec<Held<ErrorOf<K>>>,
    seq: u64,
}

impl<K: Kinds> Default for Book<K> {
    fn default() -> Self {
        Book { counts: vec![[Minute::default(); WINDOW_MINUTES as usize]; K::OPS.len()], held: Vec::new(), seq: 0 }
    }
}

impl<K: Kinds> Book<K> {
    /// One request done. `failed` is a fault of the service's own: a right
    /// refusal (a wrong PIN, no permission, over quota) is not one
    pub fn note(&mut self, op: K::Op, failed: bool, slow: bool, now: u64) {
        let Some(i) = K::OPS.iter().position(|o| *o == op) else { return };
        let minute = now / 60;
        let m = &mut self.counts[i][(minute % WINDOW_MINUTES) as usize];
        if m.at != minute {
            *m = Minute { at: minute, ..Minute::default() };
        }
        m.total = m.total.saturating_add(1);
        m.failed = m.failed.saturating_add(failed.into());
        m.slow = m.slow.saturating_add(slow.into());
    }

    fn requests_say(&self, now: u64) -> Vec<ErrorOf<K>> {
        let mut out = Vec::new();
        for (i, op) in K::OPS.iter().enumerate() {
            let mut sum = [0u64; 3];
            for m in &self.counts[i] {
                if m.at + WINDOW_MINUTES > now / 60 {
                    sum[0] += u64::from(m.total);
                    sum[1] += u64::from(m.failed);
                    sum[2] += u64::from(m.slow);
                }
            }
            let [total, failed, slow] = sum;
            if total < u64::from(ENOUGH) {
                continue;
            }
            if failed * 100 >= total * u64::from(FAILING) {
                out.push(Error::Failing(*op));
            } else if failed * 100 >= total * u64::from(SOME_FAILING) {
                out.push(Error::SomeFailing(*op));
            } else if slow * 100 >= total * u64::from(SLOW) {
                out.push(Error::Slow(*op));
            }
        }
        out
    }

    /// The beat now: what the requests say and what the service's own check
    /// found (`found`), each dated from when it was first seen
    pub fn beat(&mut self, found: &[ErrorOf<K>], now: u64) -> Beat<ErrorOf<K>> {
        let mut errors: Vec<ErrorOf<K>> = self.requests_say(now);
        errors.extend_from_slice(found);
        errors.sort();
        errors.dedup();
        self.held = errors
            .into_iter()
            .map(|error| {
                let since = self.held.iter().find(|h| h.error == error).map_or(now, |h| h.since);
                Held { error, since }
            })
            .collect();
        // past any beat said before a restart: the clock's milliseconds
        self.seq = (self.seq + 1).max(now.saturating_mul(1000));
        Beat { service: K::SERVICE, at: now, seq: self.seq, errors: self.held.clone() }
    }
}
