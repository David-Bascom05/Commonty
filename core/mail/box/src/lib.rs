//! A box's part in mail (docs/design/email.md, Receiving): take the sealed
//! messages waiting in the mail Worker's hold for the members this box
//! serves, keep each in the member's space in the box's store
//! (`o/<space>/mail/<id>.<length>`), where it counts against their storage, and then
//! acknowledge it, so the hold can drop it. The box holds the key to
//! nothing: what it fetches is sealed, and it keeps only what decodes as a
//! sealed message (commonty_mail::sealed::Sealed). The member's app takes
//! these in when it is unlocked, as files of its own, and clears them.

use commonty_mail::member::hex;
use commonty_mail::sealed::Sealed;
use commonty_mail_core::stream::{MOST, MOST_PIECES, PIECE};
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::KeySigner;
use commonty_storage_core::place::FILL_LIMIT_PERCENT;
use serde_json::{json, Value};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CONTEXT: &str = "commonty mail worker v1\n";

pub enum Answer {
    Json(Value),
    Bytes(Vec<u8>),
}

// The mail Worker's hold, as the box sees it: signed requests, answers.
// `most`: the longest answer taken; anything longer is refused as it arrives
pub trait Hold {
    fn call(&self, op: &str, fields: Value, most: u64) -> Result<Answer, String>;
}

// The hold is a Worker the box does not trust with sizes: every answer is
// bounded by what it can be.
pub const MOST_LIST: u64 = 1024 * 1024;
pub const MOST_HEAD: u64 = 72 + 64 * 1024;
pub const MOST_PART: u64 = PIECE + TAG;
pub const MOST_ACK: u64 = 4096;
const TAG: u64 = 16;
// every piece of the largest message, each with its tag
pub const MOST_BODY: u64 = MOST + MOST_PIECES * TAG;

pub struct HttpHold {
    base: String,
    key: Box<dyn KeySigner>,
    agent: ureq::Agent,
    unheard: std::sync::atomic::AtomicBool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl HttpHold {
    pub fn new(base: &str, key: Box<dyn KeySigner>) -> HttpHold {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .build()
            .into();
        HttpHold {
            base: base.trim_end_matches('/').to_string(),
            key,
            agent,
            unheard: Default::default(),
        }
    }

    /// Whether the last call got no answer, or none but that the service is
    /// in trouble itself: asked again later it may
    pub fn unheard(&self) -> bool {
        self.unheard.load(std::sync::atomic::Ordering::SeqCst)
    }
}

// the request as the Worker checks it (workers/mail/worker.js, checkSigned)
pub fn signed(key: &dyn KeySigner, op: &str, mut fields: Value) -> Result<String, String> {
    let mut nonce = [0u8; 16];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    fields["op"] = json!(op);
    fields["at"] = json!(now());
    fields["nonce"] = json!(hex(&nonce));
    let message = fields.to_string();
    let sig = key.sign(format!("{CONTEXT}{message}").as_bytes());
    Ok(json!({ "key": hex(&key.public()), "message": message, "sig": hex(&sig) }).to_string())
}

impl HttpHold {
    // one request and its whole answer: the status, whether it is bytes, and it
    fn ask(&self, op: &str, fields: Value, most: u64) -> Result<(u16, bool, Vec<u8>), String> {
        let body = signed(self.key.as_ref(), op, fields)?;
        let mut resp = self
            .agent
            .post(&format!("{}/mail/{op}", self.base))
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let binary = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("application/octet-stream"));
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(most)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        Ok((status, binary, bytes))
    }
}

/// What the service says of a request signed before the last it took of this
/// key (workers/mail/worker.js, checkSigned)
const OVERTAKEN: &str = "repeated or older than the last";

