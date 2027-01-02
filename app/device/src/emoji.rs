//! The person's own emoji, for every app (docs/design/app.md, Emoji; the rules
//! are core's emoji.rs): the window's `emoji` command
use crate::device::{now, Device};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use commonty_app_core::emoji::{self, a_name, a_picture, picture_file, Emoji, List, FILE};
use commonty_storage::merged::{self, Mergeable};
use commonty_storage::Client;
use serde_json::{json, Map, Value};

// the most pictures one call gives: the window asks for those it draws
const AT_ONCE: usize = 200;

#[derive(Clone)]
struct Record(List);
impl Mergeable for Record {
    fn decode(b: &[u8]) -> Option<Self> { emoji::parse(b).map(Record) }
    fn encode(&self) -> Vec<u8> { emoji::bytes(&self.0) }
    fn merge(base: Option<&Self>, a: &Self, b: &Self) -> Self { Record(emoji::merge(base.map(|r| &r.0), &a.0, &b.0)) }
}

fn say(e: impl std::fmt::Display) -> String { e.to_string() }

fn read(c: &Client) -> Result<merged::Merged<Record>, String> { merged::read(c, FILE).map_err(say) }

fn free(l: &List, name: &str, but: Option<&str>) -> Result<(), String> {
    match l.emoji.iter().any(|(id, e)| e.name == name && Some(id.as_str()) != but) {
        true => Err(format!("there is an emoji named {name} already")),
        false => Ok(()),
    }
}

impl Device {
    /// Every emoji of the person's own, by id
    pub fn own_emoji(&self) -> Result<List, String> { self.with_client(|c| Ok(read(c)?.value.map(|r| r.0).unwrap_or_default())) }

    /// One's name and picture
    pub fn emoji_picture(&self, id: &str) -> Result<(String, Vec<u8>), String> {
        let name = self.own_emoji()?.emoji.get(id).map(|e| e.name.clone()).ok_or("no such emoji")?;
        let bytes = self.get_file(&picture_file(id).ok_or("no such emoji")?)?;
        if !a_picture(&bytes) { return Err("this emoji's picture cannot be read".into()); }
        Ok((name, bytes))
    }

    // the record read, changed and written with the client held, so nothing comes between
    fn change_emoji(&self, change: impl FnOnce(&mut List) -> Result<(), String>) -> Result<(), String> {
        self.by("emoji").with_client_mut(|c| {
            let now = read(c)?;
            let mut l = now.value.as_ref().map(|r| r.0.clone()).unwrap_or_default();
            change(&mut l)?;
            merged::write(c, FILE, &now, &Record(l)).map_err(say)?;
            c.save().map_err(say)
        })
    }

