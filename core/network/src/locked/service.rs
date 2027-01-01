//! Carries a device's private networks by its network key, whether Commonty
//! is locked or not. It starts from what the unlocked app gave it and kept on
//! disk (`Keeper::open_whole`), and hears of everything newer from the
//! person's boxes over commonty/net-records/1: each box asked for itself and
//! none believed, as its keeper checks every record. It ends when the device
//! is no longer in its account's chain, or its key is no longer the one.
use crate::kept::Keeper;
use crate::net_records;
use crate::netkey;
use crate::records::Key;
use crate::router::{follow_records, Router};
use commonty_transport::{NodeAddr, NodeKey, Transport};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;

/// each box is asked anew this often, though it sends what is newer at once
const ASK: Duration = Duration::from_secs(5 * 60);
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(100);
// a record or a key ends by the clock, without a change
const CLOCK: Duration = Duration::from_secs(30);

/// Whose networks these are: the account, and this device in it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mine {
    pub account: Key,
    pub device: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// this device is not in its account's chain: the key goes
    Removed,
    /// the key ran out, was replaced or turned off: the key goes
    Over,
    /// the chain is not there to say: nothing runs until the app gives it
    Unknown,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whether this key carries this device now, by the records held
pub fn stands(keeper: &Keeper, mine: &Mine, key: &NodeKey, now: u64) -> Result<(), Ended> {
    if keeper.chain_of(&mine.account).is_none() {
        return Err(Ended::Unknown);
    }
    if !keeper.lists(&mine.account, &mine.device) {
        return Err(Ended::Removed);
    }
    match keeper.net_key_of(&mine.account, &mine.device) {
        Some((n, _)) if n.key == Some(*key) && n.until > now => Ok(()),
        _ => Err(Ended::Over),
    }
}

/// What the relays are shown: the newest chain and the key's record
pub fn token(keeper: &Keeper, mine: &Mine) -> Option<String> {
    let (_, rec) = keeper.net_key_of(&mine.account, &mine.device)?;
    Some(netkey::token(&keeper.chain_bytes(&mine.account)?, &rec))
}

/// Runs until the key no longer stands; whoever called it then closes the
/// transport, and every connection with it. `show`: what the relays are shown
/// from now on
pub async fn run<F>(transport: Arc<dyn Transport>, router: Arc<Router>, keeper: Arc<Keeper>, mine: Mine, boxes: Vec<NodeAddr>, mut show: impl FnMut(String) -> F) -> Ended
where
    F: std::future::Future<Output = ()>,
{
    let key = transport.key();
    let mut all = JoinSet::new();
    all.spawn(follow_records(keeper.clone(), router));
    for b in boxes {
        all.spawn(ask(transport.clone(), keeper.clone(), b));
    }
    let mut shown = None;
    loop {
        let seen = keeper.changes.load(SeqCst);
        let k = keeper.clone();
        let is = tokio::task::spawn_blocking(move || (stands(&k, &mine, &key, now()), token(&k, &mine))).await;
        match is {
            Ok((Ok(()), t)) => {
                if let Some(t) = t.filter(|t| shown.as_ref() != Some(t)) {
                    show(t.clone()).await;
                    shown = Some(t);
                }
            }
            // every task ends with `all`
            Ok((Err(why), _)) => return why,
            Err(_) => return Ended::Unknown,
        }
        let began = tokio::time::Instant::now();
        while keeper.changes.load(SeqCst) == seen && began.elapsed() < CLOCK {
            tokio::time::sleep(LOOK).await;
        }
    }
}

// one box, asked again whenever it ends, and every few minutes though it does
// not: a connection that is silent is no word that nothing changed
async fn ask(transport: Arc<dyn Transport>, keeper: Arc<Keeper>, to: NodeAddr) {
    let mut wait = FIRST_WAIT;
    loop {
        let mut heard = false;
        if let Ok(Ok(conn)) = tokio::time::timeout(Duration::from_secs(30), transport.dial(&to, net_records::ALPN)).await {
            let took = net_records::follow(&conn, |recs, _| {
                heard = true;
                // on the disk before anybody acts on them (`take_from`)
                tokio::task::block_in_place(|| keeper.take_from(&recs, now(), to.key.0));
            });
            let quiet = tokio::time::timeout(ASK, took).await.is_err();
            conn.close("asked anew");
            if quiet {
                wait = FIRST_WAIT;
                continue;
            }
        }
        wait = if heard { FIRST_WAIT } else { (wait * 2).min(ASK) };
        tokio::time::sleep(wait).await;
    }
}