impl Hold for HttpHold {
    fn call(&self, op: &str, fields: Value, most: u64) -> Result<Answer, String> {
        let unheard = |is| self.unheard.store(is, std::sync::atomic::Ordering::SeqCst);
        unheard(true);
        let mut answer = self.ask(op, fields.clone(), most)?;
        // Two of one device's requests can cross on their way, and the service
        // takes none signed in an earlier second than the last. It did nothing
        // for the one it refused: that is signed again as of now; and once more
        // a second later, for when this second is full
        for wait in [0, 1] {
            if answer.0 != 403 || answer.2 != OVERTAKEN.as_bytes() {
                break;
            }
            std::thread::sleep(Duration::from_secs(wait));
            answer = self.ask(op, fields.clone(), most)?;
        }
        let (status, binary, bytes) = answer;
        unheard(status >= 500);
        if status != 200 {
            return Err(format!(
                "{op}: HTTP {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        if binary {
            return Ok(Answer::Bytes(bytes));
        }
        serde_json::from_slice(&bytes)
            .map(Answer::Json)
            .map_err(|e| e.to_string())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Round {
    pub stored: usize,
    pub acked: usize,
    // what the hold offered that is not a sealed message: left there
    pub refused: usize,
    // left in the hold: the member's mail budget, or the box's room, is used up
    pub over: usize,
}

// A kept message is named by its id and its length, so the member's use is
// counted from a listing, without reading anything back.
pub fn blob_name(space: &str, id: &str, len: u64) -> String {
    format!("o/{space}/mail/{id}.{len}")
}

pub fn mail_prefix(space: &str) -> String {
    format!("o/{space}/mail/")
}

// the id and length of each message kept in a space
fn kept(store: &dyn PieceStore, space: &str) -> Result<Vec<(String, u64)>, String> {
    let names = store.list(&mail_prefix(space)).map_err(|e| e.to_string())?;
    Ok(names
        .iter()
        .filter_map(|n| {
            let (id, len) = n.rsplit('/').next()?.split_once('.')?;
            Some((id.to_string(), len.parse().ok()?))
        })
        .collect())
}

// Whether `size` more bytes may be kept: within the member's mail budget,
// when one is set (their storage limit's share for mail, until accounts'
// upload tokens count everything a member keeps), and without taking the box
// past the fill limit placement keeps every box under.
pub fn admit(
    store: &dyn PieceStore,
    used: u64,
    size: u64,
    budget: Option<u64>,
) -> Result<bool, String> {
    if budget.is_some_and(|b| used.saturating_add(size) > b) {
        return Ok(false);
    }
    let (free, total) = store.space().map_err(|e| e.to_string())?;
    if size >= free {
        return Ok(false);
    }
    if total > 0 {
        let after = (total - free).saturating_add(size) as u128;
        if after * 100 > total as u128 * FILL_LIMIT_PERCENT as u128 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn json_of(a: Answer) -> Result<Value, String> {
    match a {
        Answer::Json(v) => Ok(v),
        Answer::Bytes(_) => Err("bytes where JSON was expected".into()),
    }
}

fn bytes_of(a: Answer, most: u64) -> Result<Vec<u8>, String> {
    match a {
        Answer::Bytes(b) if b.len() as u64 <= most => Ok(b),
        Answer::Bytes(_) => Err("an answer longer than it can be".into()),
        Answer::Json(_) => Err("JSON where bytes were expected".into()),
    }
}

fn hex_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// One message from the hold, bounded at every step: the head checked before
// any piece is asked for, each piece no longer than a piece, all of them no
// longer than the largest message. None: not a sealed message.
fn fetch(hold: &dyn Hold, account: &str, id: &str, pieces: u64) -> Result<Option<Vec<u8>>, String> {
    let head = bytes_of(
        hold.call(
            "get",
            json!({ "account": account, "id": id, "part": -1 }),
            MOST_HEAD,
        )?,
        MOST_HEAD,
    )?;
    let head = match commonty_mail::sealed::Head::decode(&head) {
        Ok(h) if hex(&h.id) == id => h,
        _ => return Ok(None),
    };
    let mut parts = Vec::new();
    let mut total = 0u64;
    for part in 0..pieces {
        let p = bytes_of(
            hold.call(
                "get",
                json!({ "account": account, "id": id, "part": part }),
                MOST_PART,
            )?,
            MOST_PART,
        )?;
        total += p.len() as u64;
        if total > MOST_BODY {
            return Ok(None);
        }
        parts.push(p);
    }
    let bytes = Sealed {
        head,
        pieces: parts,
    }
    .encode();
    // only what reads back as a sealed message is kept
    Ok(Sealed::decode(&bytes).is_ok().then_some(bytes))
}

// One account's hold into its member's space: every waiting message kept,
// then acknowledged. A message already kept (a crash before the ack) is only
// acknowledged; one over the budget or the box's room stays in the hold.
pub fn round(
    hold: &dyn Hold,
    account: &str,
    space: &str,
    store: &dyn PieceStore,
    budget: Option<u64>,
) -> Result<Round, String> {
    let mut r = Round::default();
    let list = json_of(hold.call("list", json!({ "account": account }), MOST_LIST)?)?;
    let mut have = kept(store, space)?;
    for m in list.as_array().cloned().unwrap_or_default() {
        let id = m["id"].as_str().unwrap_or_default().to_string();
        let pieces = m["pieces"].as_u64().unwrap_or(0);
        if !hex_id(&id) || pieces == 0 || pieces > MOST_PIECES {
            r.refused += 1;
            continue;
        }
        if !have.iter().any(|(k, _)| k == &id) {
            // the size the hold gives is only a first refusal; the bytes decide
            let said = m["size"].as_u64().unwrap_or(0);
            let used: u64 = have.iter().map(|(_, l)| l).sum();
            if !admit(store, used, said, budget)? {
                r.over += 1;
                continue;
            }
            let Some(bytes) = fetch(hold, account, &id, pieces)? else {
                r.refused += 1;
                continue;
            };
            let len = bytes.len() as u64;
            if !admit(store, used, len, budget)? {
                r.over += 1;
                continue;
            }
            store
                .put(&blob_name(space, &id, len), &bytes)
                .map_err(|e| e.to_string())?;
            have.push((id.clone(), len));
            r.stored += 1;
        }
        json_of(hold.call("ack", json!({ "account": account, "id": id }), MOST_ACK)?)?;
        r.acked += 1;
    }
    Ok(r)
}

// The hold's "mail" wake (workers/mail/worker.js, Hold.watch): a socket per
// account, kept open, that says when to fetch instead of a round a minute
// (docs/internal/cloudflare-budget.md). Each "mail" sends on `wake`; the
// socket is pinged every PING seconds, which costs nothing at the Worker.
// Returns when the socket ends; the caller waits and connects again.
pub const PING: u64 = 50;
pub fn watch(base: &str, key: &dyn KeySigner, account: &str, wake: &std::sync::mpsc::Sender<()>) -> Result<(), String> {
    use tungstenite::{client::IntoClientRequest, Message};
    let url = format!("{}/mail/watch", base.trim_end_matches('/'))
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    let mut request = url.into_client_request().map_err(|e| e.to_string())?;
    let signed = signed(key, "watch", json!({ "account": account }))?;
    request
        .headers_mut()
        .insert("x-commonty-signed", signed.parse().map_err(|_| "signed header")?);
    let (mut socket, _) = tungstenite::connect(request).map_err(|e| e.to_string())?;
    let timeout = Some(Duration::from_secs(PING));
    match socket.get_mut() {
        tungstenite::stream::MaybeTlsStream::Plain(s) => s.set_read_timeout(timeout),
        tungstenite::stream::MaybeTlsStream::Rustls(s) => s.sock.set_read_timeout(timeout),
        _ => return Err("unsupported transport".into()),
    }
    .map_err(|e| e.to_string())?;
    // connected: whatever came while it was away is fetched now
    let _ = wake.send(());
    loop {
        match socket.read() {
            Ok(Message::Text(t)) if t.as_str() == "mail" => {
                if wake.send(()).is_err() {
                    return Ok(());
                }
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            {
                socket.send(Message::Ping(Vec::new().into())).map_err(|e| e.to_string())?;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}
