//! The device's part of the editor's Filters (docs/design/photos.md, Filters:
//! the spec): the looks there are, the person's own and how they change, and
//! another photo's colours. The window and a program ask through here alike.
use crate::photos::{library_of, Store};
use crate::photos_agent::Screen;
use commonty_agent::proto::Grant;
use commonty_app_device::device::Device;
use commonty_photos_core::{looks::{made_of, Look, LOOK, LOOKS}, pack::Size, preset, recipe::Recipe};
use commonty_photos_render::{ask::{ask, Seen}, Looked};
use commonty_photos_store::looks::{self, Change, Looks};
use commonty_photos_store::Blobs;
use serde_json::{json, Value};

// `draws`: whether this version can draw every tool in it
fn said(l: &Look) -> Value { json!({ "name": l.name, "draws": l.unknown().is_none() }) }
fn own(l: &Looks, id: &str) -> Value {
    l.saved.iter().find(|s| s.id == id).map_or(Value::Null, |s| { let mut v = said(&s.look()); v["id"] = json!(s.id); v })
}

/// Those the app comes with, by their groups, and the person's own.
pub fn list(b: &dyn Blobs) -> Value {
    let mine = looks::read(b);
    json!({
        "looks": LOOKS.iter().map(|g| { let mut v = said(&g.look()); v["group"] = json!(g.group); v }).collect::<Vec<_>>(),
        "own": mine.saved.iter().map(|s| own(&mine, &s.id)).collect::<Vec<_>>(),
    })
}

/// An edit's light and colours under a name, one of the person's looks from now on.
pub fn make(b: &dyn Blobs, name: &str, of: &Recipe) -> Result<Value, String> {
    let l = looks::change(b, &Change::Make { name, tools: &of.tools })?;
    Ok(l.saved.last().map_or(Value::Null, |s| own(&l, &s.id)))
}

/// One of Lightroom's presets, and what it sets that has no counterpart here.
/// A name that is taken has a number after it, as a file brought in has.
pub fn import(b: &dyn Blobs, name: Option<&str>, file: &[u8]) -> Result<Value, String> {
    let p = preset::preset(file)?;
    let (wanted, now) = (name.unwrap_or(&p.look.name).trim(), looks::read(b));
    let short: String = wanted.chars().take(commonty_photos_core::looks::LONGEST_NAME - 4).collect();
    let name = (1..100).map(|n| if n == 1 { wanted.to_string() } else { format!("{short} {n}") }).find(|n| !now.taken(n)).ok_or("a look has that name already")?;
    let l = looks::change(b, &Change::Make { name: &name, tools: &p.look.tools })?;
    let mut v = l.saved.last().map_or(Value::Null, |s| own(&l, &s.id));
    v["missing"] = json!(p.missing);
    Ok(v)
}

pub fn rename(b: &dyn Blobs, look: &str, name: &str) -> Result<Value, String> {
    let id = looks::read(b).own(look)?.id.clone();
    Ok(own(&looks::change(b, &Change::Rename { look: &id, name })?, &id))
}

pub fn delete(b: &dyn Blobs, look: &str) -> Result<Value, String> {
    looks::change(b, &Change::Delete { look })?;
    Ok(json!({ "deleted": true }))
}

// what the editor's window may look at: the photo it is open on, Hidden's too
// while that is open; another photo as a program may that was given them all
struct Window<'a, F: Fn() -> Result<Vec<u8>, String>> { own: Looked<F>, others: &'a dyn Seen }
impl<F: Fn() -> Result<Vec<u8>, String>> Seen for Window<'_, F> {
    fn picture(&self) -> Result<&commonty_photos_render::RgbImage, String> { self.own.picture() }
    fn size(&self) -> Result<(u32, u32), String> { self.own.size() }
    fn look(&self, name: &str) -> Result<Recipe, String> { self.others.look(name) }
    fn other(&self, id: &str) -> Result<commonty_photos_render::RgbImage, String> { self.others.other(id) }
}

