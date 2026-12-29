// The colours and places of labels on whole devices (labels.rs): the list has
// them, they stay while a label is in no message, and two devices that change
// them apart keep each other's.
use super::several::second;
use super::*;
use crate::lists::tests::take;

fn looks(d: &Device) -> (Value, Value) {
    let l = d.mail(&Mail::List { filter: MailFilter::default() }).unwrap();
    (l["labels"].clone(), l["colours"].clone())
}

fn colour(d: &Device, label: &str, colour: Option<&str>) -> Result<Value, String> {
    d.mail(&Mail::LabelColour { label: label.into(), colour: colour.map(Into::into) })
}

fn put(d: &Device, label: &str, before: Option<&str>) -> Result<Value, String> {
    d.mail(&Mail::LabelPut { label: label.into(), before: before.map(Into::into) })
}

#[test]
fn two_devices_keep_each_others_label_colours_and_order() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let id = ann.with_client_mut(|c| Ok(take(c, 1).id)).unwrap();
    let label = |label: &str, on| ann.mail(&Mail::Label { ids: vec![id.clone()], label: label.into(), on }).unwrap();
    ["home", "tax", "trips"].iter().for_each(|l| drop(label(l, true)));
    assert_eq!(looks(ann), (json!(["home", "tax", "trips"]), json!({})));
    assert!(colour(ann, "home", Some("#ff0000")).is_err() && colour(ann, "none", Some("red")).is_err() && put(ann, "tax", Some("none")).is_err());

    let desk = &second(&w, ann);
    assert_eq!(looks(desk).0, json!(["home", "tax", "trips"]));
    colour(ann, "home", Some("red")).unwrap();
    put(ann, "trips", Some("home")).unwrap();
    assert_eq!(looks(ann), (json!(["trips", "home", "tax"]), json!({ "home": "red" })));
    colour(desk, "tax", Some("teal")).unwrap();
    put(desk, "home", None).unwrap();
    assert_eq!(looks(desk), (json!(["tax", "trips", "home"]), json!({ "tax": "teal" })));
    let mut told = false;
    for _ in 0..3 {
        for d in [ann, desk] {
            d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            w.sync(d);
            told |= d.mail(&Mail::TakeIn).unwrap()["changed"] == true;
        }
    }
    assert!(told, "the screen is told to draw them");
    for d in [ann, desk] {
        assert_eq!(looks(d), (json!(["trips", "tax", "home"]), json!({ "home": "red", "tax": "teal" })));
    }

    // in no message for a while: as it was when it is used again
    label("home", false);
    assert_eq!(looks(ann), (json!(["trips", "tax"]), json!({ "tax": "teal" })));
    label("home", true);
    assert_eq!(looks(ann), (json!(["trips", "tax", "home"]), json!({ "home": "red", "tax": "teal" })));
    colour(ann, "home", None).unwrap();
    assert_eq!(looks(ann).1, json!({ "tax": "teal" }));
}
