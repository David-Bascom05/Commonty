// A phone's backup (device-backups.md, Android): what the phone's Kotlin
// collectors hand over (contacts as vCards, one record per conversation,
// the call log and the app list, picked folders' files) becomes the backup's
// roots by the names `view::PHONE_ROOTS` reads back. The collectors, their
// permissions and the schedule on charging and Wi-Fi are the phone's side;
// this is the part that keeps what they give, the same way a computer's
// folders are kept, so one engine checks, thins and restores both.

use crate::store::Sink;
use commonty_backup::check::Expect;
use commonty_backup::snapshot::{commit, BackupKind, FolderRoot, Snapshot};
use commonty_backup::tree::{Entry, Kind, TreeWriter};
use commonty_backup::{Error, Result};

#[derive(Default, Debug, Clone)]
pub struct PhoneInput {
    // vCard 4 text of every contact on the phone (not from a synced account)
    pub contacts_vcf: Option<String>,
    // (the person or number, the conversation's JSON: {"who", "msgs": [{"me","text","time"}]})
    pub conversations: Vec<(String, Vec<u8>)>,
    // JSON arrays: the call log, the installed apps
    pub calls_json: Option<Vec<u8>>,
    pub apps_json: Option<Vec<u8>>,
}

impl PhoneInput {
    /// What the phone's collectors send as one JSON value:
    /// `{ "contacts": "<vcards>", "conversations": [{"who": "..", "msgs": [..]}], "calls": [..], "apps": [..] }`.
    /// Anything of another shape is refused, not guessed at
    pub fn from_json(v: &serde_json::Value) -> std::result::Result<PhoneInput, String> {
        let obj = v.as_object().ok_or("the phone's data is not an object")?;
        let mut out = PhoneInput::default();
        if let Some(c) = obj.get("contacts") {
            out.contacts_vcf = Some(c.as_str().ok_or("contacts are not text")?.to_string());
        }
        if let Some(list) = obj.get("conversations") {
            for c in list.as_array().ok_or("conversations are not a list")? {
                let who = c["who"].as_str().ok_or("a conversation has no name")?;
                if !c["msgs"].is_array() {
                    return Err(format!("the conversation with {who} has no messages list"));
                }
                out.conversations.push((who.to_string(), serde_json::to_vec(c).map_err(|e| e.to_string())?));
            }
        }
        for (key, slot) in [("calls", &mut out.calls_json), ("apps", &mut out.apps_json)] {
            if let Some(list) = obj.get(key) {
                if !list.is_array() {
                    return Err(format!("{key} are not a list"));
                }
                *slot = Some(serde_json::to_vec(list).map_err(|e| e.to_string())?);
            }
        }
        Ok(out)
    }
}

// a file name made of what the collector said, never a path
fn name_of(who: &str, ext: &str) -> Vec<u8> {
    let clean: String = who.chars().map(|c| if c.is_alphanumeric() || c == '+' || c == '-' || c == ' ' { c } else { '_' }).collect();
    let clean = clean.trim().chars().take(80).collect::<String>();
    format!("{}.{ext}", if clean.is_empty() { "unnamed" } else { &clean }).into_bytes()
}

fn put(w: &mut TreeWriter, name: &[u8], data: &[u8]) -> Result<Entry> {
    let mut e = Entry::new(name, Kind::File);
    e.size = data.len() as u64;
    w.file(e, &mut &data[..])
}

