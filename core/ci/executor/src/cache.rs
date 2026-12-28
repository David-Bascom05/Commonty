//! The box owner's CI caches (docs/design/ci.md, Caches on the owner's box):
//! a disk a repository, runner image and workflow job. A job gets a thin
//! copy-on-write overlay of its disk (or, the first time, of the one the
//! repository's other jobs wrote last), thrown away with the job; only a successful run the
//! owner's device marked to write (a protected branch's own) has its overlay
//! kept as the disk the next jobs read. Nothing else ever writes the base.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// What the guest finds the disk by (`core/ci/guest.nix`)
pub const SERIAL: &str = crate::CACHE_SERIAL;

/// A job's own name for the disk its overlay is over, gone with the job. A
/// run that replaces the repository's disk meanwhile leaves this one as it
/// was: an overlay is only whole over the very disk it was made on
pub struct Held(PathBuf);

impl Held {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub struct Store<'a> {
    pub dir: &'a Path,
    pub qemu_img: &'a Path,
    /// the most all kept disks take together
    pub most: u64,
}

impl Store<'_> {
    /// The name of the disk a job reads and keeps: its owner's, repository's,
    /// image's, workflow's and own (a matrix's legs share their job's, and jobs
    /// side by side do not replace each other's). None without an owner: only
    /// the box owner's private jobs have a cache, and a box that changed hands
    /// gives the new owner nothing of the last one's
    pub fn name(owner: Option<&str>, repo: &str, image: &str, workflow: &str, job: &str) -> Option<String> {
        let owner = owner.filter(|o| !o.is_empty())?;
        Some(Self::job_key(&Self::key(owner, repo, image), workflow, job))
    }

    /// The name of one repository's disk for one image
    fn key(owner: &str, repo: &str, image: &str) -> String {
        commonty_ci_client::digest(format!("commonty-ci/cache/v1\0{owner}\0{repo}\0{image}").as_bytes())
    }

    /// One job's disk among `family`'s (a repository's for one image)
    fn job_key(family: &str, workflow: &str, job: &str) -> String {
        format!("{family}-{}", commonty_ci_client::digest(format!("commonty-ci/cache-job/v1\0{workflow}\0{job}").as_bytes()))
    }

    fn base(&self, key: &str) -> Result<PathBuf, String> {
        let hex = |p: &str| p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit());
        if !key.split('-').all(hex) || key.split('-').count() > 2 {
            return Err("not a cache key".into());
        }
        Ok(self.dir.join(format!("{key}.qcow2")))
    }

    fn img(&self, args: &[&std::ffi::OsStr]) -> Result<(), String> {
        let status = Command::new(self.qemu_img).env_clear().args(args).stdout(std::process::Stdio::null()).status().map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("qemu-img failed on a cache disk".into())
        }
    }

    /// A part file of this process's, renamed into place once whole
    fn part(&self, key: &str) -> PathBuf {
        self.dir.join(format!(".{key}.{}.part", std::process::id()))
    }

    /// The job's own overlay at `at`, over the repository's disk (an empty
    /// one at first: the guest makes its filesystem). Returns the disk it is
    /// over, which the VM reads
    pub fn overlay(&self, key: &str, at: &Path, size: u64) -> Result<Held, String> {
        let base = self.base(key)?;
        self.sweep()?;
        // a job with no disk yet starts from what its repository's jobs
        // wrote last, and keeps under its own name
        let sibling = if base.is_file() { None } else { self.newest(key.split('-').next().unwrap_or(key))? };
        let from = sibling.as_deref().unwrap_or(&base);
        if !from.is_file() {
            let part = self.part(key);
            self.img(&["create".as_ref(), "-q".as_ref(), "-f".as_ref(), "qcow2".as_ref(), part.as_os_str(), size.to_string().as_ref()])?;
            // never over a disk another job kept meanwhile
            let made = fs::hard_link(&part, &base);
            let _ = fs::remove_file(&part);
            if let Err(e) = made {
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(e.to_string());
                }
            }
        }
        let held = Held(self.dir.join(format!(".{key}.{}.held", std::process::id())));
        let _ = fs::remove_file(held.path());
        fs::hard_link(from, held.path()).map_err(|e| e.to_string())?;
        self.img(&[
            "create".as_ref(), "-q".as_ref(), "-f".as_ref(), "qcow2".as_ref(), "-F".as_ref(), "qcow2".as_ref(),
            "-b".as_ref(), held.path().as_os_str(), at.as_os_str(),
        ])?;
        Ok(held)
    }

    /// The disk of `family` written last
    fn newest(&self, family: &str) -> Result<Option<PathBuf>, String> {
        let mut newest = None;
        for entry in fs::read_dir(self.dir).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            let ours = path.extension().is_some_and(|e| e == "qcow2") && entry.file_name().to_str().is_some_and(|n| n.starts_with(family));
            if !ours {
                continue;
            }
            let at = entry.metadata().and_then(|m| m.modified()).map_err(|e| e.to_string())?;
            if newest.as_ref().is_none_or(|(t, _)| at > *t) {
                newest = Some((at, path));
            }
        }
        Ok(newest.map(|(_, p)| p))
    }

    /// The names a killed job left behind, which would keep old disks' space
    fn sweep(&self) -> Result<(), String> {
        for entry in fs::read_dir(self.dir).map_err(|e| e.to_string())?.flatten() {
            let name = entry.file_name();
            let gone = name
                .to_str()
                .and_then(|n| n.strip_suffix(".held").or_else(|| n.strip_suffix(".part")))
                .and_then(|n| n.rsplit('.').next()?.parse::<u32>().ok())
                .is_some_and(|pid| !Path::new(&format!("/proc/{pid}")).exists());
            if gone {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    /// The stopped job's overlay becomes the repository's disk, whole (no
    /// chain to the old one, which a running job still reads by its open
    /// file). One over the limit alone is dropped with the old one: the next
    /// job starts cold
    pub fn keep(&self, key: &str, overlay: &Path) -> Result<(), String> {
        let base = self.base(key)?;
        let part = self.part(key);
        let made = self.img(&["convert".as_ref(), "-q".as_ref(), "-O".as_ref(), "qcow2".as_ref(), overlay.as_os_str(), part.as_os_str()]);
        if let Err(e) = made {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
        if crate::disks::written(&part).map_err(|e| e.to_string())? > self.most {
            let _ = fs::remove_file(&part);
            let _ = fs::remove_file(&base);
            return Ok(());
        }
        fs::rename(&part, &base).map_err(|e| e.to_string())?;
        self.evict(&base)
    }

    /// Oldest written first, until all together fit; never the one just kept
    fn evict(&self, keep: &Path) -> Result<(), String> {
        let mut disks = Vec::new();
        for entry in fs::read_dir(self.dir).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "qcow2") {
                let at = entry.metadata().and_then(|m| m.modified()).map_err(|e| e.to_string())?;
                disks.push((at, crate::disks::written(&path).unwrap_or(0), path));
            }
        }
        disks.sort();
        let mut total: u64 = disks.iter().map(|d| d.1).sum();
        for (_, size, path) in disks {
            if total <= self.most {
                break;
            }
            if path != keep {
                fs::remove_file(&path).map_err(|e| e.to_string())?;
                total -= size;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // qemu-img stood in for: `create` makes the file (naming its base),
    // `convert` copies the overlay. The store runs it with no environment, so
    // no PATH: `cat` by the path the test's own PATH finds it at (a Nix
    // build's sandbox has no /usr/bin/cat)
    fn fake(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let cat = std::env::var_os("PATH")
            .and_then(|p| std::env::split_paths(&p).map(|d| d.join("cat")).find(|c| c.is_file()))
            .expect("cat on the test's PATH");
        // written by `cp`: a program this process still had open for writing
        // while another test's thread forked cannot be run ("Text file busy")
        let (text, path) = (dir.join("qemu-img.sh"), dir.join("qemu-img"));
        fs::write(&text, format!("#!/bin/sh\ncase $1 in\ncreate) if [ \"$5\" = -F ]; then echo \"over $8\" > \"$9\"; else echo empty > \"$5\"; fi ;;\nconvert) {} \"$5\" > \"$6\" ;;\nesac\n", cat.display())).unwrap();
        fs::set_permissions(&text, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Command::new("cp").arg(&text).arg(&path).status().unwrap().success());
        path
    }

    #[test]
    fn only_a_kept_overlay_becomes_the_base_and_the_oldest_go_first() {
        let tmp = tempfile::tempdir().unwrap();
        let caches = tmp.path().join("caches");
        fs::create_dir(&caches).unwrap();
        let qemu_img = fake(tmp.path());
        let store = Store { dir: &caches, qemu_img: &qemu_img, most: 1 << 20 };
        let (a, b) = (Store::key("o", "a", "i"), Store::key("o", "b", "i"));
        assert_ne!(a, b);
        assert!(store.base("../x").is_err());
        let overlay = tmp.path().join("job.qcow2");
        // what a killed job's process left goes; no pid is as high as this
        let left = caches.join(format!(".{a}.4294967295.held"));
        fs::write(&left, "old").unwrap();
        let held = store.overlay(&a, &overlay, 1 << 30).unwrap();
        assert!(!left.exists());
        let base = store.base(&a).unwrap();
        // what a job writes stays in its overlay
        fs::write(&overlay, "a pull request's").unwrap();
        assert_eq!(fs::read_to_string(&base).unwrap(), "empty\n");
        fs::write(&overlay, "main's").unwrap();
        store.keep(&a, &overlay).unwrap();
        assert_eq!(fs::read_to_string(&base).unwrap(), "main's");
        // the job still running over the old disk reads it as it was
        assert_eq!(fs::read_to_string(held.path()).unwrap(), "empty\n");
        let gone = held.path().to_path_buf();
        drop(held);
        assert!(!gone.exists());
        // room for one disk: the older goes
        let one = crate::disks::written(&base).unwrap();
        let small = Store { most: one, ..store };
        fs::File::options().write(true).open(&base).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        fs::write(&overlay, "b's").unwrap();
        small.keep(&b, &overlay).unwrap();
        assert!(!base.exists() && caches.join(format!("{b}.qcow2")).exists());
        // one too large by itself is not kept
        let none = Store { most: 0, ..small };
        none.keep(&b, &overlay).unwrap();
        assert!(!caches.join(format!("{b}.qcow2")).exists());
    }

    #[test]
    fn jobs_side_by_side_keep_their_own_disks_and_a_new_job_starts_warm() {
        let tmp = tempfile::tempdir().unwrap();
        let caches = tmp.path().join("caches");
        fs::create_dir(&caches).unwrap();
        let qemu_img = fake(tmp.path());
        let store = Store { dir: &caches, qemu_img: &qemu_img, most: 1 << 20 };
        let family = Store::key("o", "a", "i");
        let job = |name| Store::job_key(&family, "ci.yml", name);
        let (long, short) = (job("long"), job("short"));
        assert_ne!(long, short);
        assert!(store.base(&format!("{long}-{short}")).is_err());
        let overlay = tmp.path().join("job.qcow2");
        for (key, wrote) in [(&short, "short's"), (&long, "long's")] {
            fs::write(&overlay, wrote).unwrap();
            store.keep(key, &overlay).unwrap();
        }
        assert_eq!(fs::read_to_string(store.base(&short).unwrap()).unwrap(), "short's");
        fs::File::options().write(true).open(store.base(&short).unwrap()).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        // a third job reads the newest, another repository's none of them
        let held = store.overlay(&job("third"), &overlay, 1 << 30).unwrap();
        assert_eq!(fs::read_to_string(held.path()).unwrap(), "long's");
        assert!(!store.base(&job("third")).unwrap().exists());
        drop(held);
        let other = Store::job_key(&Store::key("o", "b", "i"), "ci.yml", "third");
        let held = store.overlay(&other, &overlay, 1 << 30).unwrap();
        assert_eq!(fs::read_to_string(held.path()).unwrap(), "empty\n");
    }

    // the same repository, workflow and job under a new owner, and after a
    // release that named no owner: both start from an empty disk
    #[test]
    fn a_new_owner_gets_nothing_of_the_last_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let caches = tmp.path().join("caches");
        fs::create_dir(&caches).unwrap();
        let qemu_img = fake(tmp.path());
        let store = Store { dir: &caches, qemu_img: &qemu_img, most: 1 << 20 };
        let name = |owner| Store::name(Some(owner), "a", "i", "ci.yml", "test").unwrap();
        let (first, second) = ("11".repeat(32), "22".repeat(32));
        assert_eq!(Store::name(None, "a", "i", "ci.yml", "test"), None);
        assert_eq!(Store::name(Some(""), "a", "i", "ci.yml", "test"), None);
        let overlay = tmp.path().join("job.qcow2");
        for (key, wrote) in [(Store::job_key(&Store::key("", "a", "i"), "ci.yml", "test"), "an old release's"), (name(&first), "the first owner's")] {
            fs::write(&overlay, wrote).unwrap();
            store.keep(&key, &overlay).unwrap();
        }
        let starts_from = |owner| {
            let held = store.overlay(&name(owner), &overlay, 1 << 30).unwrap();
            fs::read_to_string(held.path()).unwrap()
        };
        assert_eq!(starts_from(&second), "empty\n");
        assert_eq!(starts_from(&first), "the first owner's");
    }
}
