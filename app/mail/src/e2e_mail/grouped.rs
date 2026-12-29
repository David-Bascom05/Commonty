// Groups on whole devices (groups.rs): made on one, on the other after a sync,
// and of two changes at once neither is lost.
use super::several::second;
use super::*;

fn groups(d: &Device) -> Vec<(String, String, Vec<String>)> {
    let all = d.mail(&Mail::Groups).unwrap();
    let text = |v: &Value| v.as_str().unwrap().to_string();
    all.as_array().unwrap().iter().map(|g| (text(&g["id"]), text(&g["name"]), g["people"].as_array().unwrap().iter().map(text).collect())).collect()
}

fn save(d: &Device, id: Option<&str>, name: &str, people: &[&str]) -> Result<Value, String> {
    d.mail(&Mail::GroupSave { id: id.map(Into::into), name: name.into(), people: people.iter().map(|p| p.to_string()).collect() })
}

#[test]
fn a_group_is_on_every_device_and_no_change_is_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let desk = &second(&w, ann);
    let both = || {
        for _ in 0..3 {
            for d in [ann, desk] {
                d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
                w.sync(d);
                d.mail(&Mail::TakeIn).unwrap();
            }
        }
    };
    assert_eq!(groups(ann), []);
    save(ann, None, " Book  club ", &["Bob@commonty.org", "carol", "bob", "dan@example.org"]).unwrap();
    let (id, name, people) = groups(ann).remove(0);
    assert_eq!((name.as_str(), people.as_slice()), ("Book club", &["bob".to_string(), "carol".into(), "dan@example.org".into()][..]));
    for (name, people) in [("book CLUB", &["bob"][..]), ("", &["bob"]), ("None", &[]), ("Odd", &["<bob"])] {
        assert!(save(ann, None, name, people).is_err(), "{name}");
    }
    let many: Vec<String> = (0..51).map(|n| format!("p{n}")).collect();
    assert!(save(ann, None, "Many", &many.iter().map(String::as_str).collect::<Vec<_>>()).is_err());
    both();
    assert_eq!(groups(desk), groups(ann));
    // one adds, the other takes out and names it anew
    save(ann, Some(&id), "Book club", &["bob", "carol", "dan@example.org", "eve"]).unwrap();
    save(desk, Some(&id), "Readers", &["bob", "carol"]).unwrap();
    both();
    for d in [ann, desk] {
        assert_eq!(groups(d), [(id.clone(), "Readers".to_string(), vec!["bob".to_string(), "carol".into(), "eve".into()])]);
    }
    desk.mail(&Mail::GroupDelete { id: id.clone() }).unwrap();
    both();
    assert_eq!((groups(ann), groups(desk)), (vec![], vec![]));
    assert!(save(ann, Some(&id), "Readers", &["bob"]).is_err(), "one that is gone is not changed");
}