// Writes the phone's backup through the store and commits it. A category the
// phone gave nothing for is left out, not written empty.
pub fn backup(store: &mut dyn Sink, device: &str, time: u64, input: &PhoneInput, on_demand: bool) -> Result<Snapshot> {
    let session = store.begin()?;
    let started = crate::now();
    let mut snap = Snapshot::new(device, &time.to_string(), BackupKind::Phone);
    snap.started = started;
    snap.on_demand = on_demand;
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut add = |store: &mut dyn Sink, root: &str, items: Vec<(Vec<u8>, &[u8])>, snap: &mut Snapshot| -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let mut w = TreeWriter::new(store, &session);
        let mut entries = Vec::new();
        let (mut f, mut b) = (0u64, 0u64);
        for (name, data) in &items {
            entries.push(put(&mut w, name, data)?);
            f += 1;
            b += data.len() as u64;
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        entries.dedup_by(|a, b| a.name == b.name);
        let tree = w.root(entries)?;
        snap.roots.push(FolderRoot { path: root.as_bytes().to_vec(), tree, files: f, bytes: b });
        files += f;
        bytes += b;
        Ok(())
    };
    let r = (|| -> Result<()> {
        if let Some(v) = &input.contacts_vcf {
            add(store, "contacts", vec![(b"contacts.vcf".to_vec(), v.as_bytes())], &mut snap)?;
        }
        let convs: Vec<(Vec<u8>, &[u8])> = input
            .conversations
            .iter()
            .enumerate()
            .map(|(i, (who, json))| (name_of(&format!("{who} {i}"), "json"), json.as_slice()))
            .collect();
        add(store, "messages", convs, &mut snap)?;
        if let Some(c) = &input.calls_json {
            add(store, "calls", vec![(b"calls.json".to_vec(), c.as_slice())], &mut snap)?;
        }
        if let Some(a) = &input.apps_json {
            add(store, "apps", vec![(b"apps.json".to_vec(), a.as_slice())], &mut snap)?;
        }
        Ok(())
    })();
    if let Err(e) = r {
        let _ = store.abort(&session);
        return Err(e);
    }
    if snap.roots.is_empty() {
        let _ = store.abort(&session);
        return Err(Error::Refused("the phone gave nothing to back up".into()));
    }
    snap.scanned_files = files;
    snap.scanned_bytes = bytes;
    snap.took_secs = crate::now().saturating_sub(started);
    let expect = Expect { files: Some(files), bytes: Some(bytes), volumes: vec![] };
    commit(store, &session, &mut snap, &expect, crate::now())?;
    Ok(snap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemSink;
    use crate::view::{phone_category, phone_counts};

    #[test]
    fn a_phone_backup_reads_back_as_the_page_shows_it() {
        let mut store = MemSink::new();
        let input = PhoneInput {
            contacts_vcf: Some("BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Mum\r\nTEL:+1 508 555 0111\r\nEND:VCARD\r\n".into()),
            conversations: vec![("Sam".into(), br#"{"who":"Sam","msgs":[{"me":false,"text":"Saturday?","time":5}]}"#.to_vec())],
            calls_json: Some(br#"[{"who":"Mum","time":7,"secs":60}]"#.to_vec()),
            apps_json: None,
        };
        let snap = backup(&mut store, "p1", 100, &input, true).unwrap();
        assert_eq!(snap.kind, BackupKind::Phone);
        assert_eq!(phone_counts(&snap)["messages"]["files"], 1);
        assert!(phone_counts(&snap).get("apps").is_none(), "a category with nothing is not written");
        assert_eq!(phone_category(&store, &snap, "contacts").unwrap()[0]["name"], "Mum");
        assert_eq!(phone_category(&store, &snap, "messages").unwrap()[0]["msgs"][0]["text"], "Saturday?");
        assert_eq!(phone_category(&store, &snap, "calls").unwrap()[0]["who"], "Mum");
    }

    #[test]
    fn a_conversation_name_is_never_a_path() {
        let mut store = MemSink::new();
        let input = PhoneInput { conversations: vec![("../../etc/passwd".into(), b"{}".to_vec()), ("".into(), b"{}".to_vec())], ..PhoneInput::default() };
        let snap = backup(&mut store, "p1", 1, &input, false).unwrap();
        let tree = commonty_backup::tree::read_tree(&store, &snap.roots[0].tree).unwrap();
        for e in tree {
            assert!(!e.name.contains(&b'/') && e.name != b"..", "{:?}", String::from_utf8_lossy(&e.name));
        }
    }

    #[test]
    fn the_phones_json_becomes_a_backup_and_wrong_shapes_are_refused() {
        let good = serde_json::json!({
            "contacts": "BEGIN:VCARD\r\nFN:Mum\r\nEND:VCARD\r\n",
            "conversations": [{ "who": "Sam", "msgs": [{ "me": true, "text": "Yes", "time": 9 }] }],
            "calls": [{ "who": "Mum", "time": 7 }],
        });
        let input = PhoneInput::from_json(&good).unwrap();
        let mut store = MemSink::new();
        let snap = backup(&mut store, "p1", 5, &input, false).unwrap();
        assert_eq!(phone_category(&store, &snap, "messages").unwrap()[0]["who"], "Sam");
        for bad in [
            serde_json::json!([1]),
            serde_json::json!({ "contacts": 5 }),
            serde_json::json!({ "conversations": [{ "msgs": [] }] }),
            serde_json::json!({ "conversations": [{ "who": "x" }] }),
            serde_json::json!({ "calls": "no" }),
        ] {
            assert!(PhoneInput::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_the_android_collectors_write_is_kept_and_read_back() {
        // the shape of app/android Collect.read: extra keys (left_out, number, package) are fine
        let data = serde_json::json!({
            "contacts": "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Doe\\, Jane\r\nTEL:+1 508 555 0111\r\nEND:VCARD\r\n",
            "conversations": [{ "who": "Sam", "msgs": [{ "me": false, "text": "Saturday?", "time": 1766000000 }, { "me": true, "text": "Yes", "time": 1766000100 }] }],
            "calls": [{ "who": "Mum", "number": "+15085550111", "kind": "Missed", "time": 1766000200, "secs": 0 }],
            "apps": [{ "name": "Commonty", "package": "org.commonty.app", "version": "1.2.3" }],
            "left_out": [],
        });
        let input = PhoneInput::from_json(&data).unwrap();
        let mut store = MemSink::new();
        let snap = backup(&mut store, "p1", 7, &input, true).unwrap();
        assert_eq!(phone_category(&store, &snap, "contacts").unwrap()[0]["name"], "Doe, Jane");
        assert_eq!(phone_category(&store, &snap, "messages").unwrap()[0]["msgs"][1]["text"], "Yes");
        assert_eq!(phone_category(&store, &snap, "calls").unwrap()[0]["kind"], "Missed");
        assert_eq!(phone_category(&store, &snap, "apps").unwrap()[0]["name"], "Commonty");
    }

    #[test]
    fn a_phone_that_allowed_nothing_gives_the_apps_alone_or_is_refused() {
        let only_apps = serde_json::json!({ "apps": [{ "name": "X", "package": "x", "version": "1" }], "left_out": ["contacts", "messages", "calls"] });
        let mut store = MemSink::new();
        let snap = backup(&mut store, "p1", 1, &PhoneInput::from_json(&only_apps).unwrap(), false).unwrap();
        assert!(phone_counts(&snap).get("contacts").is_none() && phone_counts(&snap).get("apps").is_some());
        let none = serde_json::json!({ "left_out": ["contacts", "messages", "calls", "apps"] });
        assert!(backup(&mut store, "p1", 2, &PhoneInput::from_json(&none).unwrap(), false).is_err());
    }

    #[test]
    fn nothing_from_the_phone_is_refused() {
        let mut store = MemSink::new();
        assert!(backup(&mut store, "p1", 1, &PhoneInput::default(), false).is_err());
    }
}
