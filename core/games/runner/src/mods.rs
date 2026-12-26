//! Mods in a server's mod folder (games.md, Mods): a file put in as it came
//! (a Modrinth jar, a dropped dll), or a package unpacked into a folder of its
//! own (Thunderstore's zips, Satisfactory's), each switched on and off by
//! moving it out of the folder the game loads from. All of it through the
//! confined folder; an archive's entry names are checked one by one, links in
//! it are left out, its size is capped, and it is unpacked beside the mods and
//! moved in whole.
use crate::confined::Folder;
use commonty_games_core::catalogue::{is_inside, ModSource, Mods};
use std::io::{Read, Seek};

const OFF: &str = ".commonty/mods-off";
const NEW: &str = ".commonty/mods-new";
const OLD: &str = ".commonty/mods-old";
const MAX_ENTRIES: usize = 10_000;
const MAX_UNPACKED: u64 = 1 << 30;
/// a mod file at most, as the app fetches them
pub const MAX_FILE: u64 = 256 << 20;
// Satisfactory's mods that say GameFeature go one folder deeper
const FEATURES: &str = "GameFeatures";

/// said where the installed build can't be read
pub const NO_BUILD: &str = "this server's version of the game can't be read, so no mod was added and nothing on it changed. If it has never run, start it once";

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Installed {
    pub name: String,
    pub on: bool,
    /// as the mod says it itself, where its kind does
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

pub fn is_mod_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-+() ".contains(c))
}

fn off_dir(m: &Mods) -> String {
    format!("{OFF}/{}", m.folder.replace('/', "_"))
}

fn err(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string())
}

/// Put a mod in, switched on. A zip becomes a folder named after it; any
/// other file goes in as it is.
pub fn install(server: &Folder, m: &Mods, name: &str, bytes: &[u8]) -> std::io::Result<Installed> {
    install_from(server, m, name, std::io::Cursor::new(bytes), false)
}

/// The same from a file. With `replace` it takes the place of one of its name,
/// on or off as that was, once all of it is there.
pub fn install_from<R: Read + Seek>(server: &Folder, m: &Mods, name: &str, mut file: R, replace: bool) -> std::io::Result<Installed> {
    if !is_mod_name(name) {
        return Err(err("not a name a mod file can have"));
    }
    let mut head = [0u8; 4];
    let zipped = file.read_exact(&mut head).is_ok() && &head == b"PK\x03\x04";
    file.rewind()?;
    let is_zip = zipped && name.to_ascii_lowercase().ends_with(".zip");
    // a mod of one build can stop a server of another from starting: with the
    // build not known, nothing here is touched
    let built = match (&m.source, build(server, m)) {
        (ModSource::Ficsit, None) => return Err(err(NO_BUILD)),
        (_, b) => b.and_then(|b| b.parse::<u64>().ok()).unwrap_or(0),
    };
    let _ = server.remove(NEW);
    let made = (|| {
        let (target, deeper) = if m.source == ModSource::Ficsit {
            if !is_zip {
                return Err(err("not a mod of this game"));
            }
            unpack_from(server, &format!("{NEW}/mod"), file)?;
            let own = plugin_of(server, &format!("{NEW}/mod"))?;
            if let Some(asks) = own.asks.as_ref().filter(|a| !suits(built, a)) {
                return Err(err(&format!("{} is for game version {asks}, and this server runs {built}", own.name)));
            }
            (own.name, own.feature)
        } else if is_zip {
            unpack_from(server, &format!("{NEW}/mod"), file)?;
            (name[..name.len() - 4].to_string(), false)
        } else {
            let mut out = server.create(&format!("{NEW}/mod"))?;
            std::io::copy(&mut file, &mut out)?;
            out.sync_all()?;
            (name.to_string(), false)
        };
        if !is_mod_name(&target) {
            return Err(err("not a name a mod can have"));
        }
        let had = place(server, m, &target);
        if had.is_some() && !replace {
            return Err(err("a mod by that name is already in"));
        }
        let on = had.as_ref().is_none_or(|(_, on)| *on);
        let base = if on { m.folder.clone() } else { off_dir(m) };
        let to = if deeper { format!("{base}/{FEATURES}/{target}") } else { format!("{base}/{target}") };
        server.remove(OLD)?;
        if let Some((at, _)) = &had {
            server.rename(at, &format!("{OLD}/mod"))?;
        }
        if let Err(e) = server.rename(&format!("{NEW}/mod"), &to) {
            if let Some((at, _)) = &had {
                server.rename(&format!("{OLD}/mod"), at)?;
            }
            return Err(e);
        }
        let _ = server.remove(OLD);
        Ok(Installed { version: version_of(server, m, &to, &target), name: target, on })
    })();
    let _ = server.remove(NEW);
    made
}

