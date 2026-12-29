//! Mods a person picks or drops on a server's page (docs/design/games.md,
//! Mods): each file as it is, a folder as a zip of it, to the server's box,
//! which checks and unpacks them itself.
use crate::games::{node_ask, Games, Known, Source, LOOK_WAIT};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use base64::Engine;
use commonty_games_core::catalogue::{Lies, ModSource, Mods, NOT_OURS};
use commonty_games_mods::File;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MOST: u64 = 256 << 20;
const MOST_FILES: usize = 10_000;
const DROP_KEPT: Duration = Duration::from_secs(60);
// while the person is asked
const ASKED_KEPT: Duration = Duration::from_secs(600);

/// One mod on a server whose source is known. `version`: Modrinth's id of it,
/// or Thunderstore's three numbers
pub(crate) struct Held {
    pub name: String,
    pub project: String,
    pub version: String,
}

/// A server's mods: each name with whether it is on, those whose source is
/// known, and whether its runner takes a new one in the place of an old in one
#[derive(Default)]
pub(crate) struct OnServer {
    pub all: BTreeMap<String, bool>,
    pub known: Vec<Held>,
    pub whole: bool,
}

/// What a Vintage Story mod says of itself: its zip's modinfo.json
pub(crate) fn modinfo(zip: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip)).ok()?;
    let name = z.file_names().filter_map(Result::ok).find(|n| n.eq_ignore_ascii_case("modinfo.json"))?.to_string();
    let mut out = vec![];
    z.by_name(&name).ok()?.take(1 << 20).read_to_end(&mut out).ok()?;
    Some(out)
}

// a mod's name on the server: a package's folder has no .zip
fn own_name(file: &str) -> &str {
    file.strip_suffix(".zip").unwrap_or(file)
}

impl OnServer {
    pub(crate) fn of<'a>(&'a self, project: &'a str) -> impl Iterator<Item = &'a Held> {
        self.known.iter().filter(move |h| h.project == project)
    }

