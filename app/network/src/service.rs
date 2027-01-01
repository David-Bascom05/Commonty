//! The program that carries a device's private networks by its network key,
//! whether Commonty is locked or not (docs/design/network-locked.md, What
//! runs). It starts from its own folder alone, and ends by itself when its
//! device is removed or its key is no longer the one
use crate::door::{self, Inside};
use crate::given::{self, Given};
use crate::own::Own;
#[cfg(target_os = "linux")]
use crate::limits;
use crate::Joins;
use commonty_agent::ipc::Listener;
use commonty_app_keystore::Alone;
use commonty_network::addr::NetId;
use commonty_network::kept::{Joining, Keeper};
use commonty_network::locked::service::{run, stands, token, Ended};
use commonty_network::records::{HostedKind, Key};
use commonty_network::{Either, NetTrust, Router, ALPN};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{Kind, NodeKey, Peer, Roster, Transport};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

// how often it looks whether the person signed out
const LOOKS: Duration = Duration::from_secs(10);

/// Where the network key is
pub enum KeyAt {
    /// sealed in its folder, for this device alone
    Sealed,
    /// 32 bytes on the standard input, given once by the app that starts it: a
    /// device without the hardware for it, where the key is never written
    Given,
}

/// Until it ends, and why. Called before the process has a second thread:
/// from its first step it reaches its folder and its socket's, no more
#[cfg(target_os = "linux")]
pub fn main(folder: &Path, socket: &Path, key: KeyAt) -> Result<Ended, String> {
    let door = Listener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let beside = socket.parent().ok_or("no folder")?;
    limits::only(&[folder, beside]).map_err(|e| format!("this system cannot keep it from the app's data: {e}"))?;
    limits::no_way_to_others().map_err(|e| format!("this system cannot keep it from other programs: {e}"))?;
    begin(folder, door, key)
}

/// The same with nothing but its own code to keep it in its folder: Android,
/// where the system has no such limits for a part of an app
pub fn without_the_kernel(folder: &Path, socket: &Path, key: KeyAt) -> Result<Ended, String> {
    begin(folder, Listener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))?, key)
}

fn begin(folder: &Path, door: Listener, key: KeyAt) -> Result<Ended, String> {
    let own = Own::open(folder).map_err(|e| e.to_string())?;
    let (key, sealed) = match key {
        KeyAt::Sealed => {
            let s = commonty_app_keystore::alone(own.path()).ok_or("no hardware here keeps the key")?;
            let k = match s.get(given::KEY) {
                Ok(Some(k)) => k,
                Ok(None) => return Ok(Ended::Over),
                Err(e) => return Err(format!("the key: {e}")),
            };
            (k, Some(s))
        }
        KeyAt::Given => {
            let mut k = Zeroizing::new(vec![0u8; 32]);
            std::io::stdin().read_exact(&mut k).map_err(|e| format!("no key given: {e}"))?;
            (k, None)
        }
    };
    let secret: Zeroizing<[u8; 32]> = Zeroizing::new(key.as_slice().try_into().map_err(|_| "not a network key")?);
    drop(key);
    let ended = carried(&own, door, &secret, sealed.as_deref().map(|s| s as &dyn Alone).is_some())?;
    // the key goes with its reason to be; one only not known yet stays
    if matches!(ended, Ended::Removed | Ended::Over) {
        if let Some(s) = sealed {
            s.forget(given::KEY).map_err(|e| format!("the key is not deleted: {e}"))?;
        }
    }
    Ok(ended)
}

async fn signed_out() {
    loop {
        tokio::time::sleep(LOOKS).await;
        #[cfg(target_os = "linux")]
        if limits::signed_out() {
            return;
        }
    }
}

// The person's own game servers, and those of others the unlocked app joined by
// their word: an invitation that comes while locked is asked about first
fn joins_only(keeper: &Keeper, account: Key, games: Arc<Mutex<BTreeSet<NetId>>>) {
    keeper.join_only(Box::new(move |_, of| match of {
        Joining::Thing(h) => {
            h.kind != HostedKind::GameServer || h.owner == account || games.lock().unwrap_or_else(|e| e.into_inner()).contains(&NetId::of("game", h.thing.as_bytes()))
        }
        // these go by the device's own key
        Joining::Org(_) => false,
    }));
}

// what the app writes there later, a yes or its end, is heard without a new start
async fn hears_games(own: Own, keeper: Arc<Keeper>, games: Arc<Mutex<BTreeSet<NetId>>>) {
    loop {
        tokio::time::sleep(LOOKS).await;
        let (own, keeper, games) = (own.clone(), keeper.clone(), games.clone());
        let _ = tokio::task::spawn_blocking(move || {
            // one not read now is read at the next look
            let Ok(new) = Given::read(&own) else { return };
            let had = std::mem::replace(&mut *games.lock().unwrap_or_else(|e| e.into_inner()), new.games.clone());
            if had != new.games {
                keeper.rule_changed();
            }
        })
        .await;
    }
}

