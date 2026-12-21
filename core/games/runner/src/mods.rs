//! Mods in a server's mod folder (games.md, Mods): a file put in as it came
//! (a Modrinth jar, a dropped dll), or a package unpacked into a folder of its
//! own (Thunderstore's zips), each switched on and off by moving it out of
//! the folder the game loads from. All of it through the confined folder;
//! an archive's entry names are checked one by one, links in it are left
//! out, and its size is capped.
use crate::confined::Folder;
use commonty_games_core::catalogue::Mods;
use std::io::Read;

const OFF: &str = ".commonty/mods-off";
const MAX_ENTRIES: usize = 10_000;
const MAX_UNPACKED: u64 = 1 << 30;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Installed {
    pub name: String,
    pub on: bool,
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
    if !is_mod_name(name) {
        return Err(err("not a name a mod file can have"));
    }
    let is_zip = bytes.starts_with(b"PK\x03\x04") && name.to_ascii_lowercase().ends_with(".zip");
    let target = if is_zip { name[..name.len() - 4].to_string() } else { name.to_string() };
    if server.exists(&format!("{}/{target}", m.folder)) || server.exists(&format!("{}/{target}", off_dir(m))) {
        return Err(err("a mod by that name is already in"));
    }
    if is_zip {
        unpack(server, &format!("{}/{target}", m.folder), bytes)?;
    } else {
        server.write(&format!("{}/{target}", m.folder), bytes)?;
    }
    Ok(Installed { name: target, on: true })
}

fn unpack(server: &Folder, into: &str, bytes: &[u8]) -> std::io::Result<()> {
    unpack_from(server, into, std::io::Cursor::new(bytes))
}

/// An archive's files into a folder, each entry's name checked, links left
/// out, the whole capped; nothing written unless all of it reads.
pub(crate) fn unpack_from<R: Read + std::io::Seek>(server: &Folder, into: &str, archive: R) -> std::io::Result<()> {
    let mut z = zip::ZipArchive::new(archive).map_err(|e| err(&e.to_string()))?;
    if z.len() > MAX_ENTRIES {
        return Err(err("an archive with too many files"));
    }
    let mut total = 0u64;
    let mut files = Vec::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| err(&e.to_string()))?;
        if e.is_dir() || e.is_symlink() {
            continue;
        }
        // the name as written, checked by our rule: no `..`, no absolute path
        let name = e.name().map_err(|x| err(&x.to_string()))?.replace('\\', "/");
        if !commonty_games_core::catalogue::is_inside(&name) {
            return Err(err("an archive entry outside its folder"));
        }
        let mut out = Vec::new();
        (&mut e).take(MAX_UNPACKED - total + 1).read_to_end(&mut out)?;
        total += out.len() as u64;
        if total > MAX_UNPACKED {
            return Err(err("an archive that unpacks too large"));
        }
        files.push((name, out));
    }
    // all checked before anything is written: a bad archive leaves nothing
    for (name, out) in files {
        server.write(&format!("{into}/{name}"), &out)?;
    }
    Ok(())
}

pub fn list(server: &Folder, m: &Mods) -> std::io::Result<Vec<Installed>> {
    let mut out = Vec::new();
    for (dir, on) in [(m.folder.clone(), true), (off_dir(m), false)] {
        let mut names: Vec<String> = server
            .files_under(&dir)?
            .into_iter()
            .filter_map(|(p, _)| p.strip_prefix(&format!("{dir}/")).and_then(|r| r.split('/').next()).map(str::to_string))
            .collect();
        names.dedup();
        out.extend(names.into_iter().filter(|n| is_mod_name(n)).map(|name| Installed { name, on }));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub fn switch(server: &Folder, m: &Mods, name: &str, on: bool) -> std::io::Result<()> {
    if !is_mod_name(name) {
        return Err(err("not a mod name"));
    }
    let (from, to) = if on { (off_dir(m), m.folder.clone()) } else { (m.folder.clone(), off_dir(m)) };
    server.rename(&format!("{from}/{name}"), &format!("{to}/{name}"))
}

pub fn remove(server: &Folder, m: &Mods, name: &str) -> std::io::Result<()> {
    if !is_mod_name(name) {
        return Err(err("not a mod name"));
    }
    server.remove(&format!("{}/{name}", m.folder))?;
    server.remove(&format!("{}/{name}", off_dir(m)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::ModSource;
    use std::io::Write;

    fn mods() -> Mods {
        Mods { source: ModSource::Thunderstore, folder: "BepInEx/plugins".into(), loader: None, community: Some("valheim".into()) }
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
        assert_eq!(list(&s, &m).unwrap(), vec![Installed { name: "Extra.dll".into(), on: true }, Installed { name: "Jotunn".into(), on: true }]);
        assert_eq!(s.read("BepInEx/plugins/Jotunn/plugins/Jotunn.dll").unwrap(), b"dll");
        switch(&s, &m, "Jotunn", false).unwrap();
        assert!(!s.exists("BepInEx/plugins/Jotunn"));
        assert!(list(&s, &m).unwrap().contains(&Installed { name: "Jotunn".into(), on: false }));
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
}