    /// The older versions `f` takes the place of; None: it, or a newer one,
    /// is there alone, and nothing goes. `stands`: how Modrinth's versions there
    /// stand to `f`
    pub(crate) fn place_for(&self, f: &File, stands: Option<&BTreeMap<String, Ordering>>) -> Option<Vec<String>> {
        use commonty_games_mods::thunderstore::numbers;
        let stand = |h: &Held| match stands.and_then(|s| s.get(&h.version)) {
            Some(o) => *o,
            None => numbers(&h.version).cmp(&numbers(&f.version)),
        };
        let old: Vec<String> = self.of(&f.project).filter(|h| stand(h) == Ordering::Less).map(|h| h.name.clone()).collect();
        let there = self.of(&f.project).any(|h| stand(h) != Ordering::Less) || (old.is_empty() && self.all.contains_key(own_name(&f.file_name)));
        // two versions side by side are one again; a newer one than the source's stays
        if there && (old.is_empty() || self.of(&f.project).any(|h| stand(h) == Ordering::Greater)) { None } else { Some(old) }
    }
}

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

    /// The mods on the server whose source is known, with their versions there
    pub(crate) fn mods_held(&self, src: &dyn Source, k: &Known, m: &Mods, on: &Value) -> Result<OnServer, String> {
        use commonty_games_mods::{modrinth, thunderstore, Error};
        let mut held = OnServer { whole: on["updates"] == true, all: on["mods"].as_array().into_iter().flatten().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["on"] == true))).collect(), ..OnServer::default() };
        if held.all.is_empty() || !matches!(m.source, ModSource::Modrinth | ModSource::Thunderstore) {
            return Ok(held);
        }
        if m.source == ModSource::Thunderstore {
            held.known = held.all.keys().filter_map(|n| thunderstore::named(n).map(|(project, [a, b, c])| Held { name: n.clone(), project, version: format!("{a}.{b}.{c}") })).collect();
            return Ok(held);
        }
        // a server from before this cannot say them
        if !held.whole {
            return Ok(held);
        }
        let sums = self.ask(src, k, node_ask(&k.node, json!({ "do": "mod-sums" })), LOOK_WAIT)?["sums"].clone();
        for (name, sum) in sums.as_object().into_iter().flatten().filter_map(|(n, s)| Some((n, s.as_str()?))) {
            let said = match self.mod_file(src, sum)? {
                Some(is) => is,
                None => {
                    let is = match src.mods_get(&modrinth::file_url(sum)) {
                        Ok(b) => serde_json::from_slice::<Value>(&b).ok().and_then(|v| Some((v["project_id"].as_str()?.to_string(), v["id"].as_str()?.to_string()))),
                        Err(e) if e == Error::NotThere.to_string() => None,
                        Err(e) => return Err(e),
                    };
                    self.keep_mod_file(src, sum, is.clone())?;
                    is
                }
            };
            held.known.extend(said.map(|(project, version)| Held { name: name.clone(), project, version }));
        }
        Ok(held)
    }

    /// Which of the server's mods have a newer version for it: `modInstall`
    /// of its project puts that in the old one's place
    pub fn mods_newer(&self, src: &dyn Source, id: &str) -> Result<Value, String> {
        use commonty_games_mods::{ficsit, modrinth, thunderstore, Error};
        let (k, m, on) = self.mods_open(src, id)?;
        let get = |url: &str| -> Result<Value, String> { serde_json::from_slice(&src.mods_get(url)?).map_err(|_| "the mod source said something else".to_string()) };
        let mut newer = vec![];
        if m.source == ModSource::Ficsit {
            let Some(build) = on["build"].as_str() else { return Ok(json!({ "newer": [] })) };
            let held: Vec<(String, String)> = on["mods"].as_array().into_iter().flatten().filter_map(|m| Some((m["name"].as_str()?.into(), m["version"].as_str()?.into()))).collect();
            let names: Vec<String> = held.iter().map(|h| h.0.clone()).collect();
            let mut known = ficsit::Mods::new();
            for some in names.chunks(50) {
                known.append(&mut ficsit::read(&get(&ficsit::mods_url(some))?).map_err(|e| e.to_string())?);
            }
            for (name, version) in &held {
                let files = ficsit::choose(name, &held, build, &mut |r| {
                    let away: Vec<String> = r.iter().filter(|r| !known.contains_key(*r)).cloned().collect();
                    if !away.is_empty() {
                        known.append(&mut ficsit::read(&get(&ficsit::mods_url(&away)).map_err(Error::Network)?)?);
                    }
                    Ok(known.iter().filter(|(k, _)| r.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect())
                });
                match files {
                    Ok(files) => newer.extend(files.iter().find(|f| f.project == *name && f.version != *version).map(|f| json!({ "name": name, "project": name, "version": f.version }))),
                    Err(Error::Network(e)) => return Err(e),
                    // none that fits beside the others
                    Err(_) => {}
                }
            }
            return Ok(json!({ "newer": newer }));
        }
        let held = self.mods_held(src, &k, m, &on)?;
        let runs = match m.source {
            ModSource::Modrinth if !held.known.is_empty() => {
                let (g, _) = self.mods_of(src, &k)?;
                Some(self.mods_run_on(src, id, g, m)?)
            }
            _ => None,
        };
        let projects: std::collections::BTreeSet<&str> = held.known.iter().map(|h| h.project.as_str()).collect();
        for p in projects {
            let mut stands = BTreeMap::new();
            let url = match &runs {
                Some((loader, gv)) => modrinth::versions_url(p, loader, gv),
                None => thunderstore::package_url(p).ok_or("a package name")?,
            };
            let said = match get(&url) {
                Ok(v) => v,
                Err(e) if e == Error::NotThere.to_string() => continue,
                Err(e) => return Err(e),
            };
            let picked = match &runs {
                Some((loader, gv)) => {
                    stands = held.of(p).map(|h| (h.version.clone(), modrinth::against(&said, loader, gv, &h.version))).collect();
                    modrinth::pick(p, &said, loader, gv)
                }
                None => thunderstore::pick(&said),
            };
            // one with no version for this server's game any more stays as it is
            let Ok((f, _)) = picked else { continue };
            for name in held.place_for(&f, Some(&stands)).unwrap_or_default() {
                newer.push(json!({ "name": name, "project": p, "version": f.version }));
            }
        }
        Ok(json!({ "newer": newer }))
    }

    /// One mod to the server's box in the place of its older versions `old`
    pub(crate) fn mod_update(&self, src: &dyn Source, k: &Known, (f, bytes): (&File, &[u8]), how: (bool, Over), (old, held): (&[String], &OnServer)) -> Result<(), String> {
        if old.is_empty() || held.whole {
            return self.mod_send_instead(src, k, &f.file_name, bytes, how, old).map(|_| ());
        }
        // a server from before `instead`: the new one is in whole before the old one goes
        self.mod_send(src, k, &f.file_name, bytes, how.0, how.1)?;
        let req = |r: Value| self.ask(src, k, node_ask(&k.node, r), LOOK_WAIT).map_err(|e| format!("the new version is in, and the old one could not be taken out: {e}"));
        let own = own_name(&f.file_name);
        if !old.iter().any(|n| held.all.get(n) == Some(&true)) {
            req(json!({ "do": "mod-switch", "name": own, "on": false }))?;
        }
        for n in old.iter().filter(|n| *n != own) {
            req(json!({ "do": "mod-remove", "name": n }))?;
        }
        Ok(())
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