/// The Filters tab's: nothing named, the looks there are. `change`: one of the
/// person's own made of `recipe`, brought in, renamed or deleted. With the
/// photo's `id` and the edit in hand: `side`, the looks and this photo through
/// each (`sheet`, a JPEG: none, `at` where the edit's own look is no longer
/// among them, the person's own, the app's); `ask`, `look` or `match` as
/// programs ask it; `open`, its look put into Adjust's tools.
pub(crate) fn window(device: &Device, action: &Value, shown: bool) -> Result<Value, String> {
    let b = Store(device);
    if action["many"].is_array() { return many(device, action, shown); }
    let Some(id) = action["id"].as_str() else { return general(action, &b) };
    let id = commonty_photos_core::fingerprint::parse(id).ok_or("no such photo")?;
    let p = library_of(device)?;
    let lib = p.read();
    let item = lib.get(&id, shown).cloned().ok_or("no such photo")?;
    let grant = Grant::all();
    of_photo(action, &b, (item.width, item.height), || lib.image(&b, Size::Screen, &id, shown), &Screen::of(&lib, Store(device), &grant, id))
}

// how many photos a look goes on in one request: each is drawn
const MANY: usize = 50;

// `look: { name, strength }` on each of `many`, in place of the look it has,
// saved as a copy beside it. Refused whole when one of them may not be seen. A
// word in `undo` takes all those copies back to Trash, with those of the word
// `with` (photos_undo.rs)
fn many(device: &Device, action: &Value, shown: bool) -> Result<Value, String> {
    let (p, b) = (library_of(device)?, Store(device));
    let ids = action["many"].as_array().into_iter().flatten().map(|i| i.as_str().and_then(commonty_photos_core::fingerprint::parse)).collect::<Option<Vec<_>>>().ok_or("no such photo")?;
    if ids.is_empty() || ids.len() > MANY { return Err(format!("from 1 to {MANY} photos at once")); }
    p.read().check(&ids, shown)?;
    let others = Screen::of(&p.read(), Store(device), &Grant::all(), ids[0]).look(action["look"]["name"].as_str().ok_or("say which look, by its name")?)?;
    let (mut made, mut error) = (Vec::new(), None);
    for i in ids {
        let one = || -> Result<Option<[u8; 32]>, String> {
            let Some(item) = p.read().get(&i, shown).filter(|i| i.media != 1).cloned() else { return Ok(None) };
            let mut r = commonty_photos_store::marks::read(&b, &item)?.edits.unwrap_or_default();
            r.set(LOOK, others.tool(LOOK).cloned());
            let whole = json!({ "look": { "strength": action["look"]["strength"] } });
            ask(&mut r, whole.as_object().ok_or("no look")?, &Looked::new((item.width, item.height), || Err("not looked at".into())))?;
            let said = crate::photos_saved::copy(device, &i, &r, &[], shown)?;
            Ok(said["id"].as_str().and_then(commonty_photos_core::fingerprint::parse))
        };
        match one() { Ok(id) => made.extend(id), Err(e) => { error = Some(e); break; } }
    }
    let undo = crate::photos_undo::did(device, crate::photos_many::What::Trash, &made, action["with"].as_str());
    Ok(json!({ "changed": made.iter().map(hex::encode).collect::<Vec<_>>(), "error": error, "undo": undo }))
}

// the edit in hand
fn edit(action: &Value) -> Result<Recipe, String> {
    let r: Recipe = serde_json::from_value(action["recipe"].clone()).map_err(|e| e.to_string())?;
    r.check()?;
    Ok(r)
}

/// What is asked of no photo: the looks, one of them whole (`look`), and a change to the person's own.
pub fn general(action: &Value, b: &dyn Blobs) -> Result<Value, String> {
    let text = |v: &Value| v.as_str().map(str::to_string).ok_or("say which, by its name");
    // one look as an edit has it: a collage's page puts it on its own photos
    if let Some(name) = action["look"].as_str() {
        let look = looks::read(b).saved.iter().map(|s| s.look()).chain(LOOKS.iter().map(|g| g.look())).find(|l| l.name == name).ok_or("no look has that name")?;
        return Ok(json!({ "tool": look.tool() }));
    }
    let Some((what, v)) = action["change"].as_object().and_then(|c| c.iter().next()) else { return Ok(list(b)) };
    match what.as_str() {
        "make" => make(b, &text(&v["name"])?, &edit(action)?),
        "import" => import(b, v["name"].as_str(), text(&v["preset"])?.as_bytes()),
        "rename" => rename(b, &text(&v["look"])?, &text(&v["name"])?),
        "delete" => delete(b, &text(&v["look"])?),
        _ => Err("no such change".into()),
    }
}

