//! The walk's own emoji (docs/design/app.md, Emoji): the `emoji` command over
//! core's rules, in memory
use base64::{engine::general_purpose::STANDARD, Engine as _};
use commonty_app_core::emoji::{a_name, a_picture, Emoji, List};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;

type Pictures = BTreeMap<String, String>;
static OWN: Mutex<Option<(List, Pictures)>> = Mutex::new(None);

/// One's name and picture, for the page that uses it
pub fn picture(id: &str) -> Option<(String, String)> {
    let own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    let (list, pictures) = own.as_ref()?;
    Some((list.emoji.get(id)?.name.clone(), pictures.get(id)?.clone()))
}

pub fn emoji(action: &Value) -> Result<Value, String> {
    let mut own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    let (list, pictures) = own.get_or_insert_with(Default::default);
    let s = |k: &str| action[k].as_str().unwrap_or_default();
    Ok(match s("do") {
        "list" => json!({ "emoji": list.emoji.iter().map(|(id, e)| json!({ "id": id, "name": e.name, "by": e.by })).collect::<Vec<_>>() }),
        "pictures" => json!({ "pictures": action["ids"].as_array().into_iter().flatten().filter_map(|i| Some((i.as_str()?.to_string(), json!(pictures.get(i.as_str()?)?)))).collect::<Map<_, _>>() }),
        "add" => {
            let name = a_name(s("name"))?;
            if !STANDARD.decode(s("base64")).is_ok_and(|b| a_picture(&b)) { return Err("not a small picture".into()); }
            let id = format!("{:032x}", list.emoji.len() + 1);
            list.emoji.insert(id.clone(), Emoji { name: name.clone(), by: "ann".into(), at: 1, more: Map::new() });
            pictures.insert(id.clone(), s("base64").into());
            json!({ "id": id, "name": name })
        }
        "rename" => {
            let name = a_name(s("name"))?;
            list.emoji.get_mut(s("id")).ok_or("no such emoji")?.name = name.clone();
            json!({ "name": name })
        }
        "remove" => { list.emoji.remove(s("id")); pictures.remove(s("id")); json!({ "ok": true }) }
        _ => return Err("unknown action".into()),
    })
}