// where a mod is, and whether it is on
fn place(server: &Folder, m: &Mods, name: &str) -> Option<(String, bool)> {
    [(m.folder.clone(), true), (off_dir(m), false)]
        .into_iter()
        .flat_map(|(dir, on)| [(format!("{dir}/{name}"), on), (format!("{dir}/{FEATURES}/{name}"), on)])
        .find(|(p, _)| (m.source == ModSource::Ficsit || !p.contains(FEATURES)) && server.exists(p))
}

struct Plugin {
    name: String,
    feature: bool,
    /// the builds of the game it is for, where it says
    asks: Option<String>,
}

/// Satisfactory's mod as its own `.uplugin` has it: its folder must be named
/// as that file is, or the game does not load it
fn plugin_of(server: &Folder, dir: &str) -> std::io::Result<Plugin> {
    let mut found = server.files_under(dir)?.into_iter().filter_map(|(p, _)| {
        let name = p.strip_prefix(&format!("{dir}/"))?.strip_suffix(".uplugin")?;
        (!name.contains('/')).then(|| (name.to_string(), p.clone()))
    });
    let (Some((name, path)), None) = (found.next(), found.next()) else { return Err(err("not a mod of this game")) };
    let says = said(server, &path).ok_or_else(|| err("a mod that does not say what it is"))?;
    Ok(Plugin { name, feature: says["GameFeature"] == true, asks: says["GameVersion"].as_str().map(String::from) })
}

fn said(server: &Folder, path: &str) -> Option<serde_json::Value> {
    let bytes = server.read(path).ok()?;
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

fn version_of(server: &Folder, m: &Mods, at: &str, name: &str) -> Option<String> {
    if m.source != ModSource::Ficsit {
        return None;
    }
    let says = said(server, &format!("{at}/{name}.uplugin"))?;
    ["SemVersion", "VersionName"].iter().find_map(|k| says[*k].as_str()).map(String::from)
}

/// An archive's files into a new folder, each entry's name checked, links left
/// out, the whole capped; a bad archive leaves nothing behind.
fn unpack_from<R: Read + Seek>(server: &Folder, into: &str, archive: R) -> std::io::Result<()> {
    let mut z = zip::ZipArchive::new(archive).map_err(|e| err(&e.to_string()))?;
    if z.len() > MAX_ENTRIES {
        return Err(err("an archive with too many files"));
    }
    let written = (|| {
        let mut total = 0u64;
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| err(&e.to_string()))?;
            if e.is_dir() || e.is_symlink() {
                continue;
            }
            // the name as written, checked by our rule: no `..`, no absolute path
            let name = e.name().map_err(|x| err(&x.to_string()))?.replace('\\', "/");
            if !is_inside(&name) {
                return Err(err("an archive entry outside its folder"));
            }
            let mut out = server.create(&format!("{into}/{name}"))?;
            total += std::io::copy(&mut (&mut e).take(MAX_UNPACKED - total + 1), &mut out)?;
            if total > MAX_UNPACKED {
                return Err(err("an archive that unpacks too large"));
            }
        }
        if total == 0 { Err(err("an archive with nothing in it")) } else { Ok(()) }
    })();
    if written.is_err() {
        let _ = server.remove(into);
    }
    written
}

