//! A restore test on a machine that holds nothing (docs/design/storage.md,
//! Testing a restore): the fleet's boxes, reached with the recovery key's own
//! signature alone, and the scheduled run over them.
use crate::arbiter::{fleet_boxes, FleetBox, Worker};
use crate::config::place_id;
use crate::link::{roster_of, Link};
use crate::relay_budget::{background, global, Caps, Urgency};
use crate::remote::{fleet_routes, RemoteStore};
use crate::removed::UsersLog;
use crate::wire::{now, unhex32, Key};
use commonty_storage::account::Account;
use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::keys::{KeySigner, Keys};
use commonty_storage::restore::{restore, Amount, Ask, Outcome, Places};
use commonty_storage_core::disks::disk_place;
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{RelaySpec, Roster, Transport};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

/// What one scheduled run may send through the Cloudflare relay, at the most:
/// 1% of the free plan's 100,000 requests a day, so 1% of each of the two
/// kinds a frame is
pub const RUN: Caps = Caps { minute: 1000, day: 1000 };

/// The boxes of a fleet as the recovery key reaches them, while this is held
pub struct Bare {
    pub places: Places,
    rt: Option<tokio::runtime::Runtime>,
    link: Option<(Arc<Link>, Arc<IrohTransport>)>,
}

impl Drop for Bare {
    fn drop(&mut self) {
        if let (Some(rt), Some((link, endpoint))) = (self.rt.take(), self.link.take()) {
            link.clear();
            let _ = rt.block_on(async { tokio::time::timeout(Duration::from_secs(2), endpoint.close()).await });
            drop(endpoint);
            rt.shutdown_background();
        }
    }
}

/// Every disk of every box the storage Worker at `url` signed with `worker`.
/// Where each answers is the boxes' own word (the reach book). A box is tried
/// directly, then through our boxes' relays, and through Cloudflare's last;
/// one that answers nowhere is among the places all the same, for the test to
/// name. Called from a plain thread, not a runtime's. It stops at its next
/// step once `still` says no.
pub fn find(keys: &Keys, account: &Key, url: &str, worker: &Key, still: &dyn Fn() -> bool) -> Result<Bare, String> {
    let go_on = || if still() { Ok(()) } else { Err("stopped".to_string()) };
    let signer: Arc<dyn KeySigner> = Arc::new(keys.signer().clone());
    let service = Worker::new(url, signer.clone());
    let mut boxes = service.boxes_signed(worker).or_else(|_| fleet_boxes(url, worker))?;
    if boxes.is_empty() {
        return Err("the storage service names no box".into());
    }
    let listed: Vec<Key> = boxes.iter().map(|b| b.key).collect();
    let store = |b: &FleetBox, via: &[String]| {
        RemoteStore::new(b.key, signer.clone(), fleet_routes(&b.key, &b.addrs, url, via)).urgency(Urgency::Background)
    };
    go_on()?;
    let book = boxes.iter().take_while(|_| still()).find_map(|b| crate::reach::ask(&store(b, &[]), worker).ok());
    if let Some(mut book) = book {
        book.keep_only(&listed);
        book.apply(&mut boxes);
    }
    let relays: Vec<RelaySpec> = boxes.iter().filter_map(|b| b.relay.as_ref().filter(|r| r.ok).map(|r| r.spec.clone())).collect();
    let via: Vec<String> = relays.iter().map(|r| r.url.clone()).collect();

    go_on()?;
    // our relays let in who shows the account's chain; without it the other
    // ways are left
    let token = service.account_now().ok().and_then(|all| {
        all.into_iter().find(|b| Account::decode(b).is_ok_and(|a| a.owner == *account)).map(|b| crate::relay_gate::token(&b))
    });
    go_on()?;
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
    let roster = Roster::new();
    roster.replace(roster_of(&boxes.iter().map(|b| (b.name.clone(), b.key)).collect::<Vec<_>>()));
    let mut c = Config::new(keys.signer().to_bytes(), roster);
    c.pinned = relays;
    c.relay_token = token;
    // with no transport the other ways are left
    let link = rt.block_on(IrohTransport::bind(c)).ok().map(|endpoint| {
        let link = Link::new(rt.handle().clone());
        link.set(endpoint.clone());
        (link, endpoint)
    });

    let reach = |b: &FleetBox, disk: u64| {
        let s = store(b, &via).on_disk(disk);
        match &link {
            Some((l, _)) => s.with_link(l.clone()),
            None => s,
        }
    };
    let mut places = Places::new();
    std::thread::scope(|scope| {
        let asked: Vec<_> = boxes
            .iter()
            .map(|b| {
                let first = reach(b, 0);
                (b, scope.spawn(move || {
                    let more = first.disks().unwrap_or_default();
                    (first, more)
                }))
            })
            .collect();
        for (b, t) in asked {
            let (first, more) = t.join().unwrap_or_else(|_| (reach(b, 0), vec![]));
            let base = place_id(&b.key);
            places.insert(base, Arc::new(Scoped::new(Arc::new(first), account)) as Arc<dyn PieceStore>);
            for (disk, ..) in more {
                places.insert(disk_place(base, disk), Arc::new(Scoped::new(Arc::new(reach(b, disk)), account)));
            }
        }
    });
    Ok(Bare { places, rt: Some(rt), link })
}

