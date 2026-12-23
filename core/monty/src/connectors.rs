//! Connector tools as actions (monty.md, Actions): the AI app's connector
//! library, each tool with the schema its connector declares, in the
//! namespace `connector.<name>.<tool>`, obeying the same rules. A new or
//! unknown tool defaults to `risky`. A tool is reachable by `do` only when
//! its connector marks it simple; otherwise only by a hand-off.

use crate::types::{Action, Effect, Param};

#[derive(Clone, Debug)]
pub struct ConnectorTool {
    pub connector: String,
    pub tool: String,
    pub description: String,
    pub params: Vec<Param>,
    /// the connector's own claim that this is a simple, quick tool
    pub simple: bool,
    /// the effect class the member set in Settings, if any
    pub effect: Option<Effect>,
}

fn safe(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl ConnectorTool {
    pub fn id(&self) -> String {
        format!("connector.{}.{}", self.connector, self.tool)
    }
    pub fn action(&self) -> Action {
        Action {
            id: self.id(),
            title: self.tool.clone(),
            description: self.description.clone(),
            params: self.params.clone(),
            effect: self.effect.unwrap_or(Effect::Risky),
        }
    }
}

/// The actions a `do` may choose, and the ids a hand-off may call besides.
/// Names that could escape the namespace are dropped, not repaired.
pub fn split(tools: &[ConnectorTool]) -> (Vec<Action>, Vec<String>) {
    let mut doable = vec![];
    let mut hand_only = vec![];
    for t in tools.iter().filter(|t| safe(&t.connector) && safe(&t.tool)) {
        if t.simple {
            doable.push(t.action());
        } else {
            hand_only.push(t.id());
        }
    }
    (doable, hand_only)
}
