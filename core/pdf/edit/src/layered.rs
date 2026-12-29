//! The layers a PDF opens with (8.11.4.3), made those that are shown now.
use crate::append::{append, check, may_append, Clean};
use crate::arrange::dict_of;
use crate::marks::key;
use crate::Refused;
use commonty_pdf::layers::Layers;
use commonty_pdf::{Cancel, Dict, Document, ObjId, Object};
use std::collections::BTreeMap;

/// `doc` with its layers on and off as they are shown now (`Document::show_layer`) whenever it is opened, read back:
/// an update after its own bytes
pub fn keep_layers(doc: &Document, cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let now = Layers::of(doc);
    if now == Layers::told(doc) {
        return Err(Refused::Unchanged);
    }
    let root = doc.root().ok_or(Refused::OtherFile)?;
    if !Clean::new(doc, cancel).is(root.num) {
        return Err(Refused::Damaged("an object to change was not read whole"));
    }
    let mut catalog = dict_of(doc, root)?;
    let part = |d: &Dict, k: &str| doc.dict_get(d, k).and_then(|o| o.as_dict().cloned());
    let mut all = part(&catalog, "OCProperties").ok_or(Refused::OtherFile)?;
    let mut first = part(&all, "D").unwrap_or_default();
    let mut off: Vec<ObjId> = now.off().filter_map(|n| Some(doc.locate(n)?.id)).collect();
    off.sort_unstable_by_key(|r| r.num);
    first.remove(&key("BaseState"));
    first.remove(&key("ON"));
    first.insert(key("OFF"), Object::Array(off.into_iter().map(Object::Ref).collect()));
    // what would switch them by itself as it is opened, but not what does for the printer
    if let Some(Object::Array(by)) = doc.dict_get(&first, "AS").as_deref() {
        let stays = |o: &&Object| doc.resolve(o).as_dict().is_some_and(|d| doc.dict_get(d, "Event").is_none_or(|e| e.as_name().is_none_or(|n| *n != *"View")));
        first.insert(key("AS"), Object::Array(by.iter().filter(stays).cloned().collect()));
    }
    all.insert(key("D"), Object::Dict(first));
    catalog.insert(key("OCProperties"), Object::Dict(all));
    let changed = BTreeMap::from([(root.num, Object::Dict(catalog))]);
    let new = doc.changed(append(doc, &changed)?, cancel)?;
    check(doc, &new, &changed)?;
    if Layers::told(&new) != now {
        return Err(Refused::ReadBack("its layers"));
    }
    Ok(new)
}
