//! Minecraft Bedrock's add-ons (games.md, Mods). One file a person puts in is
//! one add-on: a pack, or several (what the server does, what players see),
//! each a folder with a `manifest.json` that says what it is. Every pack lies
//! in the server's folder for its kind, under its own id; the world names the
//! ones it uses, which is done at each start. One that is off is not named.
use crate::confined::Folder;
use crate::mods::{self, ends, err, unpack_from, Installed, Put, MAX_UNPACKED, NEW};
use crate::shipped;
use commonty_games_core::catalogue::{is_inside, Mods, NOT_OURS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Seek};

pub const RECORD: &str = ".commonty/packs.json";
const LOOKS: &str = "resource_packs";
// files packed in the file that was put in
const MOST_INNER: usize = 32;
// a manifest or a list: read whole into this machine's memory
const MOST_TEXT: u64 = 1 << 20;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Kept {
    addons: Vec<Addon>,
    /// every pack ever put in: the ones a world may still name that are ours
    /// to take out of it
    #[serde(default)]
    known: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Addon {
    name: String,
    on: bool,
    packs: Vec<Pack>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pack {
    id: String,
    version: [u64; 3],
    /// what players see and hear; else what the server does
    looks: bool,
}

impl Pack {
    fn at(&self, m: &Mods) -> String {
        format!("{}/{}", if self.looks { LOOKS } else { &m.folder }, self.id)
    }
}

// the record names folders that are removed: an id in it is only ever an id
fn kept(server: &Folder) -> std::io::Result<Kept> {
    let bytes = server.read_small(RECORD, MOST_TEXT)?;
    if bytes.is_empty() {
        return Ok(Kept::default());
    }
    let k: Kept = serde_json::from_slice(&bytes).map_err(|_| err("the list of add-ons can't be read"))?;
    if k.addons.iter().flat_map(|a| &a.packs).any(|p| id(&p.id).as_ref() != Some(&p.id)) {
        return Err(err("the list of add-ons can't be read"));
    }
    Ok(k)
}

// one that can't be read holds up nothing else: the packs it named are then
// like any a person laid there
fn kept_or_none(server: &Folder) -> Kept {
    kept(server).unwrap_or_default()
}

/// Whether a backup can hold the add-ons
pub fn readable(server: &Folder) -> bool {
    kept(server).is_ok()
}

fn keep(server: &Folder, k: &Kept) -> std::io::Result<()> {
    server.write(RECORD, &serde_json::to_vec(k)?)
}

fn id(s: &str) -> Option<String> {
    let whole = s.len() == 36 && s.bytes().enumerate().all(|(i, b)| if [8, 13, 18, 23].contains(&i) { b == b'-' } else { b.is_ascii_hexdigit() });
    whole.then(|| s.to_ascii_lowercase())
}

/// `[1, 2, 3]`, or the newer `"1.2.3"`
fn version(v: &Value) -> Option<[u64; 3]> {
    let all: Vec<u64> = match v {
        Value::Array(a) => a.iter().map(Value::as_u64).collect::<Option<_>>()?,
        Value::String(s) => s.split(['-', '+']).next()?.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?,
        _ => return None,
    };
    all.try_into().ok()
}

/// JSON without its comments, which the game allows in a manifest
fn uncommented(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut c = text.chars().peekable();
    let mut quoted = false;
    while let Some(x) = c.next() {
        match (quoted, x, c.peek()) {
            (true, '\\', _) => {
                out.push(x);
                out.extend(c.next());
            }
            (_, '"', _) => {
                quoted = !quoted;
                out.push(x);
            }
            (false, '/', Some('/')) => {
                while c.next_if(|n| *n != '\n').is_some() {}
            }
            (false, '/', Some('*')) => {
                c.next();
                let mut last = ' ';
                for n in c.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
                out.push(' ');
            }
            _ => out.push(x),
        }
    }
    out
}

/// The pack a manifest describes; None for one of another kind (skins, a
/// world to start from)
fn pack(server: &Folder, manifest: &str) -> std::io::Result<Option<Pack>> {
    let odd = || err("a pack in it does not say what it is");
    let bytes = server.read_small(manifest, MOST_TEXT)?;
    let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).map_err(|_| odd())?;
    let says: Value = serde_json::from_str(&uncommented(text)).map_err(|_| odd())?;
    let kinds: Vec<&str> = says["modules"].as_array().into_iter().flatten().filter_map(|x| x["type"].as_str()).collect();
    let looks = kinds.contains(&"resources");
    if !looks && !kinds.iter().any(|k| ["data", "script", "javascript", "client_data"].contains(k)) {
        return Ok(None);
    }
    let head = &says["header"];
    Ok(Some(Pack { id: head["uuid"].as_str().and_then(id).ok_or_else(odd)?, version: version(&head["version"]).ok_or_else(odd)?, looks }))
}

/// The packs in what was put in, each where it lies unpacked, and how many
/// packs in it are of no use to a server
fn stage<R: Read + Seek>(server: &Folder, name: &str, file: R) -> std::io::Result<(Vec<(String, Pack)>, usize)> {
    if ["mcworld", "mctemplate"].iter().any(|e| ends(name, e)) {
        return Err(err("this is a world, not an add-on"));
    }
    let at = format!("{NEW}/mod");
    let mut room = MAX_UNPACKED;
    unpack_from(server, &at, file, &mut room)?;
    // an .mcaddon holds its packs as files of their own, or as folders
    let is_inner = |p: &str| ["mcpack", "mcaddon", "zip"].iter().any(|e| ends(p, e));
    let mut inner: Vec<String> = server.files_under(&at)?.into_iter().map(|f| f.0).filter(|p| is_inner(p)).collect();
    let mut done = 0;
    while let Some(p) = inner.pop() {
        done += 1;
        if done > MOST_INNER {
            return Err(err("an archive with too many files"));
        }
        let into = format!("{NEW}/mod/inner-{done}");
        unpack_from(server, &into, server.open_file(&p, false)?, &mut room)?;
        server.remove(&p)?;
        inner.extend(server.files_under(&into)?.into_iter().map(|f| f.0).filter(|p| is_inner(p)));
    }
    let mut roots: Vec<String> = server.files_under(&at)?.into_iter().filter_map(|(p, _)| p.strip_suffix("/manifest.json").map(String::from)).collect();
    roots.sort_by_key(|r| r.matches('/').count());
    let mut packs: Vec<(String, Pack)> = vec![];
    let (mut seen, mut left_out): (Vec<String>, usize) = (vec![], 0);
    for r in roots {
        // a manifest deeper in a pack is that pack's own business
        if seen.iter().any(|s| r.starts_with(&format!("{s}/"))) {
            continue;
        }
        match pack(server, &format!("{r}/manifest.json"))? {
            Some(p) if packs.iter().any(|(_, x)| x.id == p.id) => return Err(err("two packs with one id in it: put in the one you want by itself")),
            Some(p) => packs.push((r.clone(), p)),
            None => left_out += 1,
        }
        seen.push(r);
    }
    if packs.is_empty() {
        return Err(err("no add-on in it: an add-on has a manifest.json that says what it is"));
    }
    Ok((packs, left_out))
}

/// Where a person laid a pack of one of these ids themselves; one that came
/// with the game is refused
fn laid(server: &Folder, m: &Mods, k: &Kept, packs: &[(String, Pack)]) -> std::io::Result<Vec<String>> {
    let ours: Vec<String> = k.addons.iter().flat_map(|a| &a.packs).map(|p| p.at(m)).collect();
    let mut found = vec![];
    for top in [m.folder.as_str(), LOOKS, "worlds"] {
        for (p, _) in server.files_under(top)? {
            let Some(dir) = p.strip_suffix("/manifest.json") else { continue };
            let holds = dir.rsplit_once('/').is_some_and(|(up, _)| [m.folder.as_str(), LOOKS].contains(&up.rsplit('/').next().unwrap_or(up)));
            if !holds || ours.iter().any(|o| o == dir) {
                continue;
            }
            // one that can't be read is none the game knows either
            if pack(server, &p).ok().flatten().is_some_and(|x| packs.iter().any(|(_, n)| n.id == x.id)) {
                found.push(dir.to_string());
            }
        }
    }
    for (_, n) in packs {
        let at = n.at(m);
        if !ours.contains(&at) && !found.contains(&at) && server.exists(&at) {
            found.push(at);
        }
    }
    if !found.is_empty() {
        let own = shipped::own(server)?;
        if let Some(f) = found.iter().find(|f| !own.iter().any(|(p, _)| p.starts_with(&format!("{f}/")))) {
            return Err(err(&format!("{} is the game's own", f.rsplit('/').next().unwrap_or(f))));
        }
    }
    Ok(found)
}

/// Every new pack in its place and the record saying so, or all as it was
fn swap(server: &Folder, m: &Mods, old: &[String], packs: &[(String, Pack)], k: &Kept) -> std::io::Result<()> {
    let new: Vec<_> = packs.iter().map(|(from, p)| (from.clone(), p.at(m))).collect();
    let list = server.read_small(RECORD, MOST_TEXT).ok().and_then(|b| String::from_utf8(b).ok());
    mods::swap(server, old, &new, list, || keep(server, k))
}

/// An add-on in, switched on. A pack that is here already is replaced
/// wherever it came from, so a newer file takes the older one's place, on or
/// off as that was; one a person laid there themselves only with `over`
pub fn install<R: Read + Seek>(server: &Folder, m: &Mods, name: &str, file: R, replace: bool, over: bool) -> std::io::Result<Put> {
    server.remove(NEW)?;
    let made = (|| {
        let (packs, left_out) = stage(server, name, file)?;
        let name = ["mcaddon", "mcpack", "zip"].iter().find(|e| ends(name, e)).map_or(name, |e| &name[..name.len() - e.len() - 1]).trim_end();
        if name.is_empty() {
            return Err(err("not a name a mod can have"));
        }
        let mut k = kept_or_none(server);
        let theirs = laid(server, m, &k, &packs)?;
        if let Some(t) = theirs.first().filter(|_| !over) {
            return Err(err(&format!("{} {NOT_OURS}", t.rsplit('/').next().unwrap_or(t))));
        }
        let ours = |p: &Pack| packs.iter().any(|(_, n)| n.id == p.id);
        let was: Vec<&Addon> = k.addons.iter().filter(|a| a.name == name || a.packs.iter().any(ours)).collect();
        if !was.is_empty() && !replace {
            return Err(err("a mod by that name is already in"));
        }
        let on = was.is_empty() || was.iter().any(|a| a.on);
        let mut old = theirs;
        for a in &mut k.addons {
            let all = a.name == name;
            let (out, stay): (Vec<Pack>, _) = std::mem::take(&mut a.packs).into_iter().partition(|p| all || ours(p));
            a.packs = stay;
            old.extend(out.iter().map(|p| p.at(m)));
        }
        let place = k.addons.iter().position(|a| a.packs.is_empty());
        let new = Addon { name: name.to_string(), on, packs: packs.iter().map(|(_, p)| p.clone()).collect() };
        match place {
            Some(i) => k.addons[i] = new,
            None => k.addons.push(new),
        }
        k.addons.retain(|a| !a.packs.is_empty());
        for (_, p) in &packs {
            if !k.known.contains(&p.id) {
                k.known.push(p.id.clone());
            }
        }
        swap(server, m, &old, &packs, &k)?;
        let installed = k.addons.iter().filter(|a| a.name == name).map(shown).collect();
        Ok(Put { installed, left_out })
    })();
    let _ = server.remove(NEW);
    made
}

fn shown(a: &Addon) -> Installed {
    let v = a.packs.iter().find(|p| !p.looks).or(a.packs.first()).map(|p| p.version.map(|n| n.to_string()).join("."));
    Installed::file(a.name.clone(), a.on, v)
}

pub fn list(server: &Folder) -> std::io::Result<Vec<Installed>> {
    Ok(kept_or_none(server).addons.iter().map(shown).collect())
}

pub fn switch(server: &Folder, name: &str, on: bool) -> std::io::Result<()> {
    let mut k = kept(server)?;
    k.addons.iter_mut().find(|a| a.name == name).ok_or_else(|| err("no mod by that name"))?.on = on;
    keep(server, &k)
}

pub fn remove(server: &Folder, m: &Mods, name: &str) -> std::io::Result<()> {
    let mut k = kept(server)?;
    let i = k.addons.iter().position(|a| a.name == name).ok_or_else(|| err("no mod by that name"))?;
    for p in &k.addons[i].packs {
        server.remove(&p.at(m))?;
    }
    k.addons.remove(i);
    keep(server, &k)
}

/// What a backup takes of them: nothing where the record can't be read, and
/// the backup is made without them (`world::left_out` says so)
pub fn files(server: &Folder, m: &Mods) -> std::io::Result<Vec<String>> {
    let mut all = vec![];
    if !readable(server) {
        return Ok(all);
    }
    if server.exists(RECORD) {
        all.push(RECORD.to_string());
    }
    for p in kept(server)?.addons.iter().flat_map(|a| &a.packs) {
        all.extend(server.files_under(&p.at(m))?.into_iter().map(|f| f.0));
    }
    Ok(all)
}

/// The add-ons of a backup of which nothing is here any more
pub fn put_back(server: &Folder, m: &Mods, saved: &Folder) -> std::io::Result<()> {
    let mut k = kept_or_none(server);
    let was = kept_or_none(saved).addons;
    if was.is_empty() {
        return Ok(());
    }
    for a in was {
        if k.addons.iter().any(|x| x.name == a.name || x.packs.iter().any(|p| a.packs.iter().any(|q| q.id == p.id))) {
            continue;
        }
        for p in &a.packs {
            for (f, _) in saved.files_under(&p.at(m))? {
                saved.copy_to(&f, server, &f)?;
            }
            if !k.known.contains(&p.id) {
                k.known.push(p.id.clone());
            }
        }
        k.addons.push(a);
    }
    keep(server, &k)
}

/// The world told which it uses, before the game starts: ours that are on;
/// what else it names stays. Says what is in the way
pub fn tell(server: &Folder) -> Vec<String> {
    let told = (|| {
        let k = kept(server).map_err(|_| err("the list of add-ons can't be read: the world keeps the ones it has, and backups leave them out until they are added again"))?;
        if k.known.is_empty() {
            return Ok(());
        }
        let settings = String::from_utf8_lossy(&server.read_small("server.properties", MOST_TEXT)?).into_owned();
        let level = settings.lines().find_map(|l| l.strip_prefix("level-name=")).map(str::trim).unwrap_or_default();
        let world = format!("worlds/{level}");
        if level.contains('/') || !is_inside(&world) {
            return Err(err("the world's name can't be read, so its add-ons were not switched on"));
        }
        if !server.exists(&format!("{world}/level.dat")) {
            return Err(err("the game has not made its world yet, so the add-ons come at the start after this one"));
        }
        for (file, looks) in [("world_behavior_packs.json", false), ("world_resource_packs.json", true)] {
            let path = format!("{world}/{file}");
            let old = server.read_small(&path, MOST_TEXT)?;
            let named: Vec<Value> = if old.trim_ascii().is_empty() { vec![] } else { serde_json::from_slice(&old).map_err(|_| err(&format!("{file} of the world can't be read, so it was left as it is")))? };
            let on = k.addons.iter().filter(|a| a.on).flat_map(|a| &a.packs).filter(|p| p.looks == looks);
            let mut all: Vec<Value> = on.map(|p| json!({ "pack_id": p.id, "version": p.version })).collect();
            all.extend(named.iter().filter(|n| !n["pack_id"].as_str().and_then(id).is_some_and(|i| k.known.contains(&i))).cloned());
            if all != named {
                server.write(&path, &serde_json::to_vec_pretty(&all)?)?;
            }
        }
        Ok(())
    })();
    told.err().map(|e: std::io::Error| e.to_string()).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::bundled;
    use std::io::Write;

    const A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const B: &str = "bbbbbbbb-0000-4000-8000-000000000002";
    const C: &str = "cccccccc-0000-4000-8000-000000000003";

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn manifest(id: &str, version: &str, kind: &str) -> Vec<u8> {
        format!("\u{feff}{{ // the pack\n \"format_version\": 2, \"header\": {{ \"name\": \"http://x /* y\", \"uuid\": \"{id}\", \"version\": {version} }}, /* parts */ \"modules\": [{{ \"type\": \"{kind}\" }}] }}").into_bytes()
    }

    fn server() -> (tempfile::TempDir, Folder, Mods) {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        s.write("server.properties", b"server-name=x\nlevel-name=Bedrock level\n").unwrap();
        s.write("worlds/Bedrock level/level.dat", b"w").unwrap();
        s.write("behavior_packs/vanilla/manifest.json", b"{}").unwrap();
        (tmp, s, bundled().game("minecraft-bedrock").unwrap().mods.clone().unwrap())
    }

    fn named(s: &Folder, file: &str) -> Value {
        serde_json::from_slice(&s.read(&format!("worlds/Bedrock level/{file}")).unwrap()).unwrap()
    }

    fn both(v: &str) -> Vec<u8> {
        let act = zip(&[("manifest.json", &manifest(&A.to_uppercase(), v, "data")), ("entities/x.json", b"{}"), ("sub/manifest.json", b"not one")]);
        zip(&[("Act.mcpack", &act), ("Look/manifest.json", &manifest(B, "\"2.0.1-beta\"", "resources")), ("Look/t.png", b"t"), ("Skins/manifest.json", &manifest(C, "[1,0,0]", "skin_pack"))])
    }

    #[test]
    fn an_add_on_goes_in_and_the_world_names_it() {
        let (_t, s, m) = server();
        s.write("worlds/Bedrock level/world_behavior_packs.json", format!("[{{\"pack_id\":\"{C}\",\"version\":[1,0,0]}}]").as_bytes()).unwrap();
        let put = mods::install(&s, &m, "Better Cows.mcaddon", &both("[1,2,3]")).unwrap();
        assert_eq!((put.installed.len(), put.left_out), (1, 1));
        assert_eq!((put.installed[0].name.as_str(), put.installed[0].version.as_deref()), ("Better Cows", Some("1.2.3")));
        assert!(s.exists(&format!("behavior_packs/{A}/entities/x.json")) && s.exists(&format!("resource_packs/{B}/t.png")));
        assert!(!s.exists(NEW));
        assert_eq!(tell(&s), Vec::<String>::new());
        // what the world named by itself stays
        assert_eq!(named(&s, "world_behavior_packs.json"), json!([{ "pack_id": A, "version": [1, 2, 3] }, { "pack_id": C, "version": [1, 0, 0] }]));
        assert_eq!(named(&s, "world_resource_packs.json"), json!([{ "pack_id": B, "version": [2, 0, 1] }]));

        mods::switch(&s, &m, "Better Cows", false).unwrap();
        tell(&s);
        assert_eq!(named(&s, "world_behavior_packs.json"), json!([{ "pack_id": C, "version": [1, 0, 0] }]));
        assert_eq!(named(&s, "world_resource_packs.json"), json!([]));

        // a newer file under another name takes its place, off as it was
        let put = mods::install_from(&s, &m, "Better Cows v2.mcaddon", std::io::Cursor::new(both("[2,0,0]")), true).unwrap();
        assert!(!put.installed[0].on);
        let l = mods::list(&s, &m).unwrap();
        assert_eq!((l.len(), l[0].name.as_str(), l[0].version.as_deref()), (1, "Better Cows v2", Some("2.0.0")));

        mods::switch(&s, &m, "Better Cows v2", true).unwrap();
        tell(&s);
        mods::remove(&s, &m, "Better Cows v2").unwrap();
        tell(&s);
        assert_eq!(named(&s, "world_behavior_packs.json"), json!([{ "pack_id": C, "version": [1, 0, 0] }]));
        assert!(!s.exists(&format!("behavior_packs/{A}")) && !s.exists(&format!("resource_packs/{B}")));
        assert!(s.exists("behavior_packs/vanilla/manifest.json") && mods::list(&s, &m).unwrap().is_empty());
        assert!(mods::switch(&s, &m, "Better Cows v2", true).is_err());
    }

    #[test]
    fn half_an_add_on_replaced_leaves_the_other_half() {
        let (_t, s, m) = server();
        mods::install(&s, &m, "Cows.mcaddon", &both("[1,0,0]")).unwrap();
        let look = zip(&[("manifest.json", &manifest(B, "[3,0,0]", "resources")), ("new.png", b"n")]);
        assert!(mods::install(&s, &m, "Look.mcpack", &look).is_err(), "it is in already");
        mods::install_from(&s, &m, "Look.mcpack", std::io::Cursor::new(look), true).unwrap();
        assert_eq!(mods::list(&s, &m).unwrap().iter().map(|i| i.name.clone()).collect::<Vec<_>>(), ["Cows", "Look"]);
        assert!(s.exists(&format!("behavior_packs/{A}")) && s.exists(&format!("resource_packs/{B}/new.png")) && !s.exists(&format!("resource_packs/{B}/t.png")));
    }

    #[test]
    fn what_is_no_add_on_changes_nothing() {
        let (_t, s, m) = server();
        let no = |name: &str, b: &[u8], why: &str| {
            let e = mods::install(&s, &m, name, b).unwrap_err().to_string();
            assert!(e.contains(why), "{name}: {e}");
        };
        no("w.mcworld", &zip(&[("level.dat", b"x")]), "a world");
        no("a.zip", &zip(&[("readme.txt", b"x")]), "no add-on");
        no("a.mcpack", b"not a zip", "");
        no("a.mcpack", &zip(&[("../manifest.json", &manifest(A, "[1,0,0]", "data"))]), "outside");
        no("a.mcpack", &zip(&[("manifest.json", &manifest("../../worlds", "[1,0,0]", "data"))]), "does not say");
        no("a.mcpack", &zip(&[("manifest.json", &manifest(A, "\"new\"", "data"))]), "does not say");
        let mut deep = zip(&[("manifest.json", &manifest(A, "[1,0,0]", "data"))]);
        for _ in 0..40 {
            deep = zip(&[("a.zip", &deep)]);
        }
        no("a.zip", &deep, "too many");
        assert!(mods::list(&s, &m).unwrap().is_empty() && !s.exists(NEW) && !s.exists(RECORD));
        assert_eq!(s.files_under("behavior_packs").unwrap().len(), 1);
    }

    // the machine this runs on has 1 GiB, and an archive of a few hundred KB
    // can hold a file of one
    #[test]
    fn a_large_manifest_is_refused_unread() {
        let (_t, s, m) = server();
        let mut b = manifest(A, "[1,0,0]", "data");
        b.resize(MOST_TEXT as usize + 1, b' ');
        assert!(mods::install(&s, &m, "a.mcpack", &zip(&[("manifest.json", &b)])).unwrap_err().to_string().contains("too large"));
        b.pop();
        mods::install(&s, &m, "a.mcpack", &zip(&[("manifest.json", &b)])).unwrap();
        s.write("worlds/Bedrock level/world_behavior_packs.json", &vec![b' '; MOST_TEXT as usize + 1]).unwrap();
        assert!(tell(&s)[0].contains("too large"));
    }

    #[test]
    fn a_list_that_cannot_be_read_holds_up_no_backup() {
        let (_t, s, m) = server();
        let kept = tempfile::tempdir().unwrap();
        let saves = Folder::open(kept.path()).unwrap();
        let game = bundled().game("minecraft-bedrock").unwrap().clone();
        mods::install(&s, &m, "Cows.mcaddon", &both("[1,0,0]")).unwrap();
        assert!(crate::world::left_out(&game, &s).unwrap().is_empty());
        crate::world::save(&game, &s, &saves, 1).unwrap();
        for bad in [b"{".to_vec(), br#"{"addons":[{"name":"x","on":true,"packs":[{"id":"../../worlds","version":[1,0,0],"looks":false}]}]}"#.to_vec(), vec![b' '; MOST_TEXT as usize + 1]] {
            s.write(RECORD, &bad).unwrap();
            crate::world::save(&game, &s, &saves, 2).unwrap();
            assert!(saves.exists("000000000002/worlds/Bedrock level/level.dat") && !saves.exists("000000000002/behavior_packs"));
            assert_eq!(crate::world::left_out(&game, &s).unwrap(), ["behavior_packs", "resource_packs"]);
            assert!(tell(&s)[0].contains("added again"));
            crate::world::restore(&game, &Default::default(), &s, &saves, 2).unwrap();
            assert!(mods::list(&s, &m).unwrap().is_empty());
        }
        // an earlier backup brings them back, and so does adding them again
        crate::world::restore(&game, &Default::default(), &s, &saves, 1).unwrap();
        assert_eq!(mods::list(&s, &m).unwrap().len(), 1);
        s.write(RECORD, b"{").unwrap();
        mods::install_over(&s, &m, "Cows.mcaddon", std::io::Cursor::new(both("[1,0,0]")), true, true).unwrap();
        assert!(readable(&s) && mods::list(&s, &m).unwrap().len() == 1);
    }

    #[test]
    fn one_laid_there_by_hand_is_asked_about() {
        let (_t, s, m) = server();
        let world = "worlds/Bedrock level/resource_packs/look";
        s.write("behavior_packs/mine/manifest.json", &manifest(A, "[9,0,0]", "data")).unwrap();
        s.write(&format!("{world}/manifest.json"), &manifest(B, "[9,0,0]", "resources")).unwrap();
        let e = mods::install_from(&s, &m, "Cows.mcaddon", std::io::Cursor::new(both("[1,0,0]")), true).unwrap_err().to_string();
        assert_eq!(e, format!("mine {NOT_OURS}"));
        assert!(s.exists("behavior_packs/mine/manifest.json") && !s.exists(&format!("behavior_packs/{A}")) && !s.exists(RECORD));
        mods::install_over(&s, &m, "Cows.mcaddon", std::io::Cursor::new(both("[1,0,0]")), true, true).unwrap();
        assert!(!s.exists("behavior_packs/mine") && !s.exists(world) && s.exists(&format!("behavior_packs/{A}/manifest.json")));
        // the game's own is never replaced
        let (_t, s, m) = server();
        crate::shipped::begin(&s).unwrap();
        s.write("behavior_packs/vanilla_1/manifest.json", &manifest(A, "[1,0,0]", "data")).unwrap();
        crate::shipped::end(&s).unwrap();
        let e = mods::install_over(&s, &m, "Cows.mcaddon", std::io::Cursor::new(both("[1,0,0]")), true, true).unwrap_err().to_string();
        assert_eq!(e, "vanilla_1 is the game's own");
    }

    // the second pack finds no place: the first is taken out again, and the
    // old ones are back
    #[test]
    fn a_failed_change_leaves_the_old_one() {
        let (t, s, m) = server();
        mods::install(&s, &m, "Cows.mcaddon", &both("[1,0,0]")).unwrap();
        let k = kept(&s).unwrap();
        let packs: Vec<(String, Pack)> = k.addons[0].packs.iter().map(|p| (format!("{NEW}/{}", p.id), p.clone())).collect();
        s.write(&format!("{}/new.json", packs[0].0), b"new").unwrap();
        let old: Vec<String> = packs.iter().map(|(_, p)| p.at(&m)).collect();
        assert!(swap(&s, &m, &old, &packs, &k).is_err(), "the second was never unpacked");
        assert!(s.exists(&format!("behavior_packs/{A}/entities/x.json")) && !s.exists(&format!("behavior_packs/{A}/new.json")));
        assert!(s.exists(&format!("resource_packs/{B}/t.png")));
        drop(t);
    }

    // cut off after any of its steps, the next start has the add-on as it was,
    // files and list
    #[test]
    fn a_change_cut_off_is_undone_at_the_next_start() {
        for steps in 0..=5 {
            let (t, s, m) = server();
            mods::install(&s, &m, "Cows.mcaddon", &both("[1,0,0]")).unwrap();
            let was = s.read(RECORD).unwrap();
            let (a, b, fresh) = (format!("behavior_packs/{A}"), format!("resource_packs/{B}"), format!("resource_packs/{C}"));
            let new: Vec<_> = [&a, &b, &fresh].iter().enumerate().map(|(i, to)| (format!("{NEW}/{i}"), to.to_string())).collect();
            for (from, _) in &new {
                s.write(&format!("{from}/new.json"), b"new").unwrap();
            }
            // the power goes with all five renames made and the list written
            let old = [a.clone(), b.clone()];
            let list = String::from_utf8(was.clone()).ok();
            let cut = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                mods::swap(&s, &old, &new, list, || {
                    s.write(RECORD, b"{}").unwrap();
                    std::panic::resume_unwind(Box::new("power"))
                })
            }));
            assert!(cut.is_err());
            // or earlier: the later ones not made yet
            let moves = [(a.clone(), ".commonty/mods-old/0".to_string()), (b.clone(), ".commonty/mods-old/1".into()),
                (new[0].0.clone(), a.clone()), (new[1].0.clone(), b.clone()), (new[2].0.clone(), fresh.clone())];
            for (from, to) in moves.iter().skip(steps).rev() {
                s.rename(to, from).unwrap();
            }
            assert!(mods::undo(&s).unwrap());
            assert_eq!(s.read(RECORD).unwrap(), was, "{steps}");
            assert!(s.exists(&format!("{a}/entities/x.json")) && s.exists(&format!("{b}/t.png")), "{steps}");
            assert!(!s.exists(&format!("{a}/new.json")) && !s.exists(&format!("{b}/new.json")) && !s.exists(&fresh), "{steps}");
            assert!(!s.exists(".commonty/mods-old") && !mods::undo(&s).unwrap(), "once");
            drop(t);
        }
    }

    #[test]
    fn a_world_not_made_yet_gets_them_at_the_next_start() {
        let (_t, s, m) = server();
        s.remove("worlds").unwrap();
        assert!(tell(&s).is_empty(), "nothing to say without add-ons");
        mods::install(&s, &m, "Cows.mcaddon", &both("[1,0,0]")).unwrap();
        assert!(tell(&s)[0].contains("the start after this one"));
        assert!(!s.exists("worlds"));
        s.write("worlds/Bedrock level/level.dat", b"w").unwrap();
        assert!(tell(&s).is_empty());
        assert_eq!(named(&s, "world_behavior_packs.json").as_array().unwrap().len(), 1);
        // one that can't be read is left alone
        s.write("worlds/Bedrock level/world_behavior_packs.json", b"[{").unwrap();
        assert!(tell(&s)[0].contains("left as it is"));
        s.write("server.properties", b"level-name=../x\n").unwrap();
        assert!(tell(&s)[0].contains("can't be read"));
    }

    #[test]
    fn a_backup_brings_back_the_add_ons_that_are_gone() {
        let (_t, s, m) = server();
        let kept = tempfile::tempdir().unwrap();
        let saves = Folder::open(kept.path()).unwrap();
        let game = bundled().game("minecraft-bedrock").unwrap().clone();
        mods::install(&s, &m, "Cows.mcaddon", &both("[1,0,0]")).unwrap();
        crate::world::save(&game, &s, &saves, 1).unwrap();
        mods::remove(&s, &m, "Cows").unwrap();
        crate::world::restore(&game, &Default::default(), &s, &saves, 1).unwrap();
        assert_eq!(mods::list(&s, &m).unwrap()[0].name, "Cows");
        assert!(s.exists(&format!("resource_packs/{B}/t.png")));
    }
}
