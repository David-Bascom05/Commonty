//! What a camera's raw file is shown as (photos.md, Photo types): the picture
//! its camera put inside, until it is edited; from then on its sensor's own
//! light, developed. Which way it was developed is read and written here
//! alone, as a field of its own in the entry; which way an edit asks for is
//! its tool `raw`.
use crate::{library::Item, recipe::Recipe, tools::{Spec, Tool}};
use serde_json::{json, Value};

const KEY: &str = "developed";
pub const TOOL: &str = "raw";
pub(crate) const SPEC: Spec = Spec { name: TOOL, version: 1, check: |t| {
    if t.set.len() == 1 && t.set.get("look").and_then(Value::as_str).and_then(Look::named).is_some() { Ok(()) } else { Err("camera or plain".into()) }
} };

/// How a raw file is developed: as its light is, or with a curve that brings
/// it near its camera's own picture (photos-render, raw_look.rs)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look { Plain, Camera }

impl Look {
    pub const ALL: [Look; 2] = [Look::Plain, Look::Camera];
    pub fn named(word: &str) -> Option<Look> { Look::ALL.into_iter().find(|l| l.name() == word) }
    pub fn name(self) -> &'static str { match self { Look::Plain => "plain", Look::Camera => "camera" } }
    /// The edit that is this look and nothing else
    pub fn alone(self) -> Recipe { let mut r = Recipe::default(); self.put(&mut r); r }
    pub fn put(self, r: &mut Recipe) { r.set(TOOL, Some(Tool::new(SPEC.version, json!({ "look": self.name() })))); }

    /// The look an edit has. One saved without a word of it is as it was
    /// then: plain. A photo without an edit has the camera's.
    pub fn of(edit: Option<&Recipe>) -> Look {
        let Some(r) = edit.filter(|r| !r.is_empty()) else { return Look::Camera };
        r.tool(TOOL).and_then(|t| Look::named(t.set.get("look")?.as_str()?)).unwrap_or(Look::Plain)
    }
}

/// An edit of a raw file about to be drawn or saved, made on the one `saved`:
/// where it says no look it is given the camera's, unless what is saved says
/// none either and stays as it was. None is left of one that has nothing but
/// what a photo without an edit has.
pub fn with_look(edit: Option<Recipe>, saved: Option<&Recipe>) -> Option<Recipe> {
    let mut r = edit.filter(|r| !r.is_empty())?;
    let older = saved.is_some_and(|s| !s.is_empty() && !s.tools.contains_key(TOOL));
    if !r.tools.contains_key(TOOL) && !older { Look::Camera.put(&mut r); }
    (r != Look::Camera.alone()).then_some(r)
}

impl Item {
    /// How the pictures kept of it were developed; None: they are its camera's
    pub fn developed(&self) -> Option<Look> {
        match self.other.get(KEY)? { Value::Bool(true) => Some(Look::Plain), v => Look::named(v.as_str()?) }
    }
    pub fn set_developed(&mut self, look: Look) { self.other.insert(KEY.into(), look.name().into()); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_kept_with_the_entry() {
        let mut i = crate::library::item(1, 5);
        assert_eq!(i.developed(), None);
        for look in Look::ALL {
            i.set_developed(look);
            let back: Item = serde_json::from_str(&serde_json::to_string(&i).unwrap()).unwrap();
            assert_eq!(back.developed(), Some(look));
        }
    }

    #[test]
    fn a_saved_edit_keeps_its_look_and_a_new_one_has_the_cameras() {
        let bright = || { let mut r = Recipe::default(); r.set("exposure", Some(Tool::new(1, json!({ "amount": 1 })))); r };
        let new = with_look(Some(bright()), None).unwrap();
        assert_eq!((Look::of(Some(&new)), Look::of(None)), (Look::Camera, Look::Camera));
        new.check().unwrap();
        // one saved before there were looks, and changed now
        assert_eq!(Look::of(Some(&bright())), Look::Plain);
        let changed = Recipe { turns: 1, ..bright() };
        assert_eq!(with_look(Some(changed.clone()), Some(&bright())), Some(changed));
        // made on one that has a look: said or not, it is the same edit
        assert_eq!(with_look(Some(bright()), Some(&new)), Some(new));
        // the plain one is an edit, the camera's alone is none
        assert_eq!(with_look(Some(Look::Plain.alone()), None), Some(Look::Plain.alone()));
        assert_eq!(with_look(Some(Look::Camera.alone()), Some(&bright())), None);
        assert_eq!(with_look(None, Some(&bright())), None);
        let other: Recipe = serde_json::from_value(json!({ "tools": { "raw": { "v": 1, "look": "odd" } } })).unwrap();
        assert!(other.check().is_err());
    }
}
