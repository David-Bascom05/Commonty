//! The window's `games` command
use serde_json::{json, Value};

/// The answer to one action from the window
pub fn answer(action: &Value) -> Result<Value, String> {
    match action["do"].as_str() {
        Some("servers") => Ok(json!({ "mine": [], "invited": [] })),
        Some(_) => Err("Game servers start once this fleet runs remote computers".into()),
        None => Err("not a games action".into()),
    }
}
