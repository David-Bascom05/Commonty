// The private networks on this box (docs/design/compute.md, Networking): the
// records they come from are kept here (commonty-network's Keeper) and carried
// by the feed, and their router runs on this box's transport, since storage
// owns the box's iroh endpoint. What the box brings of its own: the users log,
// read from the users service from where the keeper's ends, and the account
// chains its disks hold. Everything else (placements from the control agent
// on the local socket, organisations' access records from members' devices,
// the guests ledger) comes over the feed, and every record is checked by the
// keeper whoever sends it.

use crate::config::BoxConfig as Config;
use crate::wire::unhex32;
use commonty_accounts_worker::wire::Record;
use commonty_network::kept::{self, Keeper, Signers};
use commonty_storage::boxes::{PieceStore, Scoped};
use std::sync::Arc;
use std::time::Duration;

/// The keeper's signers, when the settings name every one of them.
pub fn signers(cfg: &Config) -> Option<Signers> {
    Some(Signers {
        owner: unhex32(cfg.users_owner.as_deref()?)?,
        admins: (!cfg.admin_keys.is_empty()).then(|| cfg.admin_keys.clone())?,
        names: unhex32(cfg.users_names_key.as_deref()?)?,
        controller: unhex32(cfg.control_key.as_deref()?)?,
    })
}

/// The users log from `from` on, as records, a page at a time.
pub fn log_from(agent: &ureq::Agent, base: &str, from: usize) -> Result<Vec<Vec<u8>>, String> {
    let mut out = vec![];
    let mut at = from;
    loop {
        let url = format!("{}/v1/log?from={at}&limit={}", base.trim_end_matches('/'), kept::PAGE);
        let mut r = agent.get(&url).call().map_err(|e| format!("the users service: {e}"))?;
        if r.status().as_u16() != 200 {
            return Err(format!("the users service answered {}", r.status()));
        }
        let body = r.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_slice(&body).map_err(|_| "the users log is not JSON")?;
        let page: Vec<Record> = serde_json::from_value(v["entries"].clone()).map_err(|_| "the users log is not a log")?;
        if page.is_empty() {
            return Ok(out);
        }
        let n = page.len();
        out.extend(page.chunks(kept::PAGE).enumerate().map(|(i, c)| {
            kept::Rec::Log { from: (at + i * kept::PAGE) as u64, records: c.to_vec() }.encode()
        }));
        at += n;
        if out.len() > 100_000 {
            return Ok(out);
        }
    }
}

/// How often a box reads the guests ledger itself (workers/budget's row)
pub const GUESTS_EVERY: Duration = Duration::from_secs(21600);

/// The guests ledger as the users service last signed it, as a record.
pub fn guests(agent: &ureq::Agent, base: &str) -> Result<Vec<u8>, String> {
    let url = format!("{}/v1/guests", base.trim_end_matches('/'));
    let mut r = agent.get(&url).call().map_err(|e| format!("the users service: {e}"))?;
    if r.status().as_u16() != 200 {
        return Err(format!("the users service answered {}", r.status()));
    }
    r.body_mut().with_config().limit(kept::MOST as u64).read_to_vec().map_err(|e| e.to_string())
}

/// The account chains this box holds, as records.
pub fn chains(stores: &[Arc<dyn PieceStore>], owners: &[[u8; 32]]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    for o in owners {
        for s in stores {
            let space = Scoped::new(s.clone(), o);
            if let Ok(b) = space.get(commonty_storage::account::ACCOUNT) {
                if let Ok(a) = commonty_storage::account::Account::decode(&b) {
                    out.push(kept::chain_record(&a));
                    break;
                }
            }
        }
    }
    out
}

/// Brings the box's own records to the feed every `every`: the users log's
/// new pages, then the chains its disks hold. Never returns.
pub fn feed_own(
    hub: Arc<commonty_feed::Hub>,
    keeper: Arc<Keeper>,
    users: String,
    stores: Vec<Arc<dyn PieceStore>>,
    data: std::path::PathBuf,
    every: Duration,
) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut guests_read = None;
    loop {
        match log_from(&agent, &users, keeper.counts().0) {
            Ok(pages) => {
                hub.offer(pages);
            }
            Err(e) => eprintln!("network: the users log, not read: {e}"),
        }
        hub.offer(chains(&stores, &crate::service::spaces(&data)));
        // the guests ledger, signed by the names key: the keeper checks it.
        // Every six hours, as a safety net: a step's new ledger reaches the boxes at
        // once from the device that took it, over the feed
        if guests_read.is_none_or(|t: std::time::Instant| t.elapsed() >= GUESTS_EVERY) {
            match guests(&agent, &users) {
                Ok(r) => {
                    hub.offer(vec![r]);
                    guests_read = Some(std::time::Instant::now());
                }
                Err(e) => eprintln!("network: the guests ledger, not read: {e}"),
            }
        }
        std::thread::sleep(every);
    }
}
