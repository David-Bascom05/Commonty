//! The debug view: the exact prompt and grammar one message would build, for
//! people (and the benchmark) to read. Nothing here runs a model.

use crate::codes::CodeTable;
use crate::grammar::{self, GrammarOpts};
use crate::prompt::{self, PromptInput};
use crate::types::{AppState, ItemRef, Registry, StateCaps};

pub fn explain(reg: &Registry, state: &AppState, items: &[ItemRef], message: &str, seed: u64) -> String {
    let reg = reg.without_forbidden();
    let state = state.sanitised(&StateCaps::default());
    let codes = CodeTable::build(&reg, items, seed);
    let built = prompt::build(&PromptInput { registry: &reg, codes: &codes, state: &state, memory: &[], history: &[], routine: None, hint: None, message, short: None, page: prompt::Page::Told, most: prompt::HISTORY });
    let g = grammar::build(&reg, &codes, &GrammarOpts::default());
    format!(
        "== prompt ({} bytes, {} cached, tainted: {}) ==\n{}\n== grammar ==\n{}\n",
        built.text.len(),
        built.cached_prefix,
        built.tainted,
        built.text,
        g.unwrap_or_else(|e| format!("{e:?}"))
    )
}
