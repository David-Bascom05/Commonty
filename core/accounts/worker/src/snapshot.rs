// A record's folded state as JSON (orgs.rs): what the Worker keeps of each
// record so a cold start reads it back instead of replaying every change. The
// Worker trusts its own snapshot as it trusts its own stored names log;
// devices never take it, they check the changes themselves.

use crate::orgs::{role_name, rung_name, where_from, where_json, who_from, who_json};
use crate::wire::hex32;
use commonty_accounts_core::access::{Access, Grant, KeySet, Kind, Made, Rung, Team};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::org::{Leaving, Member, Org, Removers, Role, Settings, StorageMode};
use serde_json::{json, Value};

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Family => "family",
        Kind::Work => "work",
        Kind::Personal => "personal",
    }
}

fn made_json(m: &Made) -> Value {
    json!({ "by": hex::encode(m.by), "since": m.since, "sets": m.sets })
}

pub fn to_json(a: &Access) -> Value {
    let s = &a.org.settings;
    json!({
        "kind": kind_name(a.kind),
        "members": a.org.members.iter().map(|m| json!({ "key": hex::encode(m.key), "role": role_name(m.role), "since": m.since })).collect::<Vec<_>>(),
        "orgEpoch": a.org.epoch,
        "storage": match s.storage { StorageMode::Shared => "shared", StorageMode::Owners => "owners" },
        "leaving": match s.leaving { Leaving::Go => "go", Leaving::Stay => "stay" },
        "removers": match s.removers { Removers::Owners => "owners", Removers::OwnersAndAdmins => "ownersAndAdmins" },
        "hidden": s.hidden,
        "teams": a.teams.iter().map(|t| json!({ "id": t.id, "name": hex::encode(&t.name), "people": t.people.iter().map(hex::encode).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "grants": a.grants.iter().map(|g| json!({ "who": who_json(&g.who), "rung": rung_name(g.rung), "at": where_json(&g.at) })).collect::<Vec<_>>(),
        "keys": a.keys.iter().map(|k| json!({ "at": where_json(&k.at), "epoch": k.epoch })).collect::<Vec<_>>(),
        "nextEpoch": a.next_epoch,
        "made": a.made.iter().map(made_json).collect::<Vec<_>>(),
        "madeAll": made_json(&a.made_all),
        "nextTeam": a.next_team,
        "closed": a.closed,
    })
}

fn key(v: &Value) -> Option<Key> {
    hex32(v.as_str()?).ok()
}

fn made_from(v: &Value) -> Option<Made> {
    Some(Made { by: key(&v["by"])?, since: v["since"].as_u64()?, sets: v["sets"].as_u64()? })
}

fn role(s: &str) -> Option<Role> {
    match s {
        "owner" => Some(Role::Owner),
        "admin" => Some(Role::Admin),
        "member" => Some(Role::Member),
        "guest" => Some(Role::Guest),
        _ => None,
    }
}

fn rung(s: &str) -> Option<Rung> {
    match s {
        "read" => Some(Rung::Read),
        "comment" => Some(Rung::Comment),
        "write" => Some(Rung::Write),
        "manage" => Some(Rung::Manage),
        "owner" => Some(Rung::Owner),
        _ => None,
    }
}

pub fn from_json(v: &Value) -> Option<Access> {
    let kind = match v["kind"].as_str()? {
        "family" => Kind::Family,
        "work" => Kind::Work,
        "personal" => Kind::Personal,
        _ => return None,
    };
    let members = v["members"]
        .as_array()?
        .iter()
        .map(|m| Some(Member { key: key(&m["key"])?, role: role(m["role"].as_str()?)?, since: m["since"].as_u64()? }))
        .collect::<Option<Vec<_>>>()?;
    let settings = Settings {
        storage: match v["storage"].as_str()? {
            "shared" => StorageMode::Shared,
            "owners" => StorageMode::Owners,
            _ => return None,
        },
        leaving: match v["leaving"].as_str()? {
            "go" => Leaving::Go,
            "stay" => Leaving::Stay,
            _ => return None,
        },
        removers: match v["removers"].as_str()? {
            "owners" => Removers::Owners,
            "ownersAndAdmins" => Removers::OwnersAndAdmins,
            _ => return None,
        },
        // a snapshot from before hidden apps hides none
        hidden: match v.get("hidden") {
            None => 0,
            Some(h) => u8::try_from(h.as_u64()?).ok().filter(|h| u32::from(*h) < 1u32 << crate::orgs::HIDEABLE.len())?,
        },
    };
    let teams = v["teams"]
        .as_array()?
        .iter()
        .map(|t| {
            Some(Team {
                id: t["id"].as_u64()?,
                name: hex::decode(t["name"].as_str()?).ok()?,
                people: t["people"].as_array()?.iter().map(key).collect::<Option<Vec<_>>>()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let grants = v["grants"]
        .as_array()?
        .iter()
        .map(|g| Some(Grant { who: who_from(&g["who"]).ok()?, rung: rung(g["rung"].as_str()?)?, at: where_from(&g["at"]).ok()? }))
        .collect::<Option<Vec<_>>>()?;
    let keys = v["keys"]
        .as_array()?
        .iter()
        .map(|k| Some(KeySet { at: where_from(&k["at"]).ok()?, epoch: k["epoch"].as_u64()? }))
        .collect::<Option<Vec<_>>>()?;
    Some(Access {
        kind,
        org: Org { members, epoch: v["orgEpoch"].as_u64()?, settings },
        teams,
        grants,
        keys,
        next_epoch: v["nextEpoch"].as_u64()?,
        made: v["made"].as_array()?.iter().map(made_from).collect::<Option<Vec<_>>>()?,
        made_all: made_from(&v["madeAll"])?,
        next_team: v["nextTeam"].as_u64()?,
        closed: v["closed"].as_bool()?,
    })
}
