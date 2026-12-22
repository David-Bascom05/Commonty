//! The address a renderer fetches the audio from (as Movies' cast): a
//! random port on this computer's address on the network, a random 128-bit
//! token in the path, ONE session, answered only to the renderer's own
//! address and only until the cast stops, Commonty locks with nothing
//! playing, or ten minutes pass with nothing asked.

use std::net::IpAddr;
use std::time::{Duration, Instant};

/// How long a session waits with nothing asked.
pub const IDLE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// the path's token is not this session's
    Token,
    /// the other end is not the renderer
    Peer,
    /// the session has ended
    Over,
}

/// The token as hex from 16 random bytes.
pub fn token(bytes: [u8; 16]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

pub struct Session {
    token: String,
    renderer: IpAddr,
    last: Instant,
    over: bool,
}

fn same(a: &str, b: &str) -> bool { a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0 }

impl Session {
    pub fn new(token: String, renderer: IpAddr, now: Instant) -> Session { Session { token, renderer, last: now, over: false } }

    /// The address's path under the token: "/cast/<token>/audio".
    pub fn path(&self) -> String { format!("/cast/{}/audio", self.token) }

    /// Whether a request for `path` from `peer` at `now` is answered. A
    /// request that is answered counts as asking; one refused does not.
    pub fn admit(&mut self, peer: IpAddr, path: &str, now: Instant) -> Result<(), Refused> {
        if self.over || now.saturating_duration_since(self.last) >= IDLE { self.over = true; return Err(Refused::Over); }
        let given = path.strip_prefix("/cast/").and_then(|p| p.strip_suffix("/audio")).unwrap_or("");
        if !same(given, &self.token) { return Err(Refused::Token); }
        if peer != self.renderer { return Err(Refused::Peer); }
        self.last = now;
        Ok(())
    }

    /// The cast stopped, or Commonty locked with nothing playing.
    pub fn end(&mut self) { self.over = true; }
    pub fn is_over(&self, now: Instant) -> bool { self.over || now.saturating_duration_since(self.last) >= IDLE }
}
