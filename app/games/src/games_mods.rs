//! Mods a person picks or drops on a server's page (docs/design/games.md,
//! Mods): each file as it is, a folder as a zip of it, to the server's box,
//! which checks and unpacks them itself.
use crate::games::{Games, Source};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use base64::Engine;
use commonty_games_core::catalogue::{Lies, ModSource, NOT_OURS};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MOST: u64 = 256 << 20;
const MOST_FILES: usize = 10_000;
const DROP_KEPT: Duration = Duration::from_secs(60);
// while the person is asked
const ASKED_KEPT: Duration = Duration::from_secs(600);

/// What a mod may take the place of
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Over {
    None,
    /// an older one that was added here
    Added,
    /// one a person laid in the server's folder too: they said so
    Laid,
}

/// Files dropped on the window, until the page asks for them, and those that
/// wait for the person's answer about one server; till the app locks
#[derive(Default)]
pub struct Dropped {
    new: Option<(Vec<PathBuf>, Instant)>,
    asked: Option<(String, Vec<PathBuf>, Instant)>,
}
impl OfSitting for Dropped {
    const APP: &'static str = "games";
}

/// Files dropped on the window: the page asks for them (`modDropped`) and is
/// never told their paths
pub fn dropped(device: &Device, paths: Vec<PathBuf>) {
    device.this_sitting().and_then(|s| s.memory(|d: &mut Dropped| d.new = Some((paths, Instant::now()))));
}

pub(crate) fn keep_asked(device: &Device, id: &str, paths: Vec<PathBuf>) {
    device.this_sitting().and_then(|s| s.memory(|d: &mut Dropped| d.asked = Some((id.to_string(), paths, Instant::now()))));
}

pub(crate) fn take_asked(device: &Device, id: &str) -> Vec<PathBuf> {
    let d = device.this_sitting().and_then(|s| s.memory(|d: &mut Dropped| d.asked.take_if(|a| a.0 == id))).flatten();
    d.filter(|(_, _, at)| at.elapsed() < ASKED_KEPT).map(|(_, p, _)| p).unwrap_or_default()
}

pub(crate) fn take_dropped(device: &Device) -> Vec<PathBuf> {
    let d = device.this_sitting().and_then(|s| s.memory(|d: &mut Dropped| d.new.take())).flatten();
    d.filter(|(_, at)| at.elapsed() < DROP_KEPT).map(|(p, _)| p).unwrap_or_default()
}

/// One picked file or folder as the box takes it: a name, and its bytes
fn read(path: &Path, folders: bool) -> Result<(String, Vec<u8>), String> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("a name that can't be read")?.to_string();
    let odd = |e: std::io::Error| format!("{name}: {e}");
    let large = || format!("{name} is larger than the 256 MB a mod may be");
    let meta = std::fs::metadata(path).map_err(odd)?;
    if !meta.is_dir() {
        if meta.len() > MOST {
            return Err(large());
        }
        return Ok((name.clone(), std::fs::read(path).map_err(odd)?));
    }
    if !folders {
        return Err(format!("{name} is a folder: this game's mods are single files"));
    }
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut left = vec![(path.to_path_buf(), name.clone())];
    let (mut files, mut bytes) = (0, 0);
    while let Some((dir, at)) = left.pop() {
        for e in std::fs::read_dir(&dir).map_err(odd)? {
            let e = e.map_err(odd)?;
            let kind = e.file_type().map_err(odd)?;
            let inner = format!("{at}/{}", e.file_name().to_str().ok_or("a name that can't be read")?);
            // a link may point anywhere on this computer: it does not go along
            if kind.is_dir() {
                left.push((e.path(), inner));
            } else if kind.is_file() {
                files += 1;
                bytes += e.metadata().map_err(odd)?.len();
                if files > MOST_FILES || bytes > 4 * MOST {
                    return Err(large());
                }
                z.start_file(inner, opts).map_err(|x| format!("{name}: {x}"))?;
                std::io::copy(&mut std::fs::File::open(e.path()).map_err(odd)?, &mut z).map_err(odd)?;
            }
        }
    }
    if files == 0 {
        return Err(format!("{name} is empty"));
    }
    let out = z.finish().map_err(|x| format!("{name}: {x}"))?.into_inner();
    if out.len() as u64 > MOST { Err(large()) } else { Ok((format!("{name}.zip"), out)) }
}