/// Where a fleet's services are and whose word counts there (fleet.json)
pub struct Fleet {
    pub storage: String,
    pub storage_key: Key,
    pub users: String,
    pub users_owner: Key,
    pub admins: Vec<String>,
}

impl Fleet {
    pub fn parse(text: &str) -> Option<Fleet> {
        let v: Value = serde_json::from_str(text).ok()?;
        let word = |k: &str| v[k].as_str().map(str::to_string);
        Some(Fleet {
            storage: word("storageUrl")?,
            storage_key: unhex32(v["storageWorkerKey"].as_str()?)?,
            users: word("usersUrl")?,
            users_owner: unhex32(v["usersOwner"].as_str()?)?,
            admins: v["adminKeys"].as_array()?.iter().map(|k| k.as_str().map(str::to_string)).collect::<Option<_>>()?,
        })
    }
}

/// The scheduled run: everything the test account has, brought back and
/// compared. What to print, fit for a log anyone may read, and whether all is
/// good. The key of any account but a declared test account is refused before
/// a box is asked anything.
pub fn scheduled(fleet: &Fleet, keys: &Keys) -> (Vec<String>, bool) {
    let stopped = |why: &str| (vec![format!("NOT TESTED: {why}")], false);
    let account = match UsersLog::new(&fleet.users, fleet.users_owner, fleet.admins.clone()).of_root(&keys.owner()) {
        Err(_) => return stopped("the users log cannot be read or does not check out"),
        Ok(None) => return stopped("wrong key: it is no account's recovery key"),
        Ok(Some((_, kind))) if kind != Some("test") => return stopped("the key is not a test account's"),
        Ok(Some((account, _))) => account,
    };
    // printed only as this: what went wrong may name an address
    let Ok(bare) = find(keys, &account, &fleet.storage, &fleet.storage_key, &|| true) else {
        return stopped("the storage service does not give the fleet's boxes");
    };
    let ask = Ask { key: keys, account: Some(account), places: &bare.places, known: Default::default(), amount: Amount::Everything, now: now() };
    let (mut lines, good) = match background(|| restore(&ask)) {
        Ok(r) => (r.lines(), r.outcome() == Outcome::Good),
        Err(stop) => stopped(&stop.to_string()),
    };
    let (sent, held) = global().counts();
    lines.push(format!("Cloudflare relay: {sent} requests of {} a run may send", global().caps().day));
    if held > 0 {
        let why = if global().quiet(now()) { "the fleet is saving Cloudflare's day" } else { "this run's share is spent, or Cloudflare refused" };
        lines.push(format!("{held} requests were not sent ({why}): a box said not to answer may only not have been asked"));
    }
    (lines, good)
}
