//! The shared fonts on this device (docs/design/app.md, Fonts): the list with
//! the person's own, a large one fetched when first used and held to its hash,
//! and the bytes the window and the Rust that writes files both draw with. The
//! fonts and the reading of a hostile one are core's (core/fonts).
use crate::device::Device;
use crate::sitting::OfSitting;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use commonty_fonts::{check, families, family, File, Shelf, Where, OWN_MOST, RELEASE};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The person's own, each a file of their storage: `<32 hex of its hash>.<lightest>-<heaviest>.<name>`.
/// The name says all there is to list, so nothing else is kept and two devices' never meet
pub const OWN: &str = ".commonty/fonts/";
const MOST: usize = 200;
// how much of the fonts read from disk or storage is held in memory
const HELD: usize = 80 << 20;

#[derive(Default)]
struct Held(BTreeMap<String, Arc<[u8]>>);
impl OfSitting for Held {
    const APP: &'static str = "fonts";
}

struct Own { id: String, name: String, weights: (u16, u16), file: String }

fn own_of(file: &str) -> Option<Own> {
    let mut p = file.strip_prefix(OWN)?.splitn(3, '.');
    let (hash, weights, name) = (p.next()?, p.next()?, p.next()?);
    if hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let (a, b) = weights.split_once('-')?;
    Some(Own { id: format!("own-{hash}"), name: name.into(), weights: (a.parse().ok()?, b.parse().ok()?), file: file.into() })
}

/// The list's fonts as the window and programs are told them; `here`: whether a file is on this device
pub fn listed(here: impl Fn(&File) -> bool) -> Vec<Value> {
    families().iter().map(|f| {
        let size: u64 = f.files.iter().map(|x| match x.at { Where::Here(_) => 0, Where::Fetched { size, .. } => size }).sum();
        json!({ "id": f.id, "name": f.name, "kind": f.kind.name(), "letters": f.scripts.iter().map(|s| s.name()).collect::<Vec<_>>(),
            "weights": [f.weights().0, f.weights().1], "between": f.files.iter().any(|x| x.weights.0 < x.weights.1), "here": f.files.iter().all(&here), "bytes": size })
    }).collect()
}

impl Device {
    fn own_fonts(&self) -> Result<Vec<Own>, String> {
        self.with_client(|c| Ok(c.list_under(OWN).into_iter().filter_map(|l| own_of(&l.path)).collect()))
    }

    // where a large font's file is once fetched: no secret, so as it came
    fn font_file(&self, file: &str) -> PathBuf { self.dir.join("fonts").join(format!("{file}.ttf")) }

    /// A large font from Commonty's release, kept on this device once its size
    /// and hash are the list's. Nothing for one that is here
    fn fetch_font(&self, id: &str, from: &str) -> Result<(), String> {
        let f = family(id).ok_or("no such font")?;
        for file in f.files {
            let Where::Fetched { size, sha256 } = file.at else { continue };
            let at = self.font_file(file.name);
            if std::fs::metadata(&at).is_ok_and(|m| m.len() == size) { continue; }
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .https_only(!from.starts_with("http://127.0.0.1:")) // the tests' own server
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .timeout_global(Some(Duration::from_secs(600)))
                .build()
                .into();
            let answer = agent.get(format!("{from}{}.ttf", file.name)).call().map_err(|e| match e {
                ureq::Error::StatusCode(_) => "this font is not to be had right now".to_string(),
                _ => "no connection, so this font is not here yet".to_string(),
            })?;
            let mut b = Vec::new();
            answer.into_body().into_reader().take(size + 1).read_to_end(&mut b).map_err(|_| "the connection was lost, so this font is not here yet")?;
            if b.len() as u64 != size || hex::encode(Sha256::digest(&b)) != sha256 { return Err("the font that came is not the right one, so it was not kept".into()); }
            std::fs::create_dir_all(self.dir.join("fonts")).map_err(|e| e.to_string())?;
            // whole or not at all
            let part = at.with_extension(format!("{}.part", std::process::id()));
            std::fs::write(&part, &b).and_then(|()| std::fs::rename(&part, &at)).map_err(|e| { let _ = std::fs::remove_file(&part); e.to_string() })?;
        }
        Ok(())
    }