pub fn list(server: &Folder, m: &Mods) -> std::io::Result<Vec<Installed>> {
    let mut out = Vec::new();
    for (dir, on) in [(m.folder.clone(), true), (off_dir(m), false)] {
        let mut names: Vec<(String, String)> = server
            .files_under(&dir)?
            .into_iter()
            .filter_map(|(p, _)| {
                let mut parts = p.strip_prefix(&format!("{dir}/"))?.split('/');
                let first = parts.next()?;
                Some(match parts.next() {
                    Some(second) if m.source == ModSource::Ficsit && first == FEATURES => (second.to_string(), format!("{dir}/{FEATURES}/{second}")),
                    _ => (first.to_string(), format!("{dir}/{first}")),
                })
            })
            .collect();
        names.sort();
        names.dedup();
        out.extend(names.into_iter().filter(|(n, _)| is_mod_name(n)).map(|(name, at)| Installed { version: version_of(server, m, &at, &name), name, on }));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub fn switch(server: &Folder, m: &Mods, name: &str, on: bool) -> std::io::Result<()> {
    if !is_mod_name(name) {
        return Err(err("not a mod name"));
    }
    let (at, is) = place(server, m, name).ok_or_else(|| err("no mod by that name"))?;
    if is == on {
        return Ok(());
    }
    let (from, to) = if on { (off_dir(m), m.folder.clone()) } else { (m.folder.clone(), off_dir(m)) };
    server.rename(&at, &at.replacen(&from, &to, 1))
}

pub fn remove(server: &Folder, m: &Mods, name: &str) -> std::io::Result<()> {
    if !is_mod_name(name) {
        return Err(err("not a mod name"));
    }
    while let Some((at, _)) = place(server, m, name) {
        server.remove(&at)?;
    }
    Ok(())
}

/// The build of the game that is installed: the number in `Changelist` of the
/// one file the catalogue names. ficsit.app's own manager reads the same
/// (ficsit-cli 0.7.1, cli/platforms.go and cli/installations.go). None for a
/// file that is not there, is no JSON or has no such number
pub fn build(server: &Folder, m: &Mods) -> Option<String> {
    let n = said(server, m.build.as_ref()?)?["Changelist"].as_u64()?;
    (n > 0).then(|| n.to_string())
}

/// Whether a build is what a mod's `GameVersion` asks: `>=416835 <463029`.
/// One not understood is met by nothing
fn suits(build: u64, asks: &str) -> bool {
    let op = |c: char| "<>=^~".contains(c);
    asks.split("||").any(|all| {
        let mut words = all.split_whitespace();
        while let Some(w) = words.next() {
            let w = if w.chars().all(op) { format!("{w}{}", words.next().unwrap_or_default()) } else { w.to_string() };
            let (op, n) = w.split_at(w.find(|c| !op(c)).unwrap_or(w.len()));
            let Ok(n) = n.split('.').next().unwrap_or_default().parse::<u64>() else { return false };
            let ok = match op {
                ">=" => build >= n,
                ">" => build > n,
                "<=" => build <= n,
                "<" => build < n,
                "" | "=" | "==" | "^" | "~" => build == n,
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn mods() -> Mods {
        Mods { source: ModSource::Thunderstore, folder: "BepInEx/plugins".into(), loader: None, community: Some("valheim".into()), build: None, players: Default::default() }
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (n, b) in entries {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn install_switch_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = mods();
        install(&s, &m, "Jotunn.zip", &zip_of(&[("manifest.json", b"{}"), ("plugins/Jotunn.dll", b"dll")])).unwrap();
        install(&s, &m, "Extra.dll", b"MZ").unwrap();
        assert!(install(&s, &m, "Extra.dll", b"MZ").is_err());
        assert_eq!(list(&s, &m).unwrap(), vec![Installed { name: "Extra.dll".into(), on: true, version: None }, Installed { name: "Jotunn".into(), on: true, version: None }]);
        assert_eq!(s.read("BepInEx/plugins/Jotunn/plugins/Jotunn.dll").unwrap(), b"dll");
        switch(&s, &m, "Jotunn", false).unwrap();
        assert!(!s.exists("BepInEx/plugins/Jotunn"));
        assert!(list(&s, &m).unwrap().contains(&Installed { name: "Jotunn".into(), on: false, version: None }));
        switch(&s, &m, "Jotunn", true).unwrap();
        remove(&s, &m, "Jotunn").unwrap();
        assert_eq!(list(&s, &m).unwrap().len(), 1);
        assert!(install(&s, &m, "../x.dll", b"MZ").is_err() && install(&s, &m, ".hidden", b"x").is_err());
    }

    #[test]
    fn zip_slip_and_links_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let server = tmp.path().join("server");
        let s = Folder::open(&server).unwrap();
        let m = mods();
        for bad in ["../../evil.dll", "/etc/evil", "a/../../b", "a\\..\\..\\b"] {
            assert!(install(&s, &m, "Bad.zip", &zip_of(&[("ok.txt", b"x"), (bad, b"x")])).is_err(), "{bad}");
            assert!(!s.exists("BepInEx/plugins/Bad"), "nothing of a bad archive is written");
        }
        // a link the game planted at the mod folder is not followed
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(server.join("BepInEx")).unwrap();
        std::os::unix::fs::symlink(&outside, server.join("BepInEx/plugins")).unwrap();
        assert!(install(&s, &m, "Good.dll", b"MZ").is_err());
        assert!(install(&s, &m, "Good.zip", &zip_of(&[("a.dll", b"x")])).is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    fn satisfactory() -> Mods {
        Mods { source: ModSource::Ficsit, folder: "FactoryGame/Mods".into(), loader: None, community: None, build: Some("Engine/Binaries/Linux/FactoryServer-Linux-Shipping.version".into()), players: Default::default() }
    }

    #[test]
    fn a_satisfactory_mod_goes_where_its_own_file_says() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = satisfactory();
        s.write(m.build.as_ref().unwrap(), b"{\"Changelist\":520140}").unwrap();
        let sml = |v: &str| zip_of(&[("SML.uplugin", format!("\u{feff}{{\"SemVersion\":\"{v}\"}}").as_bytes()), ("Binaries/Linux/libSML.so", v.as_bytes())]);
        // whatever it was sent as, its folder is its plugin's name
        assert_eq!(install(&s, &m, "other.zip", &sml("3.12.0")).unwrap(), Installed { name: "SML".into(), on: true, version: Some("3.12.0".into()) });
        assert!(s.exists("FactoryGame/Mods/SML/SML.uplugin"));
        let feature = zip_of(&[("Deep.uplugin", b"{\"VersionName\":\"1.0.0\",\"GameFeature\":true}")]);
        install(&s, &m, "Deep.zip", &feature).unwrap();
        assert!(s.exists("FactoryGame/Mods/GameFeatures/Deep/Deep.uplugin"));
        assert_eq!(list(&s, &m).unwrap().iter().map(|i| (i.name.as_str(), i.version.as_deref().unwrap(), i.on)).collect::<Vec<_>>(), [("Deep", "1.0.0", true), ("SML", "3.12.0", true)]);
        // one deeper goes off, on and away like the others
        switch(&s, &m, "Deep", false).unwrap();
        assert!(!s.exists("FactoryGame/Mods/GameFeatures/Deep"));
        switch(&s, &m, "Deep", true).unwrap();
        assert!(s.exists("FactoryGame/Mods/GameFeatures/Deep"));
        remove(&s, &m, "Deep").unwrap();
        // a newer one takes its place, on or off as it was, nothing of the old left
        assert!(install(&s, &m, "SML.zip", &sml("3.12.1")).is_err());
        switch(&s, &m, "SML", false).unwrap();
        install_from(&s, &m, "SML.zip", std::io::Cursor::new(sml("3.12.1")), true).unwrap();
        assert_eq!(list(&s, &m).unwrap(), [Installed { name: "SML".into(), on: false, version: Some("3.12.1".into()) }]);
        // a bad one leaves the one that was there, and nothing of its own
        for bad in [zip_of(&[("readme.txt", b"x")]), zip_of(&[("A.uplugin", b"{}"), ("B.uplugin", b"{}")]), zip_of(&[("SML.uplugin", b"not json")]), zip_of(&[("SML.uplugin", b"{}"), ("../../x", b"x")]), b"MZ".to_vec()] {
            assert!(install_from(&s, &m, "SML.zip", std::io::Cursor::new(bad), true).is_err());
        }
        assert_eq!(list(&s, &m).unwrap()[0].version.as_deref(), Some("3.12.1"));
        assert!(!s.exists(NEW) && !s.exists(OLD));
    }

    // every file under the server, with what is in it
    fn all(at: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        let mut todo = vec![at.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if e.is_dir() { todo.push(e) } else { let b = std::fs::read(&e).unwrap(); out.insert(e, b); }
            }
        }
        out
    }

    #[test]
    fn a_build_that_is_missing_or_wrong_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = satisfactory();
        let at = m.build.clone().unwrap();
        let sml = |asks: &str| zip_of(&[("SML.uplugin", format!("{{\"SemVersion\":\"3.12.1\",\"GameVersion\":\"{asks}\"}}").as_bytes()), ("Binaries/Linux/libSML.so", b"so")]);
        // a server's folder with a mod of its own and other programs' files
        s.write("FactoryGame/Mods/Own/Own.uplugin", b"{}").unwrap();
        s.write("Engine/Binaries/Linux/CrashReportClient.version", b"{\"Changelist\":7}").unwrap();
        let add = |file: Option<&[u8]>, asks: &str| {
            let _ = s.remove(&at);
            if let Some(b) = file { s.write(&at, b).unwrap(); }
            let before = all(tmp.path());
            let r = install(&s, &m, "SML.zip", &sml(asks)).map_err(|e| e.to_string());
            if r.is_err() { assert_eq!(all(tmp.path()), before); }
            r
        };
        let bad: [Option<&[u8]>; 8] = [None, Some(b""), Some(b"520140"), Some(b"not json"), Some(b"{}"), Some(b"{\"Changelist\":0}"), Some(b"{\"Changelist\":\"520140\"}"), Some(b"{\"Changelist\":-1}")];
        for file in bad {
            assert_eq!(add(file, ">=520140").unwrap_err(), NO_BUILD);
            assert_eq!(build(&s, &m), None);
        }
        // a build the mod is not for, and one it does not say in a way we know
        let is: Option<&[u8]> = Some(b"{\"MajorVersion\":5,\"Changelist\":463028,\"CompatibleChangelist\":1,\"BranchName\":\"x\"}");
        assert_eq!(add(is, ">=520140").unwrap_err(), "SML is for game version >=520140, and this server runs 463028");
        assert!(add(is, "soon").is_err() && add(is, ">=416835 <463028").is_err());
        assert_eq!(build(&s, &m).as_deref(), Some("463028"));
        assert!(add(is, ">= 416835 <463029").unwrap().on);
        assert_eq!(build(&s, &mods()), None);
    }

    // By hand, on the real files the mods crate's own by-hand test left in
    // $MODS_OUT; with $SERVER, into a copy of a real server's folder
    #[test]
    #[ignore = "needs real mod files"]
    fn real_satisfactory_mods_go_in() {
        let tmp = tempfile::tempdir().unwrap();
        let at = std::env::var("SERVER").map(std::path::PathBuf::from).unwrap_or(tmp.path().to_path_buf());
        let s = Folder::open(&at).unwrap();
        let m = satisfactory();
        if std::env::var("SERVER").is_err() {
            s.write(m.build.as_ref().unwrap(), b"{\"Changelist\":520140}").unwrap();
        }
        println!("build {:?}", build(&s, &m));
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("MODS_OUT").unwrap()).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        for f in &files {
            let name = f.file_name().unwrap().to_str().unwrap().split_once('-').unwrap().1.to_string();
            let put = install_from(&s, &m, &name, std::fs::File::open(f).unwrap(), true).unwrap();
            println!("{put:?}");
        }
        for (p, n) in s.files_under("FactoryGame/Mods").unwrap() { println!("{n:>9} {p}"); }
        let on = list(&s, &m).unwrap();
        assert!(on.len() >= files.len() && on.iter().all(|i| i.version.is_some()));
        // off, on and away again leaves none of it
        for i in on {
            switch(&s, &m, &i.name, false).unwrap();
            assert!(!s.exists(&format!("FactoryGame/Mods/{}", i.name)));
            switch(&s, &m, &i.name, true).unwrap();
            remove(&s, &m, &i.name).unwrap();
        }
        assert!(s.files_under("FactoryGame/Mods").unwrap().is_empty());
    }
}
