//! The owner's device's side
use crate::join::{Hello, Joining, Relays};
use crate::pass::{Pass, Word, JOINING, LASTS};
use crate::proto::{ask, Ask, Call, Listed, Order, Part, State};
use crate::{now, Key};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use commonty_storage::keys::KeySigner;
use commonty_transport::{Conn, NodeAddr, NodeKey};
use ed25519_dalek::SigningKey;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};

const WAIT: Duration = Duration::from_secs(15);
const QUIET: Duration = Duration::from_secs(30);

/// Who asks: the account and this device
pub struct Me<'a> {
    pub owner: Key,
    /// the account's chain, encoded
    pub chain: &'a [u8],
    pub device: &'a dyn KeySigner,
}

impl Me<'_> {
    fn word(&self, nas: &Key, lasts: u64) -> Word {
        Word::sign(&self.owner, nas, now() + lasts, self.device.public(), |m| self.device.sign(m))
    }

    /// A text to paste, and the joining key in it, which the NAS will wait by
    pub fn text(&self, relays: &Relays) -> Result<(Joining, Key), String> {
        let mut seed = [0; 32];
        getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
        let key = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
        let pass = Pass { chain: self.chain.to_vec(), word: self.word(&key, JOINING) }.token();
        Ok((Joining { seed: hex::encode(seed), pass, relays: relays.clone() }, key))
    }

    pub fn call(&self, nas: &Key, relays: &Relays, order: Order) -> Call {
        Call { chain: STANDARD.encode(self.chain), word: self.word(nas, LASTS), relays: relays.clone(), order }
    }
}

/// Where a NAS is: at our relays, by its key
pub fn addr(key: &Key, relays: &Relays) -> NodeAddr {
    let mut a = NodeAddr::new(NodeKey(*key));
    a.relays = relays.urls.iter().cloned().chain(relays.specs().into_iter().map(|r| r.url)).collect();
    a
}

fn of<T: DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|_| "The NAS said something else".into())
}

/// Who waits by the joining key: its name, folders and proved real key
pub async fn hello(c: &Conn, joining: &Key) -> Result<(Hello, Key), String> {
    let h: Hello = of(ask(c, &Ask::Hello, WAIT).await?.0)?;
    let key = h.proven(joining).ok_or("The NAS did not prove its key")?;
    Ok((h, key))
}

pub async fn allow(c: &Conn, call: Call) -> Result<(), String> {
    ask(c, &Ask::Allow(Box::new(call)), WAIT).await.map(|_| ())
}

pub async fn call(c: &Conn, call: Call) -> Result<State, String> {
    of(ask(c, &Ask::Call(Box::new(call)), WAIT).await?.0)
}

pub async fn forget(c: &Conn) -> Result<(), String> {
    ask(c, &Ask::Forget, WAIT).await.map(|_| ())
}

pub async fn list(c: &Conn, folder: &str, path: &str, after: &str) -> Result<Listed, String> {
    of(ask(c, &Ask::List { folder: folder.into(), path: path.into(), after: after.into() }, WAIT).await?.0)
}

/// A file from `from`, `len` bytes at most, into `to`. An answer cut short
/// is an error, never a shorter file
pub async fn read<W: AsyncWrite + Unpin>(c: &Conn, folder: &str, path: &str, from: u64, len: u64, to: &mut W) -> Result<Part, String> {
    let (v, mut r) = ask(c, &Ask::Read { folder: folder.into(), path: path.into(), from, len }, WAIT).await?;
    let part: Part = of(v)?;
    if part.len > len {
        return Err("The NAS said something else".into());
    }
    let (mut left, mut b) = (part.len, vec![0; 64 << 10]);
    while left > 0 {
        let most = left.min(b.len() as u64) as usize;
        let n = tokio::time::timeout(QUIET, r.read(&mut b[..most])).await.map_err(|_| "The NAS went quiet")?.map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("The file changed or the NAS went away".into());
        }
        to.write_all(&b[..n]).await.map_err(|e| e.to_string())?;
        left -= n as u64;
    }
    Ok(part)
}
