// CI runs' logs and artifacts, kept where the repository is (docs/design/ci.md,
// Logs; Artifacts and caches). Each output is stored as the repository's Git
// LFS objects are, named by the SHA-256 of its bytes and checked on the way
// in and out: in the clear on every box for a public repository, encrypted
// in the owner's storage for a private one. A signed run record names them.
// Nothing expires; all of it counts against the owner's storage. Every log
// has the run's secrets masked before it leaves the device.

use crate::area::{sha256_file, Area, Private, Public};
use crate::record::{hex, id_of, newest_runs, Output, OutputKind, RunRecord};
use crate::repo::{area, locate, Fresh};
use crate::storage::Storage;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const MASK: &[u8] = b"***";
// a secret shorter than this is not masked (GitHub's rule too): it would
// mask every short word that happened to equal it
pub const SHORTEST_SECRET: usize = 4;

// What a run is, before it is stored
#[derive(Clone)]
pub struct Run {
    pub run: String,
    pub commit: String,
    pub workflow: String,
    pub job: String,
    pub conclusion: String,
    pub started: u64,
    pub finished: u64,
}

// One output to store: its name, kind and the file holding its bytes
pub struct File {
    pub name: String,
    pub kind: OutputKind,
    pub path: PathBuf,
}

// Copies `input` to `output` with every secret replaced by `***`, in one
// pass of bounded memory: a window of the longest secret's length is held
// back, so a secret split across reads is still found.
pub fn mask(mut input: impl Read, mut output: impl Write, secrets: &[String]) -> Result<u64, String> {
    let mut secrets: Vec<&[u8]> = secrets
        .iter()
        .map(|s| s.as_bytes())
        .filter(|s| s.len() >= SHORTEST_SECRET)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // the longest first, so one secret holding another is masked whole
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    // most bytes start none
    let mut starts = [false; 256];
    secrets.iter().for_each(|s| starts[usize::from(s[0])] = true);
    let keep = secrets.first().map_or(0, |s| s.len() - 1);
    let mut held: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(|e| e.to_string())?;
        held.extend_from_slice(&buf[..n]);
        let end = n == 0;
        // what can be decided now: from each place before the window, a
        // whole secret's length is held, so a match there is known
        let mut out = Vec::with_capacity(held.len());
        let mut i = 0;
        let limit = if end { held.len() } else { held.len().saturating_sub(keep) };
        while i < limit {
            if let Some(s) = secrets.iter().find(|s| starts[usize::from(held[i])] && held[i..].starts_with(s)) {
                out.extend_from_slice(MASK);
                i += s.len();
            } else {
                out.push(held[i]);
                i += 1;
            }
        }
        output.write_all(&out).map_err(|e| e.to_string())?;
        written += out.len() as u64;
        held.drain(..i);
        if end {
            output.flush().map_err(|e| e.to_string())?;
            return Ok(written);
        }
    }
}

fn records(a: &mut dyn Area) -> Vec<(crate::record::Key, RunRecord)> {
    a.names("ci")
        .into_iter()
        .filter_map(|n| {
            let b = a.get(&format!("ci/{n}")).ok()?;
            let id = id_of(&b);
            (hex(&id) == n).then_some(())?;
            Some((id, RunRecord::decode(&b)?))
        })
        .collect()
}

// The runs of a repository, newest record of each, valid only (deleted
// ones included, so a caller sees what was taken away)
pub fn runs(c: &mut dyn Storage, repo: &str) -> Result<BTreeMap<String, RunRecord>, String> {
    let owner = c.owner();
    let signers = c.signers();
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let mut a = area(c, repo, public);
    let all = records(a.as_mut())
        .into_iter()
        .filter(|(_, r)| r.valid(&owner, repo, &signers))
        .collect();
    Ok(newest_runs(all).into_iter().map(|(k, (_, r))| (k, r)).collect())
}

