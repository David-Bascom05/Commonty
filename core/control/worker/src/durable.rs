//! Immutable normalized records plus one atomic manifest commit. Staged records
//! are invisible until publication; crash recovery never chooses "latest row".
//! The storage adapter must make `publish` atomic and durable before reply IO.
use crate::{engine::Engine, wire::digest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
const TABLES: &[&str] = &[
    "state.nodes",
    "fleet.boxes",
    "fleet.codes",
    "fleet.admin_keys",
    "fleet.admin_sequences",
    "fleet.guesses",
    "state.services",
    "state.resources",
    "state.assignments",
    "state.jobs",
    "state.queued",
    "state.interruptions",
    "quota.buckets",
    "quota.holds",
    "challenges.pending",
    "replay",
    "releases.admitted",
    "releases.history",
    "receiver.fences",
    "receiver.commits",
    "resources.resources",
    "resources.grants",
    "resources.admin_sequences",
    "jobs.mail",
    "jobs.public",
    "jobs.reports",
];
/// Tables added after the first deploys: a manifest from before has none of
/// them, and they start empty
const ADDED: &[&str] = &["jobs.mail", "jobs.public", "jobs.reports"];
pub trait Store {
    fn root(&self) -> Result<Option<String>, String>;
    fn read(&self, hash: &str) -> Result<Option<String>, String>;
    fn stage(&mut self, hash: &str, value: &str) -> Result<(), String>;
    fn publish(&mut self, manifest: &str) -> Result<(), String>;
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub metadata: String,
    pub tables: BTreeMap<String, BTreeMap<String, String>>,
    pub outbox: Vec<String>,
}
fn at_mut<'a>(value: &'a mut Value, path: &str) -> Result<&'a mut Value, String> {
    let mut place = value;
    for part in path.split('.') {
        place = place
            .get_mut(part)
            .ok_or("missing normalized state field")?;
    }
    Ok(place)
}
fn stage(store: &mut impl Store, value: &Value) -> Result<String, String> {
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    if text.len() > 256 * 1024 {
        return Err("normalized record too large".into());
    }
    let hash = digest(text.as_bytes());
    store.stage(&hash, &text)?;
    Ok(hash)
}
fn read(store: &impl Store, hash: &str) -> Result<Value, String> {
    let text = store
        .read(hash)?
        .ok_or("committed record missing; restore requires recovery epoch")?;
    if text.len() > 256 * 1024 || digest(text.as_bytes()) != hash {
        return Err("committed record corrupt".into());
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
pub fn save(store: &mut impl Store, engine: &Engine) -> Result<(), String> {
    engine.state.check_invariants()?;
    let mut value = serde_json::to_value(engine).map_err(|e| e.to_string())?;
    let mut manifest = Manifest {
        schema: 2,
        metadata: String::new(),
        tables: BTreeMap::new(),
        outbox: Vec::new(),
    };
    for table in TABLES {
        let entries = at_mut(&mut value, table)?
            .as_object_mut()
            .ok_or("normalized table encoding")?;
        let mut records = BTreeMap::new();
        for (key, record) in entries.iter() {
            records.insert(key.clone(), stage(store, record)?);
        }
        entries.clear();
        manifest.tables.insert((*table).into(), records);
    }
    let outbox = at_mut(&mut value, "state.outbox")?
        .as_array_mut()
        .ok_or("outbox encoding")?;
    for event in outbox.iter() {
        manifest.outbox.push(stage(store, event)?);
    }
    outbox.clear();
    manifest.metadata = stage(store, &value)?;
    let root = serde_json::to_string(&manifest).map_err(|e| e.to_string())?;
    if root.len() > 1024 * 1024 {
        return Err("manifest capacity; coordination waits".into());
    }
    store.publish(&root)
}
pub fn load(store: &impl Store) -> Result<Option<Engine>, String> {
    let Some(root) = store.root()? else {
        return Ok(None);
    };
    if root.len() > 1024 * 1024 {
        return Err("manifest bounds".into());
    }
    let manifest: Manifest = serde_json::from_str(&root).map_err(|e| e.to_string())?;
    if manifest.schema != 2
        || manifest.tables.len() > TABLES.len()
        || manifest.tables.keys().any(|t| !TABLES.contains(&t.as_str()))
        || manifest.outbox.len() > 4096
    {
        return Err("unsupported manifest schema".into());
    }
    let mut value = read(store, &manifest.metadata)?;
    let empty = BTreeMap::new();
    for table in TABLES {
        let records = match manifest.tables.get(*table) {
            Some(r) => r,
            None if ADDED.contains(table) => {
                // a manifest from before the table: its place made, empty
                let (parent, leaf) = table.rsplit_once('.').ok_or("table path")?;
                let p = value
                    .as_object_mut()
                    .ok_or("metadata encoding")?
                    .entry(parent.to_string())
                    .or_insert_with(|| serde_json::json!({}));
                p.as_object_mut()
                    .ok_or("metadata encoding")?
                    .entry(leaf.to_string())
                    .or_insert_with(|| serde_json::json!({}));
                &empty
            }
            None => return Err("normalized table absent".into()),
        };
        if records.len() > 16384 {
            return Err("normalized table bounds".into());
        }
        let entries = at_mut(&mut value, table)?
            .as_object_mut()
            .ok_or("normalized metadata encoding")?;
        if !entries.is_empty() {
            return Err("ambiguous normalized table".into());
        }
        for (key, hash) in records {
            entries.insert(key.clone(), read(store, hash)?);
        }
    }
    let outbox = at_mut(&mut value, "state.outbox")?
        .as_array_mut()
        .ok_or("outbox metadata")?;
    if !outbox.is_empty() {
        return Err("ambiguous outbox".into());
    }
    for hash in &manifest.outbox {
        outbox.push(read(store, hash)?);
    }
    let engine: Engine = serde_json::from_value(value).map_err(|e| e.to_string())?;
    engine.state.check_invariants()?;
    Ok(Some(engine))
}
