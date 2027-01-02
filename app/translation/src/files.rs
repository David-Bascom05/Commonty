//! The model files: fetched once from one address, resumed where a download
//! was cut off, each held to the engine's sha256 before it takes its name.
//! The pack is part of the app, so whoever serves the files cannot change
//! what is accepted
use crate::lock;
use commonty_translate::pack::{self, File};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Where the files are: each at this followed by its name. The one place it
/// is named. It may send on to another host, never out of https
pub const ADDRESS: &str = commonty_app_core::apps::TRANSLATE_FILES;

/// One answer is read for so long, then the rest is asked for anew: a
/// connection that went silent is noticed, and so is Cancel
const ANSWER: Duration = if cfg!(test) { Duration::from_millis(500) } else { Duration::from_secs(20) };

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub address: String,
    pub files: Vec<File>,
}

/// The engine's pack (core/translate), from ADDRESS
pub fn shipped() -> Manifest {
    Manifest { address: ADDRESS.into(), files: pack::pack().files.clone() }
}

/// What written text alone needs of it: the same translator, no speech files
pub fn text() -> Manifest {
    Manifest { address: ADDRESS.into(), files: pack::text().files }
}

/// The makers' own file of the smaller model; what is made of it: `pack::small`
pub fn small() -> Manifest {
    let small = pack::small();
    Manifest { address: small.address.into(), files: vec![small.packed] }
}

/// The one download at a time into a folder of models, whoever began it
#[derive(Default)]
pub struct Download {
    pub running: AtomicBool,
    /// picked files being copied in and checked
    pub adding: AtomicBool,
    pub cancel: AtomicBool,
    pub got: AtomicU64,
    /// what was here when it began to wait for the network
    pub stuck: AtomicU64,
    pub problem: Mutex<Option<String>>,
}

/// How long a download waits before it looks for the network again
const AGAIN: Duration = Duration::from_secs(3);

