//! Root-only ZFS snapshot custodian. Snapshot age is never deletion authority.
use commonty_storage::{boxes::atomic_write, retention_lifecycle::{snapshot_release_safe_paced,ReadPacer}, time_evidence::Policy};
use commonty_storage_net::config::BoxConfig;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::{Path, PathBuf}, process::Command};
const PREFIX: &str = "commonty-retained-";
const HOLD: &str = "commonty:retention";
const STATE: &str = "/var/lib/commonty-retention-snapshots";
fn read_bounded(path:impl AsRef<Path>)->io::Result<Vec<u8>>{commonty_storage::retention::read_metadata_paced(path.as_ref(),&mut |_|{})}
fn bad(s: impl ToString) -> io::Error { io::Error::other(s.to_string()) }
fn zfs(args: &[&str]) -> io::Result<String> {bounded("zfs",args,std::time::Duration::from_secs(10),16*1024*1024)}
/// A stalled or verbose command is killed and fails closed; holds stay authoritative.
fn bounded(program:&str,args:&[&str],budget:std::time::Duration,output_limit:u64) -> io::Result<String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child=Command::new(program).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    fn read_output(mut reader:impl Read,limit:u64)->io::Result<Vec<u8>> {let mut out=Vec::new();(&mut reader).take(limit+1).read_to_end(&mut out)?;if out.len() as u64>limit{io::copy(&mut reader,&mut io::sink())?;return Err(bad("ZFS output budget exceeded"));}Ok(out)}
    let stdout=child.stdout.take().unwrap();let stderr=child.stderr.take().unwrap();
    let out=std::thread::spawn(move||read_output(stdout,output_limit));let err=std::thread::spawn(move||read_output(stderr,64*1024));
    let deadline=std::time::Instant::now()+budget;
    let status=loop {match child.try_wait(){Ok(Some(status))=>break status,Ok(None)=>{},Err(error)=>{let _=child.kill();let _=child.wait();let _=out.join();let _=err.join();return Err(error);}}if std::time::Instant::now()>=deadline{let _=child.kill();let _=child.wait();drop((out,err));return Err(io::Error::new(io::ErrorKind::TimedOut,"ZFS command exceeded 10-second budget; snapshot holds remain authoritative"));}std::thread::sleep(std::time::Duration::from_millis(10));};
    let out=out.join().map_err(|_|bad("ZFS output worker failed"))??;let err=err.join().map_err(|_|bad("ZFS error worker failed"))??;
    if !status.success(){return Err(bad(String::from_utf8_lossy(&err)));}String::from_utf8(out).map_err(bad)
}
#[derive(Clone,Serialize, Deserialize)]
struct Inventory {
    dataset:String,roots:Vec<PathBuf>,#[serde(default)] dataset_guid:u64,#[serde(default)] snapshot_guid:u64,
    #[serde(default)] ledger_generations:BTreeMap<PathBuf,Vec<u8>>,#[serde(default)] capture_generations:BTreeMap<PathBuf,Vec<u8>>,
}
#[derive(Serialize,Deserialize)]
struct Pending {snapshot:String,inventory:Inventory}
fn guid(name:&str)->io::Result<u64>{zfs(&["get","-Hp","-o","value","guid",name])?.trim().parse().map_err(bad)}
fn identify(inventory:&mut Inventory,mount:&Path,snapshot:&str)->io::Result<()> {
    let dataset_guid=guid(&inventory.dataset)?;let snapshot_guid=guid(snapshot)?;
    if inventory.dataset_guid!=0 && inventory.dataset_guid!=dataset_guid || inventory.snapshot_guid!=0 && inventory.snapshot_guid!=snapshot_guid{return Err(bad("immutable dataset/snapshot GUID changed"));}
    inventory.dataset_guid=dataset_guid;inventory.snapshot_guid=snapshot_guid;
    let snapshot_view=view(mount,snapshot)?;
    for root in &inventory.roots {
        if !inventory.ledger_generations.contains_key(root){inventory.ledger_generations.insert(root.clone(),super::retention_custodian::root_generation(&mount.join(root))?);}
        if !inventory.capture_generations.contains_key(root){let bytes=match read_bounded(snapshot_view.join(root).join(".retained-v1/pin-generation")){Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::NotFound=>vec![],Err(e)=>return Err(e)};inventory.capture_generations.insert(root.clone(),bytes);}
    }Ok(())
}
fn memo_binding(inventory:&Inventory,mount:&Path,snapshot:&str,root:&Path)->io::Result<super::retention_custodian::MemoBinding>{
    Ok(super::retention_custodian::MemoBinding{view:view(mount,snapshot)?.join(root),dataset_guid:inventory.dataset_guid,snapshot_guid:inventory.snapshot_guid,ledger_generation:inventory.ledger_generations.get(root).cloned().ok_or_else(||bad("missing checkpoint ledger generation"))?,capture_generation:inventory.capture_generations.get(root).cloned().ok_or_else(||bad("missing capture generation"))?})
}
fn key(snapshot: &str) -> String { blake3::hash(snapshot.as_bytes()).to_hex().to_string() }
fn view(mount: &Path, snapshot: &str) -> io::Result<PathBuf> {
    let (_, name) = snapshot.split_once('@').ok_or_else(||bad("invalid snapshot name"))?;
    Ok(mount.join(".zfs/snapshot").join(name))
}
// These named snapshots promise coverage of the immutable registered store
// scope only. Unrelated files on the same dataset are outside this promise.
pub fn run(cfg: &BoxConfig) -> io::Result<()> {
    {let _root_lock=super::retention_custodian::lock()?;super::retention_custodian::refresh_retirements(cfg)?;}
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(STATE)?; fs::set_permissions(STATE, fs::Permissions::from_mode(0o755))?;
    // systemd also serializes the oneshot. The file lock covers manual runs.
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(Path::new(STATE).join("maintenance-lock"))?;
    let _lock = commonty_storage::boxes::exclusive_file_lock(lock)?;
    atomic_write(Path::new(STATE),"status",b"in-progress",None)?;
    fs::set_permissions(Path::new(STATE).join("status"),fs::Permissions::from_mode(0o644))?;
    let datasets = zfs(&["list", "-H", "-o", "name,mountpoint", "-t", "filesystem"])?;
    let datasets: Vec<_> = datasets.lines().filter_map(|l| l.split_once('\t')).filter(|(_,m)|m.starts_with('/')).collect();
    let mut selected: BTreeMap<String,(PathBuf,Vec<PathBuf>)> = BTreeMap::new();
    for root in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {
        if !root.exists() { continue; }
        let root = fs::canonicalize(root)?;
        let (dataset,mount) = datasets.iter().filter(|(_,m)|root.starts_with(m)).max_by_key(|(_,m)|m.len()).ok_or_else(||bad(format!("{} has no ZFS snapshot boundary", root.display())))?;
        let relative = root.strip_prefix(mount).map_err(bad)?.to_path_buf();
        selected.entry(dataset.to_string()).or_insert_with(||(PathBuf::from(mount),vec![])).1.push(relative);
    }
    let policy = cfg.retention_time_policy.clone().unwrap_or_else(Policy::public_default);
    let mut usage = BTreeMap::new();
    let mut any_pending=false;
    let mut kept_sizes=std::collections::BTreeSet::new();let mut complete_listing=true;
    let mut reader_budget=ReadPacer::new(10*1024*1024);
    let mut pace=|bytes:usize|reader_budget.charge(bytes);

    for (dataset,(mount,mut roots)) in selected {
        roots.sort(); roots.dedup();
        let old = zfs(&["list","-H","-o","name","-t","snapshot","-r",&dataset])?;
        let prefix = format!("{dataset}@{PREFIX}");
        let old: Vec<_> = old.lines().filter(|name| name.starts_with(&prefix)).map(str::to_owned).collect();
        let pending_path=format!("pending-maintenance/{}",key(&dataset));
        let (name,inventory)=match read_bounded(Path::new(STATE).join(&pending_path)) {
            Ok(bytes)=>{
                let mut pending:Pending=serde_json::from_slice(&bytes).map_err(bad)?;
                if pending.inventory.dataset!=dataset || pending.inventory.roots!=roots{return Err(bad("pending snapshot scope changed; preserving held checkpoint"));}
                identify(&mut pending.inventory,&mount,&pending.snapshot)?;ensure_hold(&pending.snapshot)?;
                (pending.snapshot,pending.inventory)
            },
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{
                let _root_lock=super::retention_custodian::lock()?;
                let snapshot_lock=fs::OpenOptions::new().create(true).truncate(false).write(true).open(Path::new(STATE).join("lock"))?;
                let _snapshot_lock=commonty_storage::boxes::exclusive_file_lock(snapshot_lock)?;
                let mut random=[0;16];getrandom::getrandom(&mut random).map_err(bad)?;let name=format!("{prefix}{}",hex::encode(random));
                zfs(&["snapshot",&name])?;ensure_hold(&name)?;
                let mut inventory=Inventory{dataset:dataset.clone(),roots:roots.clone(),dataset_guid:0,snapshot_guid:0,ledger_generations:BTreeMap::new(),capture_generations:BTreeMap::new()};identify(&mut inventory,&mount,&name)?;
                atomic_write(Path::new(STATE),&key(&name),&serde_json::to_vec(&inventory).map_err(bad)?,None)?;
                atomic_write(Path::new(STATE),&pending_path,&serde_json::to_vec(&Pending{snapshot:name.clone(),inventory:inventory.clone()}).map_err(bad)?,None)?;
                (name,inventory)
            },Err(e)=>return Err(e),
        };
        let current=view(&mount,&name)?;
        let coverage_deadline=std::time::Instant::now()+std::time::Duration::from_secs(30);
        let mut coverage_complete=true;
        for root in &roots {
            let mut complete=false;
            for _ in 0..64 {
                let _root_lock=super::retention_custodian::lock()?;
                complete=super::retention_custodian::observe_coverage_resumable(&mount.join(root),memo_binding(&inventory,&mount,&name,root)?)?;
                if complete || std::time::Instant::now()>=coverage_deadline{break;}
            }
            coverage_complete&=complete;
        }
        if !coverage_complete {any_pending=true;complete_listing=false;continue;}
        let cursor_path=format!("cleanup-cursors/{}",key(&dataset));
        let cursor=fs::read_to_string(Path::new(STATE).join(&cursor_path)).unwrap_or_default();
        let mut candidates:Vec<_>=old.into_iter().filter(|old|old!=&name).collect();candidates.sort();
        let split=candidates.partition_point(|name|name<=&cursor);candidates.rotate_left(split);
        // At most two older snapshots per pass, not one full scrub per retained
        // history entry. A cursor makes blocked candidates fair across passes.
        let mut audit_pending=false;
        for previous in candidates.into_iter().take(2) {
            let result = (|| -> io::Result<()> {
                let bytes = read_bounded(Path::new(STATE).join(key(&previous)))?;
                let mut previous_inventory: Inventory = serde_json::from_slice(&bytes).map_err(bad)?;
                if previous_inventory.dataset != dataset || previous_inventory.roots != roots { return Err(bad("snapshot scope changed; retaining previous inventory")); }
                identify(&mut previous_inventory,&mount,&previous)?;
                atomic_write(Path::new(STATE),&key(&previous),&serde_json::to_vec(&previous_inventory).map_err(bad)?,None)?;
                let source = view(&mount,&previous)?;
                ensure_hold(&previous)?;
                for root in &roots {let mut verifier=super::retention_custodian::snapshot_verifier(&mount.join(root),vec![memo_binding(&previous_inventory,&mount,&previous,root)?,memo_binding(&inventory,&mount,&name,root)?])?;let safe=snapshot_release_safe_paced(&source.join(root),&current.join(root),std::slice::from_ref(&policy),&mut verifier,&mut pace)?;verifier.flush()?;if !safe{return Err(bad("snapshot contains uncovered, unexpired storage"));}}
                let mut root_checks=Vec::new();
                for root in &roots {root_checks.push((root,super::retention_custodian::prepare_release_resumable(cfg,&mount.join(root),&source.join(root),&current.join(root),vec![memo_binding(&previous_inventory,&mount,&previous,root)?,memo_binding(&inventory,&mount,&name,root)?],&mut pace)?));}
                let _root_lock=super::retention_custodian::lock()?;
                for (root,check) in root_checks {if !super::retention_custodian::release_prepared(cfg,&mount.join(root),&check)? {return Err(bad("root snapshot interval remains protected"));}}
                // Reassert the replacement hold at the final mutation boundary.
                ensure_hold(&name)?;
                if guid(&name)?!=inventory.snapshot_guid || guid(&previous)?!=previous_inventory.snapshot_guid{return Err(bad("snapshot GUID changed before release"));}
                zfs(&["release",HOLD,&previous])?;
                // A failed destroy is safe: the next invocation adopts the hold.
                zfs(&["destroy",&previous])?;
                fs::remove_file(Path::new(STATE).join(key(&previous)))?;
                drop(_root_lock);
                for root in &roots{super::retention_custodian::queue_checkpoint_gc(&mount.join(root),&source.join(root))?;}
                Ok(())
            })();
            atomic_write(Path::new(STATE),&cursor_path,previous.as_bytes(),None)?;
            if let Err(error)=result { if error.kind()==io::ErrorKind::WouldBlock{audit_pending=true;} eprintln!("snapshot {previous} preserved: {error}"); }
        }
        let physical = zfs(&["get","-Hp","-o","value","usedbysnapshots",&dataset])?.trim().parse::<u64>().map_err(bad)?;
        let snapshots = zfs(&["list","-H","-o","name","-t","snapshot","-r",&dataset])?;
        for (index, relative) in roots.iter().enumerate() {
            let live = commonty_storage::boxes::DirStore::reading(&mount.join(relative))?;
            let present: std::collections::BTreeSet<_> = live.retained_versions()?.into_iter().map(|v|v.digest).collect();
            let mut counted = std::collections::BTreeSet::new();
            let mut report = commonty_storage::retention_rpc::SnapshotUsage::default();
            if index == 0 { report.physical_bytes = physical; }
            for snapshot in snapshots.lines().filter(|s|s.starts_with(&prefix)) {
                let source = view(&mount,snapshot)?.join(relative);
                let id = format!("{}-{}",key(&format!("{snapshot}#{}",guid(snapshot)?)),key(&relative.to_string_lossy()));
                let rows = held_sizes(Path::new(STATE),&id,||Ok(commonty_storage::boxes::DirStore::reading(&source)?.retained_versions()?.into_iter().map(|v|(commonty_storage::retention_rpc::namespace(&v.name),v.digest,v.bytes)).collect()))?;
                kept_sizes.insert(id);
                for (namespace, digest, bytes) in rows {
                    if present.contains(&digest) || !counted.insert(digest) { continue; }
                    *report.namespaces.entry(namespace).or_default() += bytes;
                }
            }
            usage.insert(mount.join(relative),report);
        }
        any_pending|=audit_pending;
        if !audit_pending {
            fs::remove_file(Path::new(STATE).join(&pending_path))?;
            fs::File::open(Path::new(STATE).join("pending-maintenance"))?.sync_all()?;
        }
    }
    if complete_listing {prune_sizes(Path::new(STATE),&kept_sizes)?;}
    atomic_write(Path::new(STATE),"usage.json",&serde_json::to_vec(&usage).map_err(bad)?,None)?;
    fs::set_permissions(Path::new(STATE).join("usage.json"),fs::Permissions::from_mode(0o644))?;
    {let _root_lock=super::retention_custodian::lock()?;super::retention_custodian::publish_usage(cfg)?;}
    atomic_write(Path::new(STATE),"status",if any_pending{b"pending"}else{b"complete"},None)?;
    fs::set_permissions(Path::new(STATE).join("status"),fs::Permissions::from_mode(0o644))?;
    Ok(())
}
type SizeRows = Vec<(String,String,u64)>;
/// A held snapshot never changes, so its retained versions (namespace, digest,
/// bytes) are listed once per snapshot GUID and root, then read from STATE.
/// A cache that cannot be read or parsed is a miss: it is removed and the
/// snapshot listed again. A list too large to read back is not cached.
fn held_sizes(state:&Path,id:&str,list:impl FnOnce()->io::Result<SizeRows>)->io::Result<SizeRows> {
    held_sizes_bounded(state,id,SIZE_CACHE_LIMIT,list)
}
const SIZE_CACHE_LIMIT:usize=64*1024*1024;
fn held_sizes_bounded(state:&Path,id:&str,limit:usize,list:impl FnOnce()->io::Result<SizeRows>)->io::Result<SizeRows> {
    let file=format!("sizes/{id}");
    match read_bounded(state.join(&file)).and_then(|bytes|serde_json::from_slice::<SizeRows>(&bytes).map_err(bad)) {
        Ok(rows)=>return Ok(rows),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
        Err(error)=>{
            eprintln!("snapshot size cache {id} unreadable, listing again: {error}");
            match fs::remove_file(state.join(&file)){Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}
        },
    }
    let rows=list()?;
    let bytes=serde_json::to_vec(&rows).map_err(bad)?;
    if bytes.len()<=limit {atomic_write(state,&file,&bytes,None)?;}
    Ok(rows)
}
/// Size lists of snapshots that are no longer held go away with them.
fn prune_sizes(state:&Path,kept:&std::collections::BTreeSet<String>)->io::Result<()> {
    let entries=match fs::read_dir(state.join("sizes")){Ok(e)=>e,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
    for entry in entries {
        let entry=entry?;
        if !kept.contains(&entry.file_name().to_string_lossy().into_owned()) {fs::remove_file(entry.path())?;}
    }
    Ok(())
}
fn ensure_hold(name: &str) -> io::Result<()> {
    let holds = zfs(&["holds","-H",name])?;
    if !holds.lines().any(|line| line.split('\t').nth(1)==Some(HOLD)) { zfs(&["hold",HOLD,name])?; }
    Ok(())
}

/// Capture one dataset synchronously before the root custodian signs a durable
/// receipt. The inventory uses the same immutable scope as periodic cleanup.
pub fn cover(cfg:&BoxConfig,root:&Path)->io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(STATE)?;fs::set_permissions(STATE,fs::Permissions::from_mode(0o755))?;
    let lock=fs::OpenOptions::new().create(true).truncate(false).write(true).open(Path::new(STATE).join("lock"))?;
    let _lock=commonty_storage::boxes::exclusive_file_lock(lock)?;
    let datasets=zfs(&["list","-H","-o","name,mountpoint","-t","filesystem"])?;
    let datasets:Vec<_>=datasets.lines().filter_map(|l|l.split_once('\t')).filter(|(_,m)|m.starts_with('/')).collect();
    let root=fs::canonicalize(root)?;
    let (dataset,mount)=datasets.iter().filter(|(_,m)|root.starts_with(m)).max_by_key(|(_,m)|m.len()).ok_or_else(||bad("recovery receipt requires a ZFS snapshot boundary"))?;
    let mut roots=Vec::new();
    for registered in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {
        if !registered.exists(){continue;}
        let registered=fs::canonicalize(registered)?;
        if datasets.iter().filter(|(_,m)|registered.starts_with(m)).max_by_key(|(_,m)|m.len()).is_some_and(|(d,_)|d==dataset) {
            roots.push(registered.strip_prefix(mount).map_err(bad)?.to_path_buf());
        }
    }
    roots.sort();roots.dedup();
    let relative=root.strip_prefix(mount).map_err(bad)?;
    if !roots.iter().any(|r|r==relative){return Err(bad("unregistered snapshot receipt scope"));}
    let mut random=[0;16];getrandom::getrandom(&mut random).map_err(bad)?;
    let name=format!("{dataset}@{PREFIX}{}",hex::encode(random));
    zfs(&["snapshot",&name])?;ensure_hold(&name)?;
    let mut inventory=Inventory{dataset:dataset.to_string(),roots,dataset_guid:0,snapshot_guid:0,ledger_generations:BTreeMap::new(),capture_generations:BTreeMap::new()};identify(&mut inventory,Path::new(mount),&name)?;
    atomic_write(Path::new(STATE),&key(&name),&serde_json::to_vec(&inventory).map_err(bad)?,None)?;
    Ok(view(Path::new(mount),&name)?.join(relative))
}

