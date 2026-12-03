use crate::server::spot_answer;
use crate::wire::{hex, names_of, now, request_id, Answer, Key, Op, Request, Status, MOST_FRAME};
use commonty_storage::boxes::PieceStore;
use commonty_storage::{piece, spot};
use ed25519_dalek::SigningKey;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// the largest blob a box can hold for anyone: a piece of the largest bundle
// with k = 1, with room to spare, or a sealed index
pub const MOST_BLOB: u64 = 256 << 20;

fn hostile(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

// the whole size of a piece from its header's fixed part
fn blob_size(fixed: &[u8]) -> io::Result<u64> {
    let len = piece::announced_len(fixed).map_err(|_| hostile("not a piece header"))?;
    if len > MOST_BLOB {
        return Err(hostile("a piece larger than any bundle"));
    }
    Ok(piece::header_size_for(len) as u64 + len)
}

// reads are asked for in parts no larger than this: a part is one message
// through the relay
pub const PART: u64 = 8 << 20;

// How to reach a box: straight, on a network both share, or through the relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Direct(String),
    Relay(String),
}

impl Route {
    fn url(&self, key: &Key) -> String {
        match self {
            Route::Direct(base) => format!("{}/v1", base.trim_end_matches('/')),
            Route::Relay(base) => format!("{}/relay/send/{}", base.trim_end_matches('/'), hex(key)),
        }
    }
}

// Repair's share of the connection: a byte budget refilled every second.
pub struct Throttle {
    rate: u64,
    state: Mutex<(Instant, f64)>,
}

impl Throttle {
    pub fn new(bytes_per_second: u64) -> Throttle {
        Throttle {
            rate: bytes_per_second,
            state: Mutex::new((Instant::now(), bytes_per_second as f64)),
        }
    }

    pub fn take(&self, bytes: u64) {
        if self.rate == 0 {
            return;
        }
        let wait = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let t = Instant::now();
            let refill = t.duration_since(s.0).as_secs_f64() * self.rate as f64;
            s.1 = (s.1 + refill).min(self.rate as f64) - bytes as f64;
            s.0 = t;
            if s.1 < 0.0 {
                Duration::from_secs_f64(-s.1 / self.rate as f64)
            } else {
                Duration::ZERO
            }
        };
        std::thread::sleep(wait);
    }
}