    /// A font's bytes for the window: "<id>/<weight>", or "<id>/<weight>/<file>"
    pub fn font_bytes(&self, id: &str, weight: u16) -> Result<Vec<u8>, String> {
        commonty_fonts::bytes(id, weight, self).map(|b| b.to_vec()).ok_or_else(|| "this font is not on this device".into())
    }

    /// Every font there is, for the window and for programs: the list's, then the person's own
    pub fn fonts_list(&self) -> Result<Value, String> {
        let mut all = listed(|f| match f.at { Where::Here(_) => true, Where::Fetched { size, .. } => std::fs::metadata(self.font_file(f.name)).is_ok_and(|m| m.len() == size) });
        let mut own = self.own_fonts()?;
        own.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        all.extend(own.iter().map(|o| json!({ "id": o.id, "name": o.name, "kind": "own", "letters": [], "weights": [o.weights.0, o.weights.1], "between": o.weights.0 < o.weights.1, "here": true, "bytes": 0 })));
        Ok(json!({ "fonts": all }))
    }

    /// The window's `fonts` command: list, get, add, remove
    pub fn fonts(&self, action: &Value) -> Result<Value, String> {
        let s = |k: &str| action[k].as_str().ok_or_else(|| format!("no {k}"));
        match action["do"].as_str() {
            Some("list") => self.fonts_list(),
            Some("get") => self.fetch_font(s("id")?, RELEASE).map(|()| json!({ "ok": true })),
            Some("add") => {
                let b64 = s("base64")?;
                if b64.len() > OWN_MOST / 3 * 4 + 8 { return Err("this font is larger than 30 MB".into()); }
                let b = STANDARD.decode(b64).map_err(|_| "this font cannot be read")?;
                let read = check(&b)?;
                let hash = blake3::hash(&b).to_hex()[..32].to_string();
                let id = format!("own-{hash}");
                let have = self.own_fonts()?;
                if !have.iter().any(|o| o.id == id) {
                    if have.len() >= MOST { return Err("there is no room for more fonts".into()); }
                    self.by("fonts").save_file(&format!("{OWN}{hash}.{}-{}.{}", read.weights.0, read.weights.1, read.name), &b)?;
                }
                Ok(json!({ "id": id, "name": read.name }))
            }
            // what was made with it says so, and shows the nearest
            Some("remove") => {
                let o = self.own_fonts()?.into_iter().find(|o| Some(o.id.as_str()) == action["id"].as_str()).ok_or("no such font")?;
                self.by("fonts").with_client_mut(|c| c.delete(&o.file).map_err(|e| e.to_string()))?;
                if let Some(sitting) = self.this_sitting() { sitting.memory(|h: &mut Held| h.0.remove(&o.id)); }
                Ok(json!({ "ok": true }))
            }
            _ => Err("unknown action".into()),
        }
    }
}

// what is not in the app itself: a large one's file, the person's own from storage
impl Shelf for Device {
    fn read(&self, id: &str, file: &str) -> Option<Arc<[u8]>> {
        let key = if id.starts_with("own-") { id } else { file };
        let sitting = self.this_sitting()?;
        if let Some(b) = sitting.memory(|h: &mut Held| h.0.get(key).cloned())? { return Some(b); }
        let b: Vec<u8> = match family(id) {
            Some(f) => {
                let Where::Fetched { size, .. } = f.files.iter().find(|x| x.name == file)?.at else { return None };
                commonty_storage::kept::read(&self.font_file(file)).ok()?.filter(|b| b.len() as u64 == size)?
            }
            None => {
                let o = self.own_fonts().ok()?.into_iter().find(|o| o.id == id)?;
                // another device took it in, a later version maybe: read by this one's rules too
                self.get_file(&o.file).ok().filter(|b| check(b).is_ok())?
            }
        };
        let b: Arc<[u8]> = b.into();
        sitting.memory(|h: &mut Held| {
            if h.0.values().map(|b| b.len()).sum::<usize>() + b.len() > HELD { h.0.clear(); }
            h.0.insert(key.into(), b.clone());
        });
        Some(b)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{again, alone, PIN};
    use std::io::Write;

    fn lobster() -> Vec<u8> { commonty_fonts::bytes("lobster", 400, &commonty_fonts::Bare).unwrap().to_vec() }
    fn of<'a>(l: &'a Value, id: &str) -> Option<&'a Value> { l["fonts"].as_array().unwrap().iter().find(|f| f["id"] == id) }