/// What is asked with a photo: its size, the picture a screen shows of it, and
/// who answers for looks and other photos.
pub fn of_photo(action: &Value, b: &dyn Blobs, whole: (u32, u32), screen: impl Fn() -> Result<Vec<u8>, String>, others: &dyn Seen) -> Result<Value, String> {
    let mut r = edit(action)?;
    if action["open"] == true {
        let tools = made_of(&r.tools);
        r.set(LOOK, None);
        r.tools.extend(tools);
        r.check()?;
        return Ok(json!({ "recipe": r }));
    }
    let own = Looked::new(whole, screen);
    if let Some(side) = action["side"].as_u64() {
        let (mine, mut said) = (looks::read(b), list(b));
        // (one this version can't draw stands there as the photo without it)
        let all: Vec<Look> = mine.saved.iter().map(|s| s.look()).chain(LOOKS.iter().map(|g| g.look())).collect();
        let now = r.tool(LOOK).and_then(|t| Look::of(t).ok()).filter(|l| !all.iter().any(|a| a.name == l.name && a.tools == l.tools));
        said["at"] = json!(now.as_ref().map(|l| &l.name));
        let sheet: Vec<Option<Look>> = std::iter::once(None).chain(now.map(|l| Some(Look { strength: 100.0, ..l }))).chain(all.into_iter().map(Some)).collect();
        use base64::Engine;
        let jpeg = commonty_photos_render::looks_sheet(own.picture()?, whole, &r, &sheet, side as u32)?;
        said["sheet"] = json!(base64::engine::general_purpose::STANDARD.encode(jpeg));
        return Ok(said);
    }
    let seen = Window { own, others };
    Ok(match ask(&mut r, action["ask"].as_object().filter(|a| a.keys().all(|k| k == "look" || k == "match")).ok_or("say what to do")?, &seen) {
        Ok(_) => json!({ "recipe": r }),
        Err(e) => json!({ "refused": e.split_once(": ").map_or(e.as_str(), |(_, e)| e) }),
    })
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use crate::photos::PhotosExt;
    use crate::photos_undo::tests::device;
    use serde_json::{json, Value};

    // each is saved as a copy with its own edit kept under the look, and one
    // word takes back the copies alone, asked for in parts or not
    #[test]
    fn a_look_goes_on_many_and_one_undo_takes_it_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 3);
        let count = |view: &str| d.photos(&json!({ "do": "summary", "view": view })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>();
        let many = |ids: &[Value], look: Value, with: &Value| d.photos(&json!({ "do": "filters", "many": ids, "look": look, "with": with }));
        let film = || json!({ "name": "Film", "strength": 80 });
        let edited = d.photos(&json!({ "do": "copy", "id": ids[0], "recipe": { "turns": 1, "tools": { "exposure": { "v": 1, "amount": 1 } } } })).unwrap()["id"].clone();
        let one = many(std::slice::from_ref(&edited), film(), &Value::Null).unwrap();
        let two = many(&ids[1..], film(), &one["undo"]).unwrap();
        assert!(two["undo"] == one["undo"] && one["error"].is_null() && two["changed"].as_array().unwrap().len() == 2, "{one} {two}");
        let kept = d.photos(&json!({ "do": "edits", "id": one["changed"][0] })).unwrap()["edits"].clone();
        assert!(kept["turns"] == 1 && kept["tools"]["exposure"]["amount"] == 1 && kept["tools"]["look"]["name"] == "Film" && kept["tools"]["look"]["strength"] == 80.0, "{kept}");
        assert_eq!(count("timeline"), 7);
        assert!(d.photos(&json!({ "do": "edits", "id": edited })).unwrap()["edits"]["tools"]["look"].is_null(), "what it was made of stays");
        // nothing of it where one is hidden, there are too many, or there is no such look
        d.photos(&json!({ "do": "hide", "id": ids[2], "on": true })).unwrap();
        assert!(many(&ids, film(), &Value::Null).is_err() && many(&vec![ids[0].clone(); 51], film(), &Value::Null).is_err() && many(&[], film(), &Value::Null).is_err());
        for bad in [json!({ "name": "None such" }), json!({ "name": "Film", "strength": 300 }), json!({})] { assert!(many(&ids[..1], bad.clone(), &Value::Null).map_or(true, |v| !v["error"].is_null()), "{bad}"); }
        assert_eq!(count("timeline"), 6);
        assert_eq!(d.photos(&json!({ "do": "undo", "of": one["undo"] })).unwrap()["changed"].as_array().unwrap().len(), 3);
        assert!(count("timeline") == 3 && count("trash") == 3);
    }
}
