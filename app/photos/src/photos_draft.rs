//! Edits not saved yet (docs/design/photos.md, Editing): kept on this device
//! as they are made, sealed with its other small records and never in
//! storage, so an app that locks by itself or stops loses none of them.
use commonty_photos_core::recipe::Recipe;
use commonty_photos_store::Photos;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, PoisonError};

const NAME: &str = "drafts";
/// How many photos may have one: the oldest goes first.
const MOST: usize = 50;
static WRITING: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    id: String,
    pub recipe: Recipe,
    /// What was saved when it was begun; none: no edits
    pub over: Option<Recipe>,
}

fn all(lib: &Photos) -> Vec<Draft> {
    lib.local(NAME).ok().flatten().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn of(lib: &Photos, id: &[u8; 32]) -> Option<Draft> {
    let id = hex::encode(id);
    all(lib).into_iter().find(|d| d.id == id)
}

/// The photo's draft from now on, or none. Those of photos deleted for good go.
pub fn keep(lib: &Photos, id: &[u8; 32], draft: Option<(Recipe, Option<Recipe>)>) -> Result<(), String> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let was = all(lib);
    let name = hex::encode(id);
    let mut now: Vec<Draft> = was.iter().filter(|d| d.id != name && lib.library().items.contains_key(&d.id)).cloned().collect();
    if let Some((recipe, over)) = draft {
        recipe.check()?;
        now.push(Draft { id: name, recipe, over });
    }
    now.drain(..now.len().saturating_sub(MOST));
    if now == was { return Ok(()); }
    lib.put_local(NAME, &serde_json::to_vec(&now).map_err(|e| e.to_string())?)
}

/// Those of photos deleted for good go.
pub fn tidy(lib: &Photos) -> Result<(), String> { keep(lib, &[0; 32], None) }