// a port of its own where it can: its packets then take the right way at once
// while everything else goes through home (commonty_network::out::closed)
async fn bound(mut c: Config) -> Result<Arc<IrohTransport>, commonty_transport::Error> {
    #[cfg(target_os = "linux")]
    {
        let all = [std::net::IpAddr::from([0; 4]), std::net::IpAddr::from([0u16; 8])];
        let on = |n| Config { bind: all[..n].iter().map(|a| (*a, commonty_network::out::closed::PORT).into()).collect(), ..c.clone() };
        // a system without IPv6 has the first alone
        for n in [2, 1] {
            if let Ok(t) = IrohTransport::bind(on(n)).await {
                return Ok(t);
            }
        }
    }
    c.bind = vec![];
    IrohTransport::bind(c).await
}

fn carried(own: &Own, door: Listener, secret: &[u8; 32], sealed: bool) -> Result<Ended, String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let given = Given::read(own).map_err(|e| format!("what the app gave: {e}"))?;
    // damaged records start nothing: an older chain may name a removed device
    let keeper = Arc::new(Keeper::open_whole(given.signers.clone(), given::records(own).map_err(|e| e.to_string())?, now).map_err(|e| format!("the records: {e}"))?);
    let games = Arc::new(Mutex::new(given.games.clone()));
    joins_only(&keeper, given.mine.account, games.clone());
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("network").enable_all().build().map_err(|e| e.to_string())?;
    let (boxes, trust) = (Roster::new(), NetTrust::new());
    for b in &given.boxes {
        boxes.set(b.at.key, Peer { kind: Kind::Box, name: b.name.clone(), owner: String::new() });
    }
    let mut c = Config::new(*secret, Arc::new(Either { first: boxes, net: trust.clone() }));
    c.alpns = vec![ALPN.to_vec()];
    c.relays = given.relays.clone();
    c.pinned = given.pinned.clone();
    c.relay_token = token(&keeper, &given.mine);
    let t = rt.block_on(bound(c)).map_err(|e| e.to_string())?;
    let key: NodeKey = t.key();
    if let Err(why) = stands(&keeper, &given.mine, &key, now) {
        rt.block_on(t.close());
        return Ok(why);
    }
    let router = Router::new(t.clone());
    trust.set(&router);
    router.set_hints(given.boxes.iter().map(|b| (b.at.key, b.at.clone())).collect());
    rt.spawn(router.clone().serve());
    let joins = Arc::new(Joins::made_by_others());
    joins.open(own.path());
    rt.spawn(joins.keep(router.clone()));
    rt.spawn(hears_games(own.clone(), keeper.clone(), games));
    let (tell, mut told) = tokio::sync::mpsc::channel::<Ended>(1);
    let theirs = own.clone();
    let gone = Mutex::new(());
    let end = move |forget: bool| {
        let _one = gone.lock().unwrap_or_else(|e| e.into_inner());
        if forget && sealed {
            commonty_app_keystore::alone(theirs.path()).ok_or("the key's hardware does not answer")?.forget(given::KEY).map_err(|e| e.to_string())?;
        }
        // not known to be over: a key that stays is started from again
        let _ = tell.try_send(Ended::Unknown);
        Ok(())
    };
    #[cfg(target_os = "linux")]
    let way_out = {
        let w = Arc::new(crate::way_out::WayOut::new(own.clone(), t.clone(), rt.handle().clone()));
        w.again(&given.boxes.iter().map(|b| b.at.clone()).collect::<Vec<_>>());
        w
    };
    door::open(
        door,
        Inside {
            joins: joins.clone(),
            router: router.clone(),
            rt: rt.handle().clone(),
            #[cfg(target_os = "linux")]
            way_out: way_out.clone(),
            #[cfg(target_os = "linux")]
            where_is: Box::new({
                let own = own.clone();
                // as the app last said: it may have moved since this began
                move |k| Given::read(&own).ok()?.boxes.into_iter().find(|b| b.at.key.hex() == k).map(|b| b.at)
            }),
            end: Box::new(end),
        },
    );
    let show = {
        let t = t.clone();
        move |token| {
            let t = t.clone();
            async move { t.set_token(Some(token)).await }
        }
    };
    let to = given.boxes.iter().map(|b| b.at.clone()).collect();
    let ended = rt.block_on(async {
        tokio::select! {
            e = run(t.clone(), router, keeper, given.mine, to, show) => e,
            Some(e) = told.recv() => {
                // its answer is on its way
                tokio::time::sleep(Duration::from_millis(100)).await;
                e
            }
            // its key stays where hardware keeps it, for the next sign-in
            _ = signed_out() => Ended::Unknown,
        }
    });
    // signed out: others may use this computer next. Removed: no box carries
    // it again, and no app is left here to turn it off
    #[cfg(target_os = "linux")]
    if limits::signed_out() || matches!(ended, Ended::Removed) {
        if let Err(e) = way_out.end() {
            eprintln!("internet through home: {e}");
        }
    }
    joins.leave();
    rt.block_on(t.close());
    rt.shutdown_timeout(Duration::from_secs(1));
    Ok(ended)
}
