// A box's storage alerts as JSON (`commonty-storage-box status --json`), for
// the box report: what its last repair round found missing, and what the
// owners' devices said of history and ratios in their signed health records
// (commonty_storage::health). Numbers only, summed over the owners it serves:
// nothing names an owner or a file.
use crate::config::BoxConfig;
use crate::service::signers_in;
use crate::wire::{now, Key};
use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::health::{Health, HEALTH};
use commonty_storage::repair::Report;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

// thresholds the alerts use (the device's own status warns at the same history ones)
pub const HISTORY_ALERT_BYTES: u64 = commonty_storage::client::HISTORY_ALERT_BYTES;
pub const HISTORY_ALERT_PERCENT: u64 = commonty_storage::client::HISTORY_ALERT_PERCENT;
// a health record older than this is reported stale
pub const HEALTH_STALE_AFTER: u64 = 7 * 86_400;
// a last round older than this many repair periods is reported stale
pub const ROUNDS_STALE: u64 = 3;
// a box with no peers keeps the only copy of everything it stores
pub const LIST_STALE: &str = "the storage Worker's list of boxes not heard for a day: no other box is reached for repair";

pub const ONE_COPY: &str =
    "ONE COPY ONLY: this is the only box storing, no redundancy; losing this box or its disk loses the files";

// where the server keeps its last round, beside its key
pub fn last_round_path(cfg: &BoxConfig) -> PathBuf {
    cfg.key_file.with_file_name("last-round.json")
}

pub fn round_json(at: u64, r: &Report) -> Value {
    json!({
        "at": at,
        "stripes": r.stripes,
        "missing_pieces": r.missing_pieces,
        "short_stripes": r.short_stripes,
        "no_room": r.no_room,
        "stuck": r.stuck,
        "waiting": r.waiting,
        "scrub_pending": r.scrub_pending,
        "bad_pieces": r.bad_pieces,
        "rebuilt": r.rebuilt,
        "behind": r.behind,
        "relay_only": r.relay_only,
    })
}

// the last round, written whole (a reader never sees half)
pub fn save_round(cfg: &BoxConfig, at: u64, r: &Report) -> std::io::Result<()> {
    let path = last_round_path(cfg);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, round_json(at, r).to_string())?;
    std::fs::rename(&tmp, &path)
}

// repair behind, and why when boxes can be reached by the Cloudflare relay
// alone, which carries few pieces a day (relay_budget.rs)
pub fn behind_words(behind: usize, by_relay: &[&str]) -> String {
    match by_relay {
        [] => format!("{behind} piece(s) of boxes gone not rebuilt yet"),
        by => format!("{behind} piece(s) of boxes gone not rebuilt yet: only the relay reaches {}, a few pieces a day", by.join(", ")),
    }
}