impl Games {
    /// The files and folders into the server's mods, one that is there
    /// already replaced. One a person laid in the server's folder themselves
    /// is not without `over`: the answer names it (`ask`), and it waits, with
    /// those after it, for the page to come back with the person's yes
    pub fn mods_put(&self, src: &dyn Source, id: &str, paths: &[PathBuf], over: bool) -> Result<Value, String> {
        if paths.is_empty() {
            if over {
                return Err("add the file again: this waited too long".into());
            }
            return Ok(json!({}));
        }
        let (k, m, on) = self.mods_open(src, id)?;
        if m.source == ModSource::Files && on["files"] != true {
            return Err("this server was made before mods for this game: its Mods tab says how it gets them".into());
        }
        // all of them are read before any of them goes
        let mut whole = vec![];
        for p in paths {
            whole.push(read(p, m.kind != Lies::Whole)?);
        }
        let mut left_out = 0;
        for (i, (name, bytes)) in whole.iter().enumerate() {
            // the yes was for the one asked about
            let may = if over && i == 0 { Over::Laid } else { Over::Added };
            let r = self.mod_send(src, &k, name, bytes, on["pieces"] == true, may);
            if let Some(which) = r.as_ref().err().and_then(|e| e.split_once(NOT_OURS)).map(|(w, _)| w.trim().to_string()) {
                src.ask_first(id, paths[i..].to_vec());
                self.look_soon(src, id)?;
                return Ok(json!({ "restart": i > 0, "leftOut": left_out, "ask": which }));
            }
            let r = r.map_err(|e| format!("{name}: {e}"));
            if r.is_err() {
                self.look_soon(src, id)?;
            }
            left_out += r?["left_out"].as_u64().unwrap_or(0);
        }
        self.look_soon(src, id)?;
        Ok(json!({ "restart": true, "leftOut": left_out }))
    }

    /// A code for the mods that are on, which a player's mod manager
    /// (r2modman, Thunderstore's own) takes: with it they get the same ones at
    /// the same versions, and the loader. What Thunderstore does not have is
    /// named, to be put in by hand
    pub fn mod_code(&self, src: &dyn Source, id: &str) -> Result<Value, String> {
        use commonty_games_mods::thunderstore;
        let k = self.known(src, id)?;
        let (g, _) = self.mods_of(src, &k)?;
        let loader = thunderstore::loader(&g.id).ok_or("this game's mods have no code")?;
        let on = self.mods_on(src, &k)?;
        let (mut mods, mut by_hand) = (vec![], vec![]);
        for name in on["mods"].as_array().into_iter().flatten().filter(|m| m["on"] == true).filter_map(|m| m["name"].as_str()) {
            match thunderstore::named(name) {
                Some(m) => mods.push(m),
                None => by_hand.push(name),
            }
        }
        if mods.is_empty() {
            return Err("none of the mods that are on came from Thunderstore, so there is no code for them".into());
        }
        if !mods.iter().any(|(p, _)| p.ends_with(loader.rsplit('/').next().unwrap_or(loader))) {
            let url = thunderstore::package_url(loader).ok_or("a package name")?;
            let said = serde_json::from_slice(&src.mods_get(&url)?).map_err(|_| "Thunderstore said something else")?;
            let (file, _) = thunderstore::pick(&said).map_err(|e| e.to_string())?;
            mods.insert(0, thunderstore::named(file.file_name.trim_end_matches(".zip")).ok_or("Thunderstore said something else")?);
        }
        let odd = |e: &dyn std::fmt::Display| format!("the code was not made: {e}");
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file("export.r2x", zip::write::SimpleFileOptions::default()).map_err(|e| odd(&e))?;
        std::io::Write::write_all(&mut z, thunderstore::profile(&k.name, &mods).as_bytes()).map_err(|e| odd(&e))?;
        let whole = z.finish().map_err(|e| odd(&e))?.into_inner();
        let code = thunderstore::code(&src.mods_share(&base64::engine::general_purpose::STANDARD.encode(whole))?).map_err(|e| e.to_string())?;
        Ok(json!({ "code": code, "byHand": by_hand }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_goes_as_a_zip_of_it() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Better");
        std::fs::create_dir_all(dir.join("Config")).unwrap();
        std::fs::write(dir.join("ModInfo.xml"), "x").unwrap();
        std::fs::write(dir.join("Config/a.xml"), "y").unwrap();
        std::fs::write(tmp.path().join("secret"), "s").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("secret"), dir.join("link")).unwrap();
        let (name, bytes) = read(&dir, true).unwrap();
        assert_eq!(name, "Better.zip");
        let mut in_it: Vec<String> = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap().file_names().map(|n| n.unwrap().to_string()).collect();
        in_it.sort();
        assert_eq!(in_it, ["Better/Config/a.xml", "Better/ModInfo.xml"]);
        assert!(read(&dir, false).unwrap_err().contains("single files"));
        std::fs::create_dir(tmp.path().join("none")).unwrap();
        assert!(read(&tmp.path().join("none"), true).unwrap_err().contains("empty"));
        assert_eq!(read(&dir.join("ModInfo.xml"), true).unwrap(), ("ModInfo.xml".into(), b"x".to_vec()));
    }
}
