//! The session's folder (docs/design/ai.md, Agent): the Read and Edit tools
//! touch files only inside it. A path is resolved the way the system would
//! (symlinks followed) and refused unless the result is inside the folder,
//! so `..` and a link out of the folder reach nothing. Replies are bounded.
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const MAX_READ: usize = 256 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Outside,
    TooBig,
    NotText,
    Io(String),
}

pub struct Folder {
    root: PathBuf,
}

impl Folder {
    pub fn new(root: &Path) -> std::io::Result<Folder> {
        Ok(Folder { root: root.canonicalize()? })
    }

    /// The folder, as the system names it
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The real path of `p` (relative to the folder or absolute) if inside it.
    /// A file that does not exist yet is judged by its nearest existing parent.
    pub fn resolve(&self, p: &str) -> Result<PathBuf, Refused> {
        let joined = if Path::new(p).is_absolute() { PathBuf::from(p) } else { self.root.join(p) };
        let mut tail = Vec::new();
        let mut at = joined.as_path();
        let real = loop {
            match at.canonicalize() {
                Ok(r) => break r,
                Err(_) => {
                    let name = at.file_name().ok_or(Refused::Outside)?;
                    if name == ".." {
                        return Err(Refused::Outside);
                    }
                    tail.push(name.to_owned());
                    at = at.parent().ok_or(Refused::Outside)?;
                }
            }
        };
        let mut out = real;
        for n in tail.iter().rev() {
            if Path::new(n).components().any(|c| !matches!(c, Component::Normal(_))) {
                return Err(Refused::Outside);
            }
            out.push(n);
        }
        if out.starts_with(&self.root) { Ok(out) } else { Err(Refused::Outside) }
    }

    pub fn read(&self, p: &str) -> Result<String, Refused> {
        let path = self.resolve(p)?;
        let len = fs::metadata(&path).map_err(|e| Refused::Io(e.kind().to_string()))?.len();
        if len > MAX_READ as u64 {
            return Err(Refused::TooBig);
        }
        let bytes = fs::read(&path).map_err(|e| Refused::Io(e.kind().to_string()))?;
        String::from_utf8(bytes).map_err(|_| Refused::NotText)
    }

    pub fn write(&self, p: &str, text: &str) -> Result<(), Refused> {
        let path = self.resolve(p)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| Refused::Io(e.kind().to_string()))?;
        }
        // resolved again after the folders exist: a link made in between must not lead out
        let path = self.resolve(p)?;
        fs::write(path, text).map_err(|e| Refused::Io(e.kind().to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("commonty-agent-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn files_inside_are_read_and_written_and_new_ones_made() {
        let d = scratch("inside");
        let f = Folder::new(&d).unwrap();
        f.write("a/b.txt", "hi").unwrap();
        assert_eq!(f.read("a/b.txt").unwrap(), "hi");
        assert_eq!(f.read(d.join("a/b.txt").to_str().unwrap()).unwrap(), "hi");
    }

    #[test]
    fn dot_dot_and_absolute_paths_out_reach_nothing() {
        let d = scratch("dots");
        let f = Folder::new(&d).unwrap();
        fs::create_dir_all(d.join("in")).unwrap();
        let inner = Folder::new(&d.join("in")).unwrap();
        fs::write(d.join("secret"), "s").unwrap();
        assert_eq!(inner.read("../secret"), Err(Refused::Outside));
        assert_eq!(inner.read("x/../../secret"), Err(Refused::Outside));
        assert_eq!(inner.write("../new", "x"), Err(Refused::Outside));
        assert_eq!(f.read("/etc/hostname"), Err(Refused::Outside));
        assert!(!d.join("new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_leads_nowhere() {
        let d = scratch("link");
        fs::create_dir_all(d.join("in")).unwrap();
        fs::create_dir_all(d.join("out")).unwrap();
        fs::write(d.join("out/secret"), "s").unwrap();
        std::os::unix::fs::symlink(d.join("out"), d.join("in/door")).unwrap();
        let f = Folder::new(&d.join("in")).unwrap();
        assert_eq!(f.read("door/secret"), Err(Refused::Outside));
        assert_eq!(f.write("door/new", "x"), Err(Refused::Outside));
        assert!(!d.join("out/new").exists());
    }

    #[test]
    fn big_and_binary_files_are_refused() {
        let d = scratch("big");
        let f = Folder::new(&d).unwrap();
        fs::write(d.join("big"), vec![b'a'; MAX_READ + 1]).unwrap();
        fs::write(d.join("bin"), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(f.read("big"), Err(Refused::TooBig));
        assert_eq!(f.read("bin"), Err(Refused::NotText));
    }
}