/// Resolve a cached receipt view against its actual ZFS identities and hold.
pub fn receipt_binding(root:&Path,snapshot_root:&Path)->io::Result<super::retention_custodian::MemoBinding>{
    let datasets=zfs(&["list","-H","-o","name,mountpoint","-t","filesystem"])?;
    let root=fs::canonicalize(root)?;
    let (dataset,mount)=datasets.lines().filter_map(|l|l.split_once('\t')).filter(|(_,m)|m.starts_with('/')&&root.starts_with(m)).max_by_key(|(_,m)|m.len()).ok_or_else(||bad("cached receipt has no dataset"))?;
    let suffix=snapshot_root.strip_prefix(Path::new(mount).join(".zfs/snapshot")).map_err(bad)?;
    let snapshot_component=suffix.components().next().ok_or_else(||bad("missing snapshot component"))?.as_os_str().to_str().ok_or_else(||bad("non-UTF8 snapshot name"))?;
    let snapshot=format!("{dataset}@{snapshot_component}");let relative=root.strip_prefix(mount).map_err(bad)?;
    if view(Path::new(mount),&snapshot)?.join(relative)!=snapshot_root{return Err(bad("cached receipt scope mismatch"));}
    let mut inventory:Inventory=serde_json::from_slice(&read_bounded(Path::new(STATE).join(key(&snapshot)))?).map_err(bad)?;identify(&mut inventory,Path::new(mount),&snapshot)?;ensure_hold(&snapshot)?;
    memo_binding(&inventory,Path::new(mount),&snapshot,relative)
}

