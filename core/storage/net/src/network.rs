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
    log_from_after(agent, base, from).map_err(|e| e.0)
}

// the same, with the Retry-After of a refusal
fn log_from_after(agent: &ureq::Agent, base: &str, from: usize) -> Result<Vec<Vec<u8>>, crate::removed::Failed> {
    let mut out = vec![];
    let mut signed = None;
    let mut at = from;
    loop {
        let url = format!("{}/v1/log?from={at}&limit={}", base.trim_end_matches('/'), kept::PAGE);
        let mut r = agent.get(&url).call().map_err(|e| (format!("the users service: {e}"), None))?;
        if r.status().as_u16() != 200 {
            return Err((format!("the users service answered {}", r.status()), crate::backoff::retry_after(&r)));
        }
        let body = r.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(|e| (e.to_string(), None))?;
        let v: serde_json::Value = serde_json::from_slice(&body).map_err(|_| ("the users log is not JSON".to_string(), None))?;
        let page: Vec<Record> = serde_json::from_value(v["entries"].clone()).map_err(|_| ("the users log is not a log".to_string(), None))?;
        // the head the Worker signed: a keeper counts the records up to it
        if let Ok(head) = serde_json::from_value::<commonty_accounts_worker::wire::SignedHead>(v["signed"].clone()) {
            signed = Some(kept::Rec::Head { head }.encode());
        }
        if page.is_empty() {
            out.extend(signed);
            return Ok(out);
        }
        let n = page.len();
        out.extend(page.chunks(kept::PAGE).enumerate().map(|(i, c)| {
            kept::Rec::Log { from: (at + i * kept::PAGE) as u64, records: c.to_vec() }.encode()
        }));
        at += n;
        if out.len() > 100_000 {
            out.extend(signed);
            return Ok(out);
        }
    }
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
    // a failed read waits as the backoff says, never less than `every`
    let backoff = crate::backoff::Backoff::new();
    loop {
        let now = crate::wire::now();
        match log_from_after(&agent, &users, keeper.counts().0) {
            Ok(pages) => {
                backoff.ok();
                hub.offer(pages);
            }
            Err((e, after)) => {
                let wait = backoff.failed(now, after);
                eprintln!("network: the users log, not read: {e} (asked again in {wait} s)");
            }
        }
        hub.offer(chains(&stores, &crate::service::spaces(&data)));
        std::thread::sleep(every.max(backoff.sleep_for(now)));
    }
}
