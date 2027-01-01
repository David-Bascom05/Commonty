//! What Files answers for a recovery contact (docs/design/recovery-contacts.md):
//! the person's own files, each by the name they see. Out: what they keep
//! back, a file or a folder with all in it. What an app keeps in the same
//! storage is never the person's file (names.rs), so none of it is here.
use commonty_accounts_contacts::decide::{Answer, App, Thing};
use commonty_accounts_contacts::facts::{Facts, WHOLE};
use commonty_app_device::device::Device;
use commonty_app_device::files::{kept_back, Shown};
use commonty_app_device::sitting::Sitting;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

struct Answers {
    sitting: Sitting,
    looked: OnceLock<Result<BTreeMap<String, Option<Shown>>, String>>,
}

pub(crate) fn answers(device: &Device) -> Option<Box<dyn App>> {
    Some(Box::new(Answers { sitting: device.this_sitting()?, looked: OnceLock::new() }))
}

impl Answers {
    fn looked(&self) -> Result<&BTreeMap<String, Option<Shown>>, String> {
        let look = || {
            let c = self.sitting.device().read_copy()?;
            Ok(kept_back(&c).into_iter().map(|(s, back)| (s.name.clone(), (!back).then_some(s))).collect())
        };
        self.looked.get_or_init(look).as_ref().map_err(Clone::clone)
    }
}

// what a page can draw as it is; anything else is saved, and opened there
fn kind(name: &str) -> String {
    let end = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match end.as_str() {
        "jpg" | "jpeg" => "image/jpeg".into(),
        "png" | "gif" | "webp" => format!("image/{end}"),
        _ => String::new(),
    }
}

impl App for Answers {
    fn name(&self) -> &str {
        crate::APP
    }
    fn answers(&self) -> bool {
        true
    }
    // wherever the person has one: the first folder of each that is in, or a
    // file that lies in none
    fn folders(&self) -> Vec<String> {
        let all = self.looked().into_iter().flat_map(|l| l.values().flatten());
        all.map(|s| s.stored.split('/').next().unwrap_or_default().to_string()).collect::<BTreeSet<_>>().into_iter().collect()
    }
    fn things(&self) -> Result<Vec<String>, String> {
        Ok(self.looked()?.keys().cloned().collect())
    }
    fn says(&self, thing: &str) -> Result<Answer, String> {
        Ok(if matches!(self.looked()?.get(thing), Some(Some(_))) { Answer::In } else { Answer::Out })
    }
    fn thing(&self, thing: &str) -> Result<Thing, String> {
        let s = self.looked()?.get(thing).and_then(Option::as_ref).ok_or("kept back")?;
        let facts = Facts { title: s.name.clone(), at: i64::try_from(s.time).ok(), kind: kind(&s.name), size: Some(s.size), ..Default::default() };
        Ok(Thing { facts: facts.encode(), files: vec![(WHOLE.into(), s.stored.clone())] })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_accounts_contacts::decide::{decide, Files, Switches};
    use commonty_app_device::hooks;
    use commonty_storage::shared::SharedFile;
    use serde_json::json;

    struct Own<'a>(&'a Device);
    impl Files for Own<'_> {
        fn shared(&mut self, path: &str) -> Result<SharedFile, String> {
            self.0.with_client_mut(|c| c.shared_file(path).map_err(|e| e.to_string()))
        }
    }

    #[test]
    fn the_persons_files_are_in_but_what_they_keep_back_and_no_apps() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some("654321")).unwrap();
        for n in ["a.txt", "Docs/b.txt", "Docs/Private/c.txt", "photos/cat.jpg", "photos/settings", "mail/index.json", ".commonty/apps"] {
            d.save_file(n, n.as_bytes()).unwrap();
        }
        d.sync_now().unwrap().unwrap();
        let inside = || {
            let app = hooks::contact_app(&d, "files").unwrap();
            app.things().unwrap();
            let owner = d.with_client(|c| Ok(c.owner())).unwrap();
            let on = Switches { account: true, apps: BTreeSet::from(["files".into()]) };
            let all = decide(&on, &owner, app.as_ref(), &mut Own(&d)).unwrap().inside;
            all.into_keys().filter(|n| n != "notes.txt").collect::<Vec<_>>()
        };
        assert_eq!(inside(), ["Docs/Private/c.txt", "Docs/b.txt", "a.txt", "photos/cat.jpg"]);
        let ask = |a: serde_json::Value| d.files(&serde_json::from_value(a).unwrap()).unwrap();
        ask(json!({ "do": "keepBack", "names": ["Docs/Private/", "a.txt"], "on": true }));
        assert_eq!(inside(), ["Docs/b.txt", "photos/cat.jpg"]);
        ask(json!({ "do": "rename", "name": "Docs/Private/", "to": "Docs/Other" }));
        assert_eq!(inside(), ["Docs/b.txt", "photos/cat.jpg"]);
        ask(json!({ "do": "keepBack", "names": ["Docs/Other/"], "on": false }));
        assert_eq!(inside(), ["Docs/Other/c.txt", "Docs/b.txt", "photos/cat.jpg"]);
    }
}