// A box somewhere else, as a PieceStore: every call one signed request, and
// every answer checked to be that box's, to that request.
pub struct RemoteStore {
    pub key: Key,
    signer: SigningKey,
    routes: Vec<Route>,
    preferred: AtomicUsize,
    agent: ureq::Agent,
    throttle: Option<Arc<Throttle>>,
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

impl RemoteStore {
    pub fn new(key: Key, signer: SigningKey, routes: Vec<Route>) -> RemoteStore {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(180)))
            .timeout_connect(Some(Duration::from_secs(3)))
            .build()
            .into();
        RemoteStore {
            key,
            signer,
            routes,
            preferred: AtomicUsize::new(0),
            agent,
            throttle: None,
        }
    }

    pub fn with_throttle(mut self, t: Arc<Throttle>) -> RemoteStore {
        self.throttle = Some(t);
        self
    }

    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    // the route the last answer came by
    pub fn route_used(&self) -> Option<&Route> {
        self.routes.get(self.preferred.load(Ordering::Relaxed))
    }

    fn send(&self, route: &Route, frame: &[u8]) -> io::Result<Vec<u8>> {
        let mut resp = self
            .agent
            .post(&route.url(&self.key))
            .header("content-type", "application/octet-stream")
            .send(frame)
            .map_err(other)?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(MOST_FRAME as u64 + 4096)
            .read_to_vec()
            .map_err(other)?;
        if status != 200 {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                format!(
                    "{route:?}: HTTP {status}: {}",
                    String::from_utf8_lossy(&body)
                ),
            ));
        }
        Ok(body)
    }

    // the preferred route first, then the others; an answer that is not the
    // box's own counts as no answer
    pub fn call(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> io::Result<Answer> {
        if body.len() > MOST_FRAME - 4096 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too large to send",
            ));
        }
        if let Some(t) = &self.throttle {
            t.take(body.len() as u64);
        }
        let first = self.preferred.load(Ordering::Relaxed);
        let mut last = io::Error::new(io::ErrorKind::NotConnected, "no route to the box");
        let mut req = Request::new(op, name, a, b, self.key, body);
        for i in 0..self.routes.len() {
            let at = (first + i) % self.routes.len();
            let frame = req.seal(&self.signer, now()).map_err(other)?;
            let id = request_id(&frame).map_err(other)?;
            match self.send(&self.routes[at], &frame) {
                Ok(bytes) => match Answer::open(&bytes, &self.key, &id) {
                    Ok(a) => {
                        self.preferred.store(at, Ordering::Relaxed);
                        if let Some(t) = &self.throttle {
                            t.take(a.body.len() as u64);
                        }
                        return Ok(a);
                    }
                    Err(e) => last = io::Error::new(io::ErrorKind::InvalidData, e.to_string()),
                },
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn ok(&self, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> io::Result<Vec<u8>> {
        let ans = self.call(op, name, a, b, body)?;
        let why = || String::from_utf8_lossy(&ans.body).into_owned();
        match ans.status {
            Status::Ok => Ok(ans.body),
            Status::NotFound => Err(io::Error::new(io::ErrorKind::NotFound, name.to_string())),
            Status::Refused => Err(io::Error::new(io::ErrorKind::PermissionDenied, why())),
            Status::Bad => Err(io::Error::new(io::ErrorKind::InvalidInput, why())),
            Status::Stale => Err(io::Error::new(io::ErrorKind::TimedOut, why())),
            Status::Failed => Err(io::Error::other(why())),
        }
    }

    // one part of a blob: never more than asked for
    fn part(&self, name: &str, offset: u64, want: u64) -> io::Result<Vec<u8>> {
        let part = self.ok(Op::Range, name, offset, want, vec![])?;
        if part.len() as u64 > want {
            return Err(hostile("the box sent more than was asked for"));
        }
        Ok(part)
    }

    // a spot check of one block of one piece, as the box answers it
    pub fn spot(&self, stripe: &str, piece: u32, leaf: u64) -> io::Result<spot::Answer> {
        let body = self.ok(Op::Spot, stripe, piece as u64, leaf, vec![])?;
        spot_answer(&body)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad spot answer"))
    }
}

impl PieceStore for RemoteStore {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.ok(Op::Put, name, 0, 0, bytes.to_vec()).map(|_| ())
    }

    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut cap = MOST_BLOB;
        let mut sized = !name.starts_with("pieces/");
        loop {
            let part = self.part(name, out.len() as u64, PART)?;
            let short = (part.len() as u64) < PART;
            out.extend_from_slice(&part);
            // a piece says its own size in its header: no more is taken
            if !sized && out.len() >= piece::fixed_size() {
                cap = blob_size(&out[..piece::fixed_size()])?;
                sized = true;
            }
            if out.len() as u64 > cap {
                return Err(hostile("the box sent more than the blob can hold"));
            }
            if short {
                return Ok(out);
            }
        }
    }

    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        while (out.len() as u64) < len {
            let want = (len - out.len() as u64).min(PART);
            let part = self.part(name, offset + out.len() as u64, want)?;
            let short = (part.len() as u64) < want;
            out.extend_from_slice(&part);
            if short {
                break;
            }
        }
        Ok(out)
    }

    fn exists(&self, name: &str) -> io::Result<bool> {
        Ok(self.ok(Op::Exists, name, 0, 0, vec![])?.first() == Some(&1))
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        self.ok(Op::Delete, name, 0, 0, vec![]).map(|_| ())
    }

    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        Ok(names_of(&self.ok(Op::List, prefix, 0, 0, vec![])?))
    }

    fn free(&self) -> io::Result<u64> {
        let b = self.ok(Op::Free, "", 0, 0, vec![])?;
        let b: [u8; 8] = b
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad free answer"))?;
        Ok(u64::from_le_bytes(b))
    }
}

// "net:<box key>?direct=<url>,<url>&relay=<url>": how an owner's catalog
// names a box on the network
pub fn parse_spec(spec: &str) -> Option<(Key, Vec<Route>)> {
    let rest = spec.strip_prefix("net:")?;
    let (key, query) = rest.split_once('?').unwrap_or((rest, ""));
    let key = crate::wire::unhex32(key)?;
    let mut routes = Vec::new();
    let mut relays = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=')?;
        let urls = v.split(',').filter(|u| !u.is_empty()).map(str::to_string);
        match k {
            "direct" => routes.extend(urls.map(Route::Direct)),
            "relay" => relays.extend(urls.map(Route::Relay)),
            _ => return None,
        }
    }
    routes.extend(relays);
    (!routes.is_empty()).then_some((key, routes))
}

pub fn spec(key: &Key, routes: &[Route]) -> String {
    let join = |relay: bool| {
        routes
            .iter()
            .filter_map(|r| match (r, relay) {
                (Route::Direct(u), false) | (Route::Relay(u), true) => Some(u.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut q = Vec::new();
    let (d, r) = (join(false), join(true));
    if !d.is_empty() {
        q.push(format!("direct={d}"));
    }
    if !r.is_empty() {
        q.push(format!("relay={r}"));
    }
    format!("net:{}?{}", hex(key), q.join("&"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_round_trip() {
        let key = [7u8; 32];
        let routes = vec![
            Route::Direct("http://10.0.0.2:7480".into()),
            Route::Direct("http://[fd00::2]:7480".into()),
            Route::Relay("https://relay.example".into()),
        ];
        let s = spec(&key, &routes);
        assert_eq!(parse_spec(&s), Some((key, routes)));
        assert_eq!(parse_spec("/srv/box"), None);
        assert_eq!(parse_spec(&format!("net:{}?nope=1", hex(&key))), None);
    }
}