// Stores a run's outputs and its record. Logs are masked first (`secrets`:
// the values the run was given); a public repository's outputs go to
// every box only on a view known current (Fresh), and an object is taken
// back if the repository went private while it was written.
pub fn store(
    c: &mut dyn Storage,
    repo: &str,
    run: Run,
    files: &[File],
    secrets: &[String],
    fresh: &Fresh,
) -> Result<RunRecord, String> {
    if !crate::record::run_id_ok(&run.run) {
        return Err(format!("{}: a run id is 1 to 64 of a-z, 0-9 and '-'", run.run));
    }
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository: push to it first")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let before = runs(c, repo)?;
    let seq = before.get(&run.run).map_or(0, |r| r.seq) + 1;
    let tmp = c.dir().join("git-ci-tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut outputs = Vec::new();
    for f in files {
        if !crate::record::output_name_ok(&f.name) || outputs.iter().any(|o: &Output| o.name == f.name) {
            return Err(format!("{}: not an output name, or named twice", f.name));
        }
        // every log leaves the device masked, public or private (anyone who
        // reads the repository reads its logs, as on GitHub); the masked
        // copy is what is hashed and stored
        let masked = tmp.join(format!("{}-{}", std::process::id(), outputs.len()));
        let path: &Path = if f.kind == OutputKind::Log {
            let input = std::fs::File::open(&f.path).map_err(|e| format!("{}: {e}", f.path.display()))?;
            let out = std::fs::File::create(&masked).map_err(|e| e.to_string())?;
            mask(std::io::BufReader::new(input), std::io::BufWriter::new(out), secrets)?;
            &masked
        } else {
            &f.path
        };
        let r = put(c, repo, public, path);
        let _ = std::fs::remove_file(&masked);
        let (oid, size) = r?;
        outputs.push(Output { name: f.name.clone(), kind: f.kind, oid, size });
    }
    let rec = RunRecord {
        owner: c.owner(),
        repo: repo.to_string(),
        run: run.run,
        seq,
        commit: run.commit,
        workflow: run.workflow,
        job: run.job,
        conclusion: run.conclusion,
        started: run.started,
        finished: run.finished.max(run.started),
        deleted: false,
        outputs,
        signer: [0; 32],
        sig: [0; 64],
    }
    .sign(c.device_key().as_ref());
    let b = rec.encode();
    let mut a = area(c, repo, public);
    a.put_all(None, &[(format!("ci/{}", hex(&id_of(&b))), b)])?;
    a.done()?;
    Ok(rec)
}

// one object, from a file, into the repository's place: its oid and size
pub(crate) fn put(c: &mut dyn Storage, repo: &str, public: bool, path: &Path) -> Result<(String, u64), String> {
    let (oid, size) = sha256_file(path)?;
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if public {
        let mut p = Public::of(c, repo);
        // looked up again every so often: a repository made private while
        // a large artifact goes up takes nothing more in the clear
        let mut still = || locate_public(c, repo);
        p.lfs_put_while(&oid, size, f, &mut still)?;
    } else {
        Private::new(c, repo).lfs_put_reader(&oid, f)?;
    }
    Ok((oid, size))
}

fn locate_public(c: &dyn Storage, repo: &str) -> bool {
    // a fresh look at the repository record the boxes hold
    let owner = c.owner();
    let signers = c.signers();
    let mut p = Public::of(c, repo);
    let l = crate::repo::Loaded::load(&mut p, &owner, repo, &signers);
    l.meta.is_some_and(|(_, m)| m.public)
}

// An output's bytes into `dest`, checked against its oid and size
pub fn read(c: &mut dyn Storage, repo: &str, run: &str, name: &str, dest: &Path) -> Result<u64, String> {
    let all = runs(c, repo)?;
    let r = all.get(run).filter(|r| !r.deleted).ok_or("no such run")?;
    let o = r.outputs.iter().find(|o| o.name == name).ok_or("no such output in this run")?;
    let (_, public) = locate(c, repo);
    area(c, repo, public).lfs_get(&o.oid, o.size, dest)
}

// Deletes a run: a newer record saying so, then its outputs, but none that
// another run, or a pointer in the repository's commits, still names
pub fn delete(c: &mut dyn Storage, repo: &str, run: &str, fresh: &Fresh) -> Result<(), String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let all = runs(c, repo)?;
    let old = all.get(run).ok_or("no such run")?.clone();
    if old.deleted {
        return Ok(());
    }
    let rec = RunRecord {
        seq: old.seq + 1,
        deleted: true,
        outputs: vec![],
        finished: old.finished,
        signer: [0; 32],
        sig: [0; 64],
        ..old.clone()
    }
    .sign(c.device_key().as_ref());
    let b = rec.encode();
    let kept: BTreeSet<String> = all
        .values()
        .filter(|r| r.run != run && !r.deleted)
        .flat_map(|r| r.outputs.iter().map(|o| o.oid.clone()))
        .chain(crate::repo::named_objects(c, repo)?)
        .chain(crate::releases::list(c, repo)?.into_iter().flat_map(|r| r.assets.into_iter().map(|a| a.oid)))
        .chain(crate::caches::list(c, repo)?.into_iter().map(|e| e.oid))
        .chain(crate::packages::named(c, repo)?)
        .collect();
    let mut a = area(c, repo, public);
    a.put_all(None, &[(format!("ci/{}", hex(&id_of(&b))), b)])?;
    let mut drops = Vec::new();
    for o in &old.outputs {
        if !kept.contains(&o.oid) {
            if public {
                drops.extend(crate::repo::lfs_versions(a.as_mut(), &o.oid));
            }
            a.lfs_delete(&o.oid)?;
        }
    }
    a.done()?;
    drop(a);
    // in the clear, exactly those files' retained versions go too (git.md,
    // Purging the public copy)
    if !drops.is_empty() {
        crate::repo::purge_history(c, repo, drops, fresh.seen());
    }
    Ok(())
}