#[cfg(test)]
mod tests {
    // audit-retention-hardware: snapshot accounting re-listed every held snapshot on every run
    #[test]
    fn held_snapshot_sizes_are_listed_once_and_pruned_with_the_snapshot() {
        let state=tempfile::tempdir().unwrap();let listed=std::cell::Cell::new(0);
        let rows=||{listed.set(listed.get()+1);Ok(vec![("o/a".to_string(),"d".repeat(64),5u64)])};
        for _ in 0..3 {assert_eq!(super::held_sizes(state.path(),"one",rows).unwrap()[0].2,5);}
        assert_eq!(listed.get(),1,"an immutable snapshot is listed once");
        super::held_sizes(state.path(),"two",rows).unwrap();assert_eq!(listed.get(),2);
        super::prune_sizes(state.path(),&std::collections::BTreeSet::from(["two".to_string()])).unwrap();
        assert!(!state.path().join("sizes/one").exists()&&state.path().join("sizes/two").exists());
        super::held_sizes(state.path(),"two",rows).unwrap();assert_eq!(listed.get(),2);
    }
    #[test]
    fn unreadable_or_oversized_size_caches_fall_back_to_listing() {
        let state=tempfile::tempdir().unwrap();let listed=std::cell::Cell::new(0);
        let rows=||{listed.set(listed.get()+1);Ok(vec![("o/a".to_string(),"d".repeat(64),5u64)])};
        std::fs::create_dir_all(state.path().join("sizes")).unwrap();std::fs::write(state.path().join("sizes/bad"),b"not json").unwrap();
        assert_eq!(super::held_sizes(state.path(),"bad",rows).unwrap()[0].2,5);assert_eq!(listed.get(),1);
        super::held_sizes(state.path(),"bad",rows).unwrap();assert_eq!(listed.get(),1,"the corrupt cache was replaced");
        // a list larger than the read bound is never cached, so later runs still work
        for expected in 2..4 {assert_eq!(super::held_sizes_bounded(state.path(),"big",10,rows).unwrap().len(),1);assert_eq!(listed.get(),expected);}
        assert!(!state.path().join("sizes/big").exists());
    }
    // audit-retention-hardware P2: ZFS commands had no deadline and kept all output
    #[test]
    fn stalled_or_verbose_commands_are_killed_and_fail_closed() {
        let start=std::time::Instant::now();
        let stalled=super::bounded("sh",&["-c","sleep 30"],std::time::Duration::from_millis(300),1024).unwrap_err();
        assert_eq!(stalled.kind(),std::io::ErrorKind::TimedOut);
        assert!(start.elapsed()<std::time::Duration::from_secs(10));
        assert!(super::bounded("sh",&["-c","head -c 100000 /dev/zero"],std::time::Duration::from_secs(10),1024).is_err());
        assert!(super::bounded("sh",&["-c","echo held >&2; exit 1"],std::time::Duration::from_secs(10),1024).unwrap_err().to_string().contains("held"));
        assert_eq!(super::bounded("sh",&["-c","echo ok"],std::time::Duration::from_secs(10),1024).unwrap(),"ok\n");
    }
}
