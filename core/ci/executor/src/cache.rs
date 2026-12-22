//! The box owner's CI caches (docs/design/ci.md, Caches on the owner's box):
//! a disk a repository and runner image. A job gets a thin copy-on-write
//! overlay of it, thrown away with the job; only a successful run the
//! owner's device marked to write (a protected branch's own) has its overlay
//! kept as the disk the next jobs read. Nothing else ever writes the base.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// What the guest finds the disk by (`core/ci/guest.nix`)
pub const SERIAL: &str = "commonty-cache";

pub struct Store<'a> {
    pub dir: &'a Path,
    pub qemu_img: &'a Path,
    /// the most all kept disks take together
    pub most: u64,
}

impl Store<'_> {
    /// The name of one repository's disk for one image
    pub fn key(owner: &str, repo: &str, image: &str) -> String {
        commonty_ci_client::digest(format!("commonty-ci/cache/v1\0{owner}\0{repo}\0{image}").as_bytes())
    }

    fn base(&self, key: &str) -> Result<PathBuf, String> {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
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
    /// one at first: the guest makes its filesystem). Returns the base, which
    /// the VM reads
    pub fn overlay(&self, key: &str, at: &Path, size: u64) -> Result<PathBuf, String> {
        let base = self.base(key)?;
        if !base.is_file() {
            let part = self.part(key);
            self.img(&["create".as_ref(), "-q".as_ref(), "-f".as_ref(), "qcow2".as_ref(), part.as_os_str(), size.to_string().as_ref()])?;
            fs::rename(&part, &base).map_err(|e| e.to_string())?;
        }
        self.img(&[
            "create".as_ref(), "-q".as_ref(), "-f".as_ref(), "qcow2".as_ref(), "-F".as_ref(), "qcow2".as_ref(),
            "-b".as_ref(), base.as_os_str(), at.as_os_str(),
        ])?;
        Ok(base)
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
    // `convert` copies the overlay
    fn fake(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("qemu-img");
        fs::write(&path, "#!/bin/sh\ncase $1 in\ncreate) if [ \"$5\" = -F ]; then echo \"over $8\" > \"$9\"; else echo empty > \"$5\"; fi ;;\nconvert) cat \"$5\" > \"$6\" ;;\nesac\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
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
        let base = store.overlay(&a, &overlay, 1 << 30).unwrap();
        // what a job writes stays in its overlay
        fs::write(&overlay, "a pull request's").unwrap();
        assert_eq!(fs::read_to_string(&base).unwrap(), "empty\n");
        fs::write(&overlay, "main's").unwrap();
        store.keep(&a, &overlay).unwrap();
        assert_eq!(fs::read_to_string(&base).unwrap(), "main's");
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
}
