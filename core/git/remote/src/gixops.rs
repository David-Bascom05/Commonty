// What the app's mirror asks of git (gitcli.rs), done by gitoxide for
// phones, where there is no git to run (docs/design/app.md, Git on Android):
// making the bare repository, taking in a pack, asking for an object, and
// setting the refs. Only the mirror reads through these; phones only read.

use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};
use gix::refs::Target;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn open(dir: &Path) -> Result<gix::Repository, String> {
    gix::open(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

fn oid(hex: &str) -> Result<gix::ObjectId, String> {
    gix::ObjectId::from_hex(hex.as_bytes()).map_err(|e| format!("{hex}: {e}"))
}

pub fn init_bare(dir: &Path) -> Result<(), String> {
    gix::init_bare(dir).map(|_| ()).map_err(|e| format!("{}: {e}", dir.display()))
}

// The pack written beside the repository's others with its index, every
// object hashed as it is read: a pack that is not whole is refused, as git
// index-pack refuses it
pub fn index_pack(dir: &Path, pack: &[u8]) -> Result<(), String> {
    let pack_dir = dir.join("objects").join("pack");
    std::fs::create_dir_all(&pack_dir).map_err(|e| e.to_string())?;
    let mut input = std::io::BufReader::new(pack);
    let options = gix_pack::bundle::write::Options {
        thread_limit: Some(1),
        ..Default::default()
    };
    gix_pack::Bundle::write_to_directory(
        &mut input,
        Some(&pack_dir),
        &mut gix::progress::Discard,
        &AtomicBool::new(false),
        None::<gix::objs::find::Never>,
        gix::hash::Kind::Sha1,
        options,
    )
    .map(|_| ())
    .map_err(|e| format!("a pack: {e}"))
}

pub fn has(dir: &Path, id: &str) -> bool {
    match (open(dir), oid(id)) {
        (Ok(r), Ok(id)) => r.has_object(id),
        _ => false,
    }
}

// Whether `a` is `b` or in its history
fn is_ancestor(r: &gix::Repository, a: gix::ObjectId, b: gix::ObjectId) -> bool {
    if a == b {
        return true;
    }
    match r.rev_walk([b]).all() {
        Ok(walk) => walk.filter_map(Result::ok).any(|info| info.id == a),
        Err(_) => false,
    }
}

// The refs made exactly `want`, as Git::set_refs makes them. Whether a ref
// went or moved somewhere that does not contain where it was.
pub fn set_refs(dir: &Path, want: &BTreeMap<String, String>) -> Result<bool, String> {
    let r = open(dir)?;
    let mut have = BTreeMap::new();
    let platform = r.references().map_err(|e| e.to_string())?;
    for reference in platform.all().map_err(|e| e.to_string())?.flatten() {
        if let Some(id) = reference.target().try_id() {
            have.insert(reference.name().as_bstr().to_string(), id.to_owned());
        }
    }
    let mut edits = Vec::new();
    let mut dropped = false;
    for (name, hex) in want {
        let id = oid(hex)?;
        match have.get(name) {
            Some(old) if *old == id => continue,
            Some(old) => dropped |= !is_ancestor(&r, *old, id),
            None => {}
        }
        edits.push(RefEdit {
            change: Change::Update {
                log: LogChange {
                    mode: RefLog::AndReference,
                    force_create_reflog: false,
                    message: "mirror".into(),
                },
                expected: PreviousValue::Any,
                new: Target::Object(id),
            },
            name: name.as_str().try_into().map_err(|e| format!("{name}: {e}"))?,
            deref: false,
        });
    }
    for name in have.keys() {
        if !want.contains_key(name) {
            edits.push(RefEdit {
                change: Change::Delete {
                    expected: PreviousValue::Any,
                    log: RefLog::AndReference,
                },
                name: name.as_str().try_into().map_err(|e| format!("{name}: {e}"))?,
                deref: false,
            });
            dropped = true;
        }
    }
    if edits.is_empty() {
        return Ok(false);
    }
    r.edit_references_as(edits, None).map_err(|e| format!("the refs: {e}"))?;
    Ok(dropped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gitcli::Git;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "init.defaultBranch=main"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    // a repository made by git, packed by git as storage keeps its packs,
    // taken in by gitoxide: git finds it whole, with the refs set
    #[test]
    fn gitoxide_takes_in_what_git_packs() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        git(&src, &["init", "-q"]);
        std::fs::write(src.join("a.txt"), "plant\n").unwrap();
        git(&src, &["add", "."]);
        git(&src, &["commit", "-q", "-m", "first"]);
        std::fs::create_dir_all(src.join("src")).unwrap();
        std::fs::write(src.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(src.join("a.txt"), "water\n").unwrap();
        git(&src, &["add", "."]);
        git(&src, &["commit", "-q", "-m", "second"]);
        let (head, first) = (git(&src, &["rev-parse", "HEAD"]), git(&src, &["rev-parse", "HEAD~1"]));
        let (pack, _) = Git::at(&src.join(".git")).pack(std::slice::from_ref(&head), &[]).unwrap();

        let dst = t.path().join("dst.git");
        init_bare(&dst).unwrap();
        assert!(!has(&dst, &head));
        index_pack(&dst, &pack).unwrap();
        assert!(has(&dst, &head) && has(&dst, &first));
        let want = BTreeMap::from([("refs/heads/main".to_string(), head.clone()), ("refs/tags/one".to_string(), first.clone())]);
        assert!(!set_refs(&dst, &want).unwrap());
        assert!(!set_refs(&dst, &want).unwrap(), "nothing to change");
        git(&dst, &["fsck", "--strict", "--no-dangling"]);
        assert_eq!(
            git(&dst, &["for-each-ref", "--format=%(refname) %(objectname)"]),
            format!("refs/heads/main {head}\nrefs/tags/one {first}")
        );
        assert_eq!(git(&dst, &["log", "--format=%s", "main"]), "second\nfirst");
        // forward is not dropped; back, or a ref gone, is
        let back = BTreeMap::from([("refs/heads/main".to_string(), first.clone())]);
        assert!(set_refs(&dst, &back).unwrap());
        assert_eq!(git(&dst, &["for-each-ref", "--format=%(refname) %(objectname)"]), format!("refs/heads/main {first}"));
        let forward = BTreeMap::from([("refs/heads/main".to_string(), head.clone())]);
        assert!(!set_refs(&dst, &forward).unwrap());

        // a pack cut short, or with a byte changed, is refused
        for broken in [pack[..pack.len() - 30].to_vec(), {
            let mut p = pack.clone();
            let i = p.len() / 2;
            p[i] ^= 0x40;
            p
        }] {
            let other = t.path().join(format!("other-{}.git", broken.len()));
            init_bare(&other).unwrap();
            assert!(index_pack(&other, &broken).is_err());
            assert!(!has(&other, &head));
        }
    }
}