    /// The window's `emoji` command: list, pictures, add, rename, remove
    pub fn emoji(&self, action: &Value) -> Result<Value, String> {
        let s = |k: &str| action[k].as_str().ok_or_else(|| format!("no {k}"));
        let id = || s("id").and_then(|i| if emoji::an_id(i) { Ok(i.to_string()) } else { Err("no such emoji".into()) });
        match action["do"].as_str() {
            Some("list") => {
                let mut all: Vec<_> = self.own_emoji()?.emoji.into_iter().collect();
                all.sort_by(|a, b| (&a.1.name, &a.0).cmp(&(&b.1.name, &b.0)));
                Ok(json!({ "emoji": all.into_iter().map(|(id, e)| json!({ "id": id, "name": e.name, "by": e.by })).collect::<Vec<_>>() }))
            }
            // those that can be read now: the window shows the others' names
            Some("pictures") => {
                let ids: Vec<String> = serde_json::from_value(action["ids"].clone()).map_err(|_| "ids are the emoji to show")?;
                let mut out = Map::new();
                for id in ids.into_iter().take(AT_ONCE) {
                    let Some(b) = picture_file(&id).and_then(|f| self.get_file(&f).ok()).filter(|b| a_picture(b)) else { continue };
                    out.insert(id, json!(STANDARD.encode(b)));
                }
                Ok(json!({ "pictures": out }))
            }
            Some("add") => {
                let name = a_name(s("name")?)?;
                let b = STANDARD.decode(s("base64")?).map_err(|_| "not a picture")?;
                if !a_picture(&b) { return Err("not a small picture".into()); }
                let l = self.own_emoji()?;
                free(&l, &name, None)?;
                let mut r = [0u8; 16];
                getrandom::getrandom(&mut r).map_err(say)?;
                let id = hex::encode(r);
                let by = self.bound().map(|b| b.username).unwrap_or_default();
                // the picture first: a name in the list always has one
                self.by("emoji").save_file(&picture_file(&id).ok_or("no id")?, &b)?;
                self.change_emoji(|l| {
                    free(l, &name, None)?;
                    if l.emoji.len() >= emoji::MOST { return Err("there is no room for more emoji".into()); }
                    l.emoji.insert(id.clone(), Emoji { name: name.clone(), by, at: now(), more: Map::new() });
                    Ok(())
                })?;
                Ok(json!({ "id": id, "name": name }))
            }
            Some("rename") => {
                let (id, name) = (id()?, a_name(s("name")?)?);
                self.change_emoji(|l| {
                    free(l, &name, Some(&id))?;
                    let e = l.emoji.get_mut(&id).ok_or("no such emoji")?;
                    (e.name, e.at) = (name.clone(), now());
                    Ok(())
                })?;
                Ok(json!({ "name": name }))
            }
            // out of the list, then its picture: what used it keeps its own copy, or the name
            Some("remove") => {
                let id = id()?;
                self.change_emoji(|l| l.emoji.remove(&id).map(|_| ()).ok_or_else(|| "no such emoji".into()))?;
                let file = picture_file(&id).ok_or("no such emoji")?;
                self.by("emoji").with_client_mut(|c| c.delete(&file).map_err(say))?;
                Ok(json!({ "ok": true }))
            }
            _ => Err("unknown action".into()),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{again, alone, typed_elsewhere, PIN};

    fn png(of: u8) -> Vec<u8> { [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x80\0\0\0\x80\x08\x06\0\0\0"[..], &[of; 40]].concat() }
    fn add(d: &Device, name: &str, of: u8) -> Result<String, String> {
        d.emoji(&json!({ "do": "add", "name": name, "base64": STANDARD.encode(png(of)) })).map(|r| r["id"].as_str().unwrap().to_string())
    }
    fn names(d: &Device) -> Vec<String> {
        d.emoji(&json!({ "do": "list" })).unwrap()["emoji"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn an_emoji_is_made_once_named_anew_and_taken_away() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        assert!(d.emoji(&json!({ "do": "list" })).is_err(), "locked");
        d.unlock(Some(PIN)).unwrap();
        assert!(names(&d).is_empty());
        let (cat, ok) = (add(&d, "Party Cat", 1).unwrap(), add(&d, "ok", 2).unwrap());
        assert_eq!(names(&d), ["ok", "party_cat"]);
        assert_eq!(d.emoji_picture(&cat).unwrap(), ("party_cat".into(), png(1)));
        assert!(add(&d, "OK", 3).unwrap_err().contains("already"));
        assert!(d.emoji(&json!({ "do": "add", "name": "x y", "base64": STANDARD.encode(b"<svg/>") })).is_err());
        assert!(d.emoji(&json!({ "do": "rename", "id": cat, "name": "ok" })).is_err(), "another has it");
        d.emoji(&json!({ "do": "rename", "id": cat, "name": "cat" })).unwrap();
        d.emoji(&json!({ "do": "remove", "id": ok })).unwrap();
        assert_eq!(names(&d), ["cat"]);
        let r = d.emoji(&json!({ "do": "pictures", "ids": [cat, ok, "../../x"] })).unwrap();
        assert_eq!(r["pictures"], json!({ cat.clone(): STANDARD.encode(png(1)) }), "one that is gone is left out");
        drop(d);
        let d = again(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        assert_eq!((names(&d), d.emoji_picture(&cat).unwrap().1), (vec!["cat".to_string()], png(1)), "after a restart");
    }

    // one that is not the record is an error, and stays as it is
    #[test]
    fn a_record_that_cannot_be_read_is_never_written_over() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        typed_elsewhere(&d, FILE, b"[1, 2]");
        assert!(add(&d, "cat", 1).is_err() && d.emoji(&json!({ "do": "list" })).is_err());
        assert_eq!(d.get_file(FILE).unwrap(), b"[1, 2]");
    }

    // another device's copy of the record is folded in: nobody's emoji goes
    #[test]
    fn what_another_device_added_meanwhile_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        add(&d, "mine", 1).unwrap();
        let theirs = json!({ "emoji": { "ab".repeat(16): { "name": "theirs", "by": "ann", "at": 5 } } }).to_string();
        d.with_client_mut(|c| c.put_on(FILE, theirs.as_bytes(), None).map(drop).map_err(say)).unwrap();
        assert_eq!(names(&d), ["mine", "theirs"]);
        add(&d, "third", 2).unwrap();
        assert_eq!(names(&d), ["mine", "theirs", "third"]);
        assert_eq!(d.with_client(|c| Ok(c.heads_of(FILE).len())).unwrap(), 1, "one record again");
    }
}
