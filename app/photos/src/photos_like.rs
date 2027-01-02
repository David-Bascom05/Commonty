//! One photo's edit on many others, from the window (docs/design/photos.md,
//! Adjust: the spec): its light and colour alone (photos-core, given.rs), each
//! saved as a copy, and one word takes all those copies back.
use crate::photos::{library_of, Store};
use commonty_app_device::device::Device;
use commonty_photos_core::{fingerprint::parse, recipe::Recipe};
use serde_json::{json, Value};

// how many photos in one request
const MANY: usize = 50;

/// `{ id }`: what of that photo's edit goes onto others (`recipe`), and the
/// names of what stays behind (`left`). `{ many, recipe, with }`: that on each.
/// Refused whole when one of them may not be seen; `with` is the word of a
/// request before this one, which this goes with (photos_undo.rs).
pub(crate) fn window(device: &Device, action: &Value, shown: bool) -> Result<Value, String> {
    let (p, b) = (library_of(device)?, Store(device));
    let edit_of = |i: &[u8; 32]| -> Result<Option<Recipe>, String> {
        let Some(item) = p.read().get(i, shown).filter(|i| i.media != 1).cloned() else { return Ok(None) };
        Ok(Some(commonty_photos_store::marks::read(&b, &item)?.edits.unwrap_or_default()))
    };
    if let Some(id) = action["id"].as_str() {
        let (recipe, left) = parse(id).map(|i| edit_of(&i)).transpose()?.flatten().ok_or("no such photo")?.given();
        return Ok(json!({ "recipe": recipe, "left": left }));
    }
    let ids = action["many"].as_array().into_iter().flatten().map(|i| i.as_str().and_then(parse)).collect::<Option<Vec<_>>>().ok_or("no such photo")?;
    if ids.is_empty() || ids.len() > MANY { return Err(format!("from 1 to {MANY} photos at once")); }
    p.read().check(&ids, shown)?;
    let from: Recipe = serde_json::from_value(action["recipe"].clone()).map_err(|e| e.to_string())?;
    from.check()?;
    if from.given().0 == Recipe::default() { return Err("there is no light or colour in that edit".into()); }
    let (mut made, mut error) = (Vec::new(), None);
    for i in ids {
        let one = || -> Result<Option<[u8; 32]>, String> {
            let Some(mut r) = edit_of(&i)? else { return Ok(None) };
            r.take(&from);
            Ok(crate::photos_saved::copy(device, &i, &r, &[], shown)?["id"].as_str().and_then(parse))
        };
        match one() { Ok(id) => made.extend(id), Err(e) => { error = Some(e); break; } }
    }
    let undo = crate::photos_undo::did(device, crate::photos_many::What::Trash, &made, action["with"].as_str());
    Ok(json!({ "changed": made.iter().map(hex::encode).collect::<Vec<_>>(), "error": error, "undo": undo }))
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use crate::photos::PhotosExt;
    use crate::photos_undo::tests::device;
    use serde_json::{json, Value};

    #[test]
    fn an_edit_goes_on_many_without_its_crop_and_one_undo_takes_it_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 4);
        let count = |view: &str| d.photos(&json!({ "do": "summary", "view": view })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>();
        let like = |ids: &[Value], recipe: &Value, with: &Value| d.photos(&json!({ "do": "like", "many": ids, "recipe": recipe, "with": with }));
        let copy = |id: &Value, recipe: Value| d.photos(&json!({ "do": "copy", "id": id, "recipe": recipe })).unwrap()["id"].clone();
        let edits = |id: &Value| d.photos(&json!({ "do": "edits", "id": id })).unwrap()["edits"].clone();
        let from = copy(&ids[0], json!({ "crop": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 }, "tools": { "exposure": { "v": 1, "amount": 1 }, "masks": { "v": 1, "list": [{ "shape": { "kind": "line", "from": [0, 0], "to": [1, 1] }, "tools": {} }] } } }));
        let turned = copy(&ids[1], json!({ "turns": 1, "tools": { "tint": { "v": 1, "amount": 9 } } }));
        let taken = d.photos(&json!({ "do": "like", "id": from })).unwrap();
        assert_eq!(taken["left"], json!(["crop", "masks"]));
        // what belongs to the one photo does not go, not even when it is sent
        let mut sent = taken["recipe"].clone();
        sent["turns"] = json!(3);
        let one = like(std::slice::from_ref(&turned), &sent, &Value::Null).unwrap();
        let two = like(&ids[2..], &sent, &one["undo"]).unwrap();
        assert!(one["error"].is_null() && two["undo"] == one["undo"] && two["changed"].as_array().unwrap().len() == 2, "{one} {two}");
        let got = edits(&one["changed"][0]);
        assert!(got["turns"] == 1 && got["crop"].is_null() && got["tools"]["exposure"]["amount"] == 1 && got["tools"]["tint"].is_null() && got["tools"]["masks"].is_null(), "{got}");
        assert_eq!(edits(&turned)["tools"]["tint"]["amount"], 9, "what it was made of stays");
        assert_eq!(count("timeline"), 9);
        // nothing of it where one is hidden, there are too many, or nothing goes
        d.photos(&json!({ "do": "hide", "id": ids[3], "on": true })).unwrap();
        for (many, recipe) in [(&ids[..], &sent), (&vec![ids[0].clone(); 51][..], &sent), (&[][..], &sent), (&ids[..1], &json!({ "turns": 1 })), (&ids[..1], &Value::Null)] {
            assert!(like(many, recipe, &Value::Null).is_err(), "{} {recipe}", many.len());
        }
        assert!(d.photos(&json!({ "do": "like", "id": ids[3] })).is_err());
        assert_eq!(count("timeline"), 8);
        assert_eq!(d.photos(&json!({ "do": "undo", "of": one["undo"] })).unwrap()["changed"].as_array().unwrap().len(), 3);
        assert!(count("timeline") == 5 && count("trash") == 3);
    }
}
