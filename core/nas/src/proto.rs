//! What an owner's device and a NAS say: one ask a stream, a line of JSON;
//! one line back, `{"ok":…}` or `{"error":…}`, and after a read's the bytes.
use crate::join::Relays;
use crate::pass::Word;
use commonty_transport::{Conn, RecvHalf};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/nas/1";
/// a line, at most: a call carries the account's chain
pub const LINE: usize = 2 << 20;
/// entries of a folder in one answer
pub const PAGE: usize = 500;
/// bytes one read may ask for
pub const READ: u64 = 64 << 20;

/// Which folders are open. The highest number given is what counts
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub number: u64,
    pub name: String,
    /// by the name the container has them under; one not here is closed
    pub open: BTreeMap<String, Folder>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {}

/// What a device brings with each call, all of it taken where it is newer
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// the account's chain, base64
    pub chain: String,
    pub word: Word,
    pub relays: Relays,
    pub order: Order,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Ask {
    /// joining: who are you
    Hello,
    /// joining: you are let in
    Allow(Box<Call>),
    Call(Box<Call>),
    List { folder: String, path: String, #[serde(default)] after: String },
    Read { folder: String, path: String, from: u64, len: u64 },
    /// the owner took it away
    Forget,
}

/// How the NAS is
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub order: Order,
    /// the folders the container was given
    pub folders: Vec<String>,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub changed: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub entries: Vec<Entry>,
    /// more after `last`
    pub more: bool,
    pub last: String,
}

/// What a read's bytes are of
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub size: u64,
    pub changed: u64,
    pub len: u64,
}

/// One line, without its end
pub async fn line<R: AsyncRead + Unpin + ?Sized>(r: &mut R, most: usize) -> std::io::Result<Vec<u8>> {
    let mut out = vec![];
    let mut b = [0u8; 1];
    loop {
        if r.read(&mut b).await? == 0 {
            return if out.is_empty() { Err(std::io::ErrorKind::UnexpectedEof.into()) } else { Ok(out) };
        }
        if b[0] == b'\n' {
            return Ok(out);
        }
        if out.len() >= most {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        out.push(b[0]);
    }
}

/// A device's ask: the answer, and the stream after it
pub async fn ask(conn: &Conn, a: &Ask, wait: Duration) -> Result<(Value, RecvHalf), String> {
    let said = |e: std::io::Error| e.to_string();
    tokio::time::timeout(wait, async {
        let mut s = conn.open().await.map_err(|e| e.to_string())?;
        let mut text = serde_json::to_vec(a).map_err(|e| e.to_string())?;
        text.push(b'\n');
        s.send.write_all(&text).await.map_err(said)?;
        s.send.shutdown().await.map_err(said)?;
        let got = line(&mut s.recv, LINE).await.map_err(said)?;
        let v: Value = serde_json::from_slice(&got).map_err(|_| "the NAS said something else".to_string())?;
        match v["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok((v["ok"].clone(), s.recv)),
        }
    })
    .await
    .map_err(|_| "the NAS did not answer".to_string())?
}