// The newest run records of a repository's place, for moving it (going
// private): the record files and the objects they name, oid -> size
// (the record files, oid -> size)
type ForMove = (Vec<(String, Vec<u8>)>, BTreeMap<String, u64>);

pub fn for_move(a: &mut dyn Area, owner: &crate::record::Key, repo: &str, signers: &commonty_storage::keys::Signers) -> ForMove {
    let all: Vec<_> = records(a).into_iter().filter(|(_, r)| r.valid(owner, repo, signers)).collect();
    let mut files = Vec::new();
    let mut named = BTreeMap::new();
    for (id, r) in newest_runs(all).into_values() {
        for o in &r.outputs {
            named.insert(o.oid.clone(), o.size);
        }
        files.push((format!("ci/{}", hex(&id)), r.encode()));
    }
    (files, named)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn masked(input: &[u8], secrets: &[&str], chunk: usize) -> Vec<u8> {
        struct Slow<'a>(&'a [u8], usize);
        impl Read for Slow<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = self.1.min(b.len()).min(self.0.len());
                b[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let mut out = Vec::new();
        let s: Vec<String> = secrets.iter().map(|s| s.to_string()).collect();
        mask(Slow(input, chunk), &mut out, &s).unwrap();
        out
    }

    #[test]
    fn secrets_are_masked_wherever_the_reads_split_them() {
        let log = b"token=hunter22 and again hunter22hunter22, short ab stays, end hunter2";
        for chunk in [1, 2, 3, 5, 7, 64 * 1024] {
            assert_eq!(
                masked(log, &["hunter22", "ab"], chunk),
                b"token=*** and again ******, short ab stays, end hunter2".to_vec(),
                "chunk {chunk}"
            );
        }
        // one secret inside another is masked whole
        assert_eq!(masked(b"xx abcdefgh yy", &["cdef", "abcdefgh"], 3), b"xx *** yy".to_vec());
        // nothing to mask: the bytes as they were
        assert_eq!(masked(b"plain", &[], 2), b"plain".to_vec());
        // a secret at the very end
        assert_eq!(masked(b"a secret", &["secret"], 4), b"a ***".to_vec());
    }
}