impl Download {
    // a while later the network is tried again; false once it was cancelled
    fn again(&self) -> bool {
        let end = Instant::now() + AGAIN;
        while Instant::now() < end {
            if self.cancel.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        !self.cancel.load(Ordering::SeqCst)
    }

    /// The files fetched into `dir`, on this thread, tried again while the
    /// network is gone; until they are there, `cancel`, or `problem` says why
    /// not. Whoever calls it has set `running`
    pub fn run(&self, manifest: &Manifest, dir: &Path, metered: &dyn Fn() -> bool) {
        let fetch = Fetch { manifest, dir, cancel: &self.cancel, got: &self.got, metered };
        loop {
            let ended = fetch.run().err();
            self.stuck.store(self.got.load(Ordering::SeqCst), Ordering::SeqCst);
            *lock(&self.problem) = ended.as_ref().and_then(Stopped::words);
            if !ended.is_some_and(|e| e.waits()) || !self.again() {
                break;
            }
        }
        if self.cancel.load(Ordering::SeqCst) {
            *lock(&self.problem) = None;
        }
    }
}

// a name is a file in the models' folder, never a path out of it
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.ends_with(".part") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl Manifest {
    pub fn published(&self) -> bool {
        !self.address.is_empty() && self.listed()
    }

    /// Whether there is a list to check files against
    pub fn listed(&self) -> bool {
        !self.files.is_empty() && self.files.iter().all(|f| plain(&f.name))
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Every file there, whole (each was checked before it took its name)
    pub fn ready(&self, dir: &Path) -> bool {
        self.listed() && self.files.iter().all(|f| fs::metadata(dir.join(&f.name)).is_ok_and(|m| m.len() == f.size))
    }

    /// Its files gone from `dir`, and what came of a download of them; others'
    /// there stay
    pub fn remove(&self, dir: &Path) -> Result<(), String> {
        for f in self.files.iter().filter(|f| plain(&f.name)) {
            for p in [dir.join(&f.name), part(dir, f)] {
                match fs::remove_file(p) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Bytes on this device now, the cut-off download's included
    pub fn here(&self, dir: &Path) -> u64 {
        let len = |p: PathBuf| fs::metadata(p).map_or(0, |m| m.len());
        self.files.iter().map(|f| (len(dir.join(&f.name)) + len(part(dir, f))).min(f.size)).sum()
    }
}

/// Files picked by hand, copied in as `<name>.picked`: each that is the
/// list's own takes its name, the others are removed. An error says which
/// files are still wanted
pub fn take(manifest: &Manifest, dir: &Path) -> Result<(), String> {
    let (mut damaged, mut missing) = (Vec::new(), Vec::new());
    for file in &manifest.files {
        let picked = dir.join(format!("{}.picked", file.name));
        let done = dir.join(&file.name);
        if picked.exists() {
            if file.check(&picked).is_ok() {
                fs::rename(&picked, &done).map_err(|e| e.to_string())?;
                let _ = fs::remove_file(part(dir, file));
                continue;
            }
            let _ = fs::remove_file(&picked);
            damaged.push(file.name.as_str());
        } else if !fs::metadata(&done).is_ok_and(|m| m.len() == file.size) {
            missing.push(file.name.as_str());
        }
    }
    if !damaged.is_empty() {
        Err(format!("Not the right file: {}.", damaged.join(", ")))
    } else if !missing.is_empty() {
        Err(format!("Not in that folder: {}.", missing.join(", ")))
    } else {
        Ok(())
    }
}

fn part(dir: &Path, f: &File) -> PathBuf {
    dir.join(format!("{}.part", f.name))
}

/// Why a download ended early. What is on disk stays, to go on from
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    Asked,
    /// on mobile data, which the person has not allowed
    Metered,
    /// not what the manifest says: that file's part is removed
    Wrong,
    /// the server could not be reached, or the connection was lost
    Offline,
    /// no room left on the device for so many bytes more
    Full(u64),
    Failed(String),
}

impl Stopped {
    /// Whether it goes on by itself once the network allows
    pub fn waits(&self) -> bool {
        matches!(self, Stopped::Metered | Stopped::Offline)
    }

    pub fn words(&self) -> Option<String> {
        match self {
            Stopped::Asked => None,
            Stopped::Metered => Some("Waiting for Wi-Fi.".into()),
            Stopped::Wrong => Some("A downloaded file was damaged. Try again.".into()),
            Stopped::Offline => Some("No connection. It goes on by itself.".into()),
            Stopped::Full(more) => Some(format!("This {} is full. Make room for {:.1} GB, then press Resume.", if cfg!(any(target_os = "android", target_os = "ios")) { "phone" } else { "computer" }, (*more as f64 / 1e9).max(0.1))),
            Stopped::Failed(e) => Some(format!("Download stopped: {e}")),
        }
    }
}

pub struct Fetch<'a> {
    pub manifest: &'a Manifest,
    pub dir: &'a Path,
    pub cancel: &'a AtomicBool,
    /// bytes of the whole download on this device
    pub got: &'a AtomicU64,
    /// whether to stop for the network's sake, asked now and then
    pub metered: &'a dyn Fn() -> bool,
}

impl Fetch<'_> {
    pub fn run(&self) -> Result<(), Stopped> {
        if !self.manifest.published() {
            return Err(Stopped::Failed("the translation files are not published yet".into()));
        }
        fs::create_dir_all(self.dir).map_err(|e| Stopped::Failed(e.to_string()))?;
        for file in &self.manifest.files {
            self.got.store(self.manifest.here(self.dir), Ordering::SeqCst);
            self.one(file)?;
        }
        self.got.store(self.manifest.size(), Ordering::SeqCst);
        Ok(())
    }

    fn one(&self, file: &File) -> Result<(), Stopped> {
        let done = self.dir.join(&file.name);
        if fs::metadata(&done).is_ok_and(|m| m.len() == file.size) {
            return Ok(());
        }
        let failed = |e: &dyn std::fmt::Display| Stopped::Failed(e.to_string());
        let unwritten = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::StorageFull => Stopped::Full(self.manifest.size().saturating_sub(self.manifest.here(self.dir))),
            _ => failed(&e),
        };
        let part = part(self.dir, file);
        let mut have = fs::metadata(&part).map_or(0, |m| m.len());
        if have > file.size {
            fs::remove_file(&part).map_err(|e| failed(&e))?;
            have = 0;
        }
        while have < file.size {
            self.stop_here()?;
            let before = have;
            let agent: ureq::Agent = ureq::Agent::config_builder()
                // never in the clear, except from this machine itself (the tests' server)
                .https_only(!self.manifest.address.starts_with("http://127.0.0.1:"))
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .timeout_recv_body(Some(ANSWER))
                .build()
                .into();
            let mut ask = agent.get(format!("{}{}", self.manifest.address, file.name));
            if have > 0 {
                ask = ask.header("Range", format!("bytes={have}-"));
            }
            let answer = ask.call().map_err(|e| match e {
                ureq::Error::StatusCode(_) => failed(&e),
                _ => Stopped::Offline,
            })?;
            // a server that sends the whole file again starts it over
            if have > 0 && answer.status() != 206 {
                self.got.fetch_sub(have, Ordering::SeqCst);
                have = 0;
            }
            // written at `have`, not appended: Windows lets no append-only handle cut the file
            let mut out = fs::OpenOptions::new().create(true).write(true).truncate(false).open(&part).map_err(|e| failed(&e))?;
            out.set_len(have).map_err(|e| failed(&e))?;
            out.seek(SeekFrom::Start(have)).map_err(|e| failed(&e))?;
            let mut body = answer.into_body().into_reader();
            let mut chunk = vec![0; 64 * 1024];
            let mut looked = 0;
            while have < file.size {
                let n = match body.read(&mut chunk) {
                    Ok(n) => n,
                    // its time is over, and it brought something: on with the next
                    Err(e) if have > before && e.get_ref().and_then(|e| e.downcast_ref()).is_some_and(|e| matches!(e, ureq::Error::Timeout(_))) => break,
                    Err(_) => return Err(Stopped::Offline),
                };
                if self.cancel.load(Ordering::SeqCst) {
                    return Err(Stopped::Asked);
                }
                if n == 0 {
                    return Err(Stopped::Offline);
                }
                if have + n as u64 > file.size {
                    drop(out);
                    let _ = fs::remove_file(&part);
                    return Err(Stopped::Wrong);
                }
                out.write_all(&chunk[..n]).map_err(unwritten)?;
                have += n as u64;
                self.got.fetch_add(n as u64, Ordering::SeqCst);
                looked += n;
                if looked >= 4 << 20 {
                    looked = 0;
                    self.stop_here()?;
                }
            }
            out.sync_all().map_err(unwritten)?;
        }
        let right = file.check(&part).is_ok();
        // cancelled by a lock: the files are the next sitting's now
        if self.cancel.load(Ordering::SeqCst) {
            return Err(Stopped::Asked);
        }
        if !right {
            let _ = fs::remove_file(&part);
            return Err(Stopped::Wrong);
        }
        fs::rename(&part, &done).map_err(|e| failed(&e))
    }

    fn stop_here(&self) -> Result<(), Stopped> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(Stopped::Asked)
        } else if (self.metered)() {
            Err(Stopped::Metered)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_translate::pack::Part;
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;

    /// A server on this machine for one file: each connection is served
    /// `cut` bytes at most and closed; the Range asked for is kept
    fn serve(bytes: Vec<u8>, cuts: Vec<usize>, ranges: bool) -> (String, Arc<Mutex<Vec<u64>>>) {
        serve_and(bytes, cuts, ranges, drop)
    }

    /// `then`: what becomes of a connection served
    fn serve_and(bytes: Vec<u8>, cuts: Vec<usize>, ranges: bool, then: fn(TcpStream)) -> (String, Arc<Mutex<Vec<u64>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = asked.clone();
        std::thread::spawn(move || {
            let mut cuts = cuts.into_iter();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let mut from = 0;
                while let Some(Ok(line)) = lines.next() {
                    if line.is_empty() {
                        break;
                    }
                    if let Some(r) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        from = r.trim_end_matches('-').parse().unwrap();
                    }
                }
                kept.lock().unwrap().push(from);
                let start = if ranges { from as usize } else { 0 };
                let rest = &bytes[start..];
                let status = if start > 0 { "206 Partial Content" } else { "200 OK" };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let send = cuts.next().unwrap_or(rest.len()).min(rest.len());
                let _ = stream.write_all(&rest[..send]);
                then(stream);
            }
        });
        (address, asked)
    }

    fn manifest(address: &str, bytes: &[u8]) -> Manifest {
        let sha256 = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        let file = File { name: "model.gguf".into(), size: bytes.len() as u64, sha256, part: Part::Translate, model: String::new() };
        Manifest { address: address.into(), files: vec![file] }
    }

    fn run(m: &Manifest, dir: &Path, metered: bool) -> Result<(), Stopped> {
        Fetch { manifest: m, dir, cancel: &AtomicBool::new(false), got: &AtomicU64::new(0), metered: &|| metered }.run()
    }

    fn sample() -> Vec<u8> {
        (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect()
    }

    #[test]
    fn a_download_cut_off_goes_on_from_where_it_was() {
        let bytes = sample();
        let (address, asked) = serve(bytes.clone(), vec![100_000], true);
        let m = manifest(&address, &bytes);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(run(&m, dir.path(), false), Err(Stopped::Offline));
        assert!(!m.ready(dir.path()));
        assert_eq!(m.here(dir.path()), 100_000);
        run(&m, dir.path(), false).unwrap();
        assert!(m.ready(dir.path()));
        assert_eq!(fs::read(dir.path().join("model.gguf")).unwrap(), bytes);
        assert_eq!(*asked.lock().unwrap(), [0, 100_000]);
    }

    // a phone that left its Wi-Fi: nothing comes, and nothing says so
    #[test]
    fn a_connection_that_goes_silent_is_asked_anew_and_then_given_up() {
        let bytes = sample();
        let (address, asked) = serve_and(bytes.clone(), vec![100_000, 50_000, 0], true, std::mem::forget);
        let m = manifest(&address, &bytes);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(run(&m, dir.path(), false), Err(Stopped::Offline));
        assert_eq!(m.here(dir.path()), 150_000);
        run(&m, dir.path(), false).unwrap();
        assert_eq!(fs::read(dir.path().join("model.gguf")).unwrap(), bytes);
        assert_eq!(*asked.lock().unwrap(), [0, 100_000, 150_000, 150_000]);
    }

    /// A server that only sends on, each request to `to` with its name
    fn sends_on(to: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map(|l| l.unwrap());
                let name = lines.next().unwrap().split(' ').nth(1).unwrap().trim_start_matches('/').to_string();
                lines.find(|l| l.is_empty());
                write!(stream, "HTTP/1.1 302 Found\r\nLocation: {to}{name}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            }
        });
        address
    }

    // as the published address does, to a new one each time
    #[test]
    fn a_download_sent_on_to_another_host_goes_on_there_too() {
        let bytes = sample();
        let (there, asked) = serve(bytes.clone(), vec![100_000], true);
        let m = manifest(&sends_on(there), &bytes);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(run(&m, dir.path(), false), Err(Stopped::Offline));
        run(&m, dir.path(), false).unwrap();
        assert_eq!(fs::read(dir.path().join("model.gguf")).unwrap(), bytes);
        assert_eq!(*asked.lock().unwrap(), [0, 100_000]);
    }

    #[test]
    fn a_server_without_ranges_starts_the_file_over() {
        let bytes = sample();
        let (address, _) = serve(bytes.clone(), vec![100_000], false);
        let m = manifest(&address, &bytes);
        let dir = tempfile::tempdir().unwrap();
        assert!(run(&m, dir.path(), false).is_err());
        run(&m, dir.path(), false).unwrap();
        assert_eq!(fs::read(dir.path().join("model.gguf")).unwrap(), bytes);
    }

    #[test]
    fn a_file_that_is_not_the_manifests_is_not_kept() {
        let bytes = sample();
        let mut other = bytes.clone();
        other[5] ^= 1;
        let (address, _) = serve(other, vec![], true);
        let m = manifest(&address, &bytes);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(run(&m, dir.path(), false), Err(Stopped::Wrong));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn nothing_is_asked_for_on_mobile_data_unless_allowed() {
        let bytes = sample();
        let (address, asked) = serve(bytes.clone(), vec![], true);
        let m = manifest(&address, &bytes);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(run(&m, dir.path(), true), Err(Stopped::Metered));
        assert!(asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_name_that_leads_out_of_the_folder_is_refused() {
        let mut m = manifest("https://files.invalid/", b"x");
        m.files[0].name = "../model".into();
        assert!(!m.published());
    }

    #[test]
    fn the_shipped_pack_is_the_engines_and_has_an_address() {
        let m = shipped();
        assert_eq!(m.files, pack::pack().files);
        // a little over 1 GB, as the screen says before the download
        assert!((1_000_000_000..1_500_000_000).contains(&m.size()), "{}", m.size());
        assert!(m.published() && m.address.starts_with("https://") && m.address.ends_with('/'));
    }

    #[test]
    fn files_picked_by_hand_are_held_to_the_same_hashes() {
        let bytes = sample();
        let m = manifest("", &bytes);
        let dir = tempfile::tempdir().unwrap();
        assert!(take(&m, dir.path()).unwrap_err().starts_with("Not in that folder"));
        let picked = dir.path().join("model.gguf.picked");
        let mut other = bytes.clone();
        other[0] ^= 1;
        fs::write(&picked, &other).unwrap();
        assert!(take(&m, dir.path()).unwrap_err().starts_with("Not the right file"));
        assert!(!picked.exists() && !m.ready(dir.path()));
        fs::write(&picked, &bytes).unwrap();
        take(&m, dir.path()).unwrap();
        assert!(m.ready(dir.path()), "no address is needed");
    }
}