    #[test]
    fn a_persons_own_font_is_kept_sealed_found_after_a_restart_and_taken_away() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        assert!(d.fonts(&json!({ "do": "list" })).is_err(), "locked");
        d.unlock(Some(PIN)).unwrap();
        let add = |b: &[u8]| d.fonts(&json!({ "do": "add", "base64": STANDARD.encode(b) }));
        let made = add(&lobster()).unwrap();
        assert_eq!(made["name"], "Lobster");
        assert_eq!(add(&lobster()).unwrap(), made, "the same file is one font");
        for bad in [&b"<svg/>"[..], &lobster()[..900]] { assert!(add(bad).is_err()); }
        let id = made["id"].as_str().unwrap().to_string();
        assert_eq!(d.font_bytes(&id, 400).unwrap(), lobster());
        drop(d);
        let d = again(tmp.path());
        assert!(d.font_bytes(&id, 400).is_err(), "locked");
        d.unlock(Some(PIN)).unwrap();
        let l = d.fonts_list().unwrap();
        assert_eq!((&of(&l, &id).unwrap()["name"], &of(&l, &id).unwrap()["weights"]), (&json!("Lobster"), &json!([400, 400])));
        assert_eq!(l["fonts"].as_array().unwrap().iter().filter(|f| f["kind"] == "own").count(), 1);
        d.fonts(&json!({ "do": "remove", "id": id })).unwrap();
        assert!(of(&d.fonts_list().unwrap(), &id).is_none() && d.font_bytes(&id, 400).is_err());
        assert!(d.fonts(&json!({ "do": "remove", "id": "lobster" })).is_err(), "the app's own stay");
    }

    // a threat: whoever serves the release's files gives another one
    #[test]
    fn a_large_font_is_kept_only_when_it_is_the_lists_own() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let from = format!("http://{}/", listener.local_addr().unwrap());
        let Where::Fetched { size, .. } = family("zcool-kuaile").unwrap().files[0].at else { panic!() };
        std::thread::spawn(move || for s in listener.incoming() {
            let mut s = s.unwrap();
            let _ = s.read(&mut [0; 2048]);
            // as long as the real one, and not it
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
            let _ = s.write_all(&vec![7; size as usize]);
        });
        assert_eq!(of(&d.fonts_list().unwrap(), "zcool-kuaile").unwrap()["here"], false);
        assert!(d.fetch_font("zcool-kuaile", &from).unwrap_err().contains("not the right one"));
        assert!(d.font_bytes("zcool-kuaile", 400).is_err() && std::fs::read_dir(d.dir.join("fonts")).map_or(0, |r| r.count()) == 0);
        // one that is here and whole is used, and nothing is asked
        std::fs::create_dir_all(d.dir.join("fonts")).unwrap();
        std::fs::write(d.font_file("ZCOOLKuaiLe"), vec![7; size as usize]).unwrap();
        d.fetch_font("zcool-kuaile", "http://127.0.0.1:1/").unwrap();
        assert_eq!(d.font_bytes("zcool-kuaile", 400).unwrap().len() as u64, size);
        // gone with the sitting
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(d.font_bytes("zcool-kuaile", 400).is_err());
    }
}