fn num(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

// The status of a box serving `owners` from `store`, with its last round
// (None before the first), at time `t`.
pub fn status(
    cfg: &BoxConfig,
    store: Arc<dyn PieceStore>,
    owners: &[Key],
    round: Option<Value>,
    t: u64,
) -> Value {
    let mut alerts: Vec<String> = Vec::new();
    let (mut history, mut current, mut under, mut owner_missing) = (0u64, 0u64, 0u64, 0u64);
    let (mut reported, mut stale) = (0u64, 0u64);
    let mut worst_percent = 0u64;
    for o in owners {
        let space = Scoped::new(store.clone(), o);
        let signers = signers_in(&space, o);
        let Some(h) = space
            .get(HEALTH)
            .ok()
            .and_then(|b| Health::decode(&b).ok())
            .filter(|h| h.valid(&signers))
        else {
            continue;
        };
        reported += 1;
        if t.saturating_sub(h.at) > HEALTH_STALE_AFTER {
            stale += 1;
        }
        history = history.saturating_add(h.history_bytes);
        current = current.saturating_add(h.current_bytes);
        under = under.saturating_add(h.under_target_files);
        owner_missing = owner_missing.saturating_add(h.missing_pieces);
        if h.history_bytes >= HISTORY_ALERT_BYTES {
            worst_percent = worst_percent.max(h.history_percent());
        }
    }
    let share = if history.saturating_add(current) == 0 {
        0.0
    } else {
        history as f64 / (history as f64 + current as f64)
    };
    let missing = round
        .as_ref()
        .map_or(0, |r| num(r, "missing_pieces"))
        .max(owner_missing);
    let no_room = round.as_ref().map_or(0, |r| num(r, "no_room"));
    if missing > 0 {
        alerts.push(format!("{missing} piece(s) missing"));
    }
    if no_room > 0 {
        alerts.push(format!(
            "{no_room} piece(s) have no box with room to be rebuilt on"
        ));
    }
    let behind = round.as_ref().map_or(0, |r| num(r, "behind"));
    if behind > 0 {
        let by: Vec<&str> = round.iter().flat_map(|r| r["relay_only"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
        alerts.push(behind_words(behind as usize, &by));
    }
    if under > 0 {
        alerts.push(format!("{under} file(s) stored below their ratio"));
    }
    if worst_percent >= HISTORY_ALERT_PERCENT {
        alerts.push(format!(
            "history takes a lot of room: {worst_percent}% of an owner's files"
        ));
    }
    let round_stale = match &round {
        None => true,
        Some(r) => t.saturating_sub(num(r, "at")) > cfg.repair_every.max(1) * ROUNDS_STALE,
    };
    if round_stale {
        alerts.push("no recent repair round".into());
    }
    if stale > 0 {
        alerts.push(format!("{stale} owner(s) have not synced for a week"));
    }
    // no other box to place pieces on or rebuild from: said every time, not
    // only once files fall below their ratio
    // with a Worker, the other boxes are the ones its signed list names
    // (listed.rs), while this box heard that list within a day
    let mut listed_others = 0;
    if let (Ok(Some(wk)), Some(dir)) = (cfg.worker_key(), cfg.key_file.parent()) {
        let (stale, others) = crate::listed::kept_status(&dir.join(crate::listed::FILE), &wk, &cfg.name, t);
        if stale {
            alerts.push(LIST_STALE.into());
        }
        listed_others = others;
    }
    if cfg.peers.is_empty() && listed_others == 0 {
        alerts.push(ONE_COPY.into());
    }
    // copies across homes (copies.rs): a service of this box's short of its
    // copies or with every copy in one home, as the box itself works it out
    if let Some(dir) = cfg.key_file.parent() {
        let copies: Value = std::fs::read(dir.join(crate::replica::STATUS))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let placement = &copies["placement"];
        for f in placement["fleet"].as_array().into_iter().flatten().filter(|f| f["runs"] == json!(true)) {
            if let Some(why) = f["reduced"].as_str() {
                alerts.push(format!("{}: {why}", f["name"].as_str().unwrap_or("a service")));
            }
        }
        for m in placement["member"].as_array().into_iter().flatten() {
            if let Some(why) = m["reduced"].as_str() {
                alerts.push(format!("a member's service: {why}"));
            }
        }
    }
    json!({
        "box": cfg.name,
        "at": t,
        "round": round,
        "missing_pieces": missing,
        "unplaceable_pieces": no_room,
        "behind_pieces": behind,
        "under_target_files": under,
        "history_bytes": history,
        "history_share": share,
        "owners_reported": reported,
        "owners_served": owners.len(),
        "boxes": cfg.peers.len() + 1,
        "thresholds": {
            "missing_pieces": 1,
            "unplaceable_pieces": 1,
            "under_target_files": 1,
            "history_bytes": HISTORY_ALERT_BYTES,
            "history_share": HISTORY_ALERT_PERCENT as f64 / 100.0,
            "health_stale_after": HEALTH_STALE_AFTER,
            "round_stale_after": cfg.repair_every.max(1) * ROUNDS_STALE,
        },
        "alerts": alerts,
    })
}

pub fn read_round(cfg: &BoxConfig) -> Option<Value> {
    let text = std::fs::read_to_string(last_round_path(cfg)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn now_status(cfg: &BoxConfig, store: Arc<dyn PieceStore>, owners: &[Key]) -> Value {
    status(cfg, store, owners, read_round(cfg), now())
}
