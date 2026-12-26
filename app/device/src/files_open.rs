//! A person's file opened in the app (docs/design/files.md, Opening): its bytes
//! by address, whole or a part, for the window's `photo:` scheme. The address
//! carries this sitting's token, so none outlives a lock.
use crate::device::{persons_file, persons_files, Device};
use crate::played::Played;
use crate::reads::{within, READ_DEADLINE};
use crate::sitting::OfSitting;
use std::io::{Read, Seek, SeekFrom};

/// The most given at once; a player asks again for what follows
const PART: u64 = 4 << 20;

#[derive(Default)]
struct Opening(Option<String>);
impl OfSitting for Opening {
    const APP: &'static str = "files";
}

impl Device {
    /// What the addresses of this sitting's files begin with
    pub fn files_token(&self) -> Result<String, String> {
        let s = self.this_sitting().ok_or("locked")?;
        let new = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
        s.memory(|o: &mut Opening| o.0.get_or_insert(new).clone()).ok_or_else(|| "locked".into())
    }

    /// The kind of address and the file's shown name in
    /// "/<token>/<kind>/<state>/<name>", where the state (its time and size)
    /// makes a changed file's address a new one and the name is in hex
    pub fn files_address(&self, path: &str) -> Result<(String, String), String> {
        self.unlocked_here()?;
        let mut parts = path.trim_start_matches('/').splitn(4, '/');
        if parts.next() != Some(self.files_token()?.as_str()) {
            return Err("no such file".into());
        }
        match (parts.next(), parts.next(), parts.next()) {
            (Some(kind), Some(_), Some(name)) => {
                let name = String::from_utf8(hex::decode(name).map_err(|_| "no such file")?).map_err(|_| "no such file")?;
                Ok((kind.into(), name))
            }
            _ => Err("no such file".into()),
        }
    }

    /// A part of the person's file shown as `name`, from `start`, at most
    /// `len` and PART. Never waits for a sync; for the boxes READ_DEADLINE
    pub fn file_part(&self, name: &str, start: u64, len: u64) -> Result<Played, String> {
        self.part(name, start, len.min(PART), u64::MAX)
    }

    /// The whole of one that is `most` or smaller
    pub fn file_whole(&self, name: &str, most: u64) -> Result<Vec<u8>, String> {
        self.part(name, 0, most, most).map(|p| p.bytes)
    }

    /// A file another one names: None where there is none. Of a folder ("parts/")
    /// the names of the files in it, one on each line
    pub fn file_beside(&self, name: &str, most: u64) -> Result<Option<Vec<u8>>, String> {
        let c = self.read_copy()?;
        let all = persons_files(&c);
        if name.ends_with('/') {
            let names: Vec<_> = all.iter().filter_map(|f| f.name.strip_prefix(name)).filter(|n| !n.contains(['/', '\n'])).collect();
            return Ok((!names.is_empty()).then(|| names.join("\n").into_bytes()));
        }
        if !all.iter().any(|f| f.name == name) { return Ok(None); }
        self.file_whole(name, most).map(Some)
    }

    fn part(&self, name: &str, start: u64, len: u64, most: u64) -> Result<Played, String> {
        let c = self.read_copy()?;
        let at = persons_file(&c, name)?;
        within(READ_DEADLINE, move || {
            let mut r = c.reader(&at).map_err(|e| e.to_string())?;
            let total = r.size();
            if total > most {
                return Err("too large to show".into());
            }
            if start >= total {
                return Err("past the file's end".into());
            }
            r.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
            let mut bytes = Vec::with_capacity(len.min(total - start) as usize);
            r.take(len).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            Ok(Played { bytes, start, total })
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use crate::device::tests::{device, old_device};
    use commonty_app_core::lock::Why;

    // by this sitting's address alone, a part at a time, and the person's own files only
    #[test]
    fn a_file_is_opened_by_this_sittings_address_a_part_at_a_time() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let film: Vec<u8> = (0..9_000_000u32).map(|i| (i % 251) as u8).collect();
        d.with_client_mut(|c| {
            for (at, b) in [("a 100%/film.mp4", &film[..]), ("photos/state", b"app"), ("empty", b"")] {
                c.put(at, b).map_err(|e| e.to_string())?;
            }
            Ok(())
        }).unwrap();
        let t = d.files_token().unwrap();
        assert_eq!(t, d.files_token().unwrap());
        assert_eq!(d.files_address(&format!("/{t}/fv/1-2/{}", hex::encode("a 100%/film.mp4"))).unwrap(), ("fv".to_string(), "a 100%/film.mp4".to_string()));
        for bad in [format!("/{t}/fv/1-2"), format!("/x/fv/1-2/{}", hex::encode("empty")), format!("/{t}/fv/1-2/ff"), format!("/{t}/fv/1-2/empty"), "/".into()] {
            assert!(d.files_address(&bad).is_err(), "{bad}");
        }
        let p = d.file_part("a 100%/film.mp4", 4_194_000, 1000).unwrap();
        assert_eq!((p.start, p.total, &p.bytes[..]), (4_194_000, 9_000_000, &film[4_194_000..4_195_000]));
        assert_eq!(d.file_part("a 100%/film.mp4", 0, u64::MAX).unwrap().bytes.len() as u64, super::PART);
        assert_eq!(d.file_part("a 100%/film.mp4", 8_999_999, 10).unwrap().bytes, film[8_999_999..]);
        assert!(d.file_part("a 100%/film.mp4", 9_000_000, 1).is_err());
        assert!(d.file_part("photos/state", 0, 1).is_err(), "an app's");
        assert!(d.file_part("empty", 0, 1).is_err());
        assert!(d.file_whole("a 100%/film.mp4", 8_999_999).is_err());
        assert_eq!(d.file_whole("a 100%/film.mp4", 9_000_000).unwrap(), film);
        // one named by another: the person's own alone, and a folder's names
        assert_eq!(d.file_beside("a 100%/film.mp4", 9_000_000).unwrap().unwrap(), film);
        assert!(d.file_beside("a 100%/film.mp4", 10).is_err());
        assert_eq!(d.file_beside("a 100%/", 10).unwrap().unwrap(), b"film.mp4");
        for none in ["a 100%/other.fg", "photos/state", "photos/", "../empty", "a 100%"] { assert_eq!(d.file_beside(none, 10).unwrap(), None, "{none}"); }
        // locked: no address, and the old one opens nothing after
        d.lock(Why::Asked);
        assert!(d.files_token().is_err() && d.file_part("a 100%/film.mp4", 0, 1).is_err());
        d.unlock(Some("654321")).unwrap();
        assert!(d.files_address(&format!("/{t}/fv/1-2/{}", hex::encode("empty"))).is_err());
    }
}
