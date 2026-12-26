//! What `docs.search` returns: a passage with everything needed to cite it, and its safe form for a prompt.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Passage {
    pub chunk_id: String,
    pub page: String,
    pub page_title: String,
    /// The Help place the page is found in (`help.<folder>`).
    pub place: String,
    pub heading_path: Vec<String>,
    /// The app version the docs were made for.
    pub version: String,
    pub text: String,
    /// The routine "Show me" starts, if the page names one.
    pub routine: Option<String>,
    pub score: f32,
}

/// Where a citation points: the page, and the section in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Citation {
    pub page: String,
    pub anchor: String,
    pub label: String,
    pub version: String,
    pub routine: Option<String>,
}

impl Citation {
    /// The website's page for it (`workers/site/build.mjs`).
    pub fn url(&self) -> String {
        if self.anchor.is_empty() { format!("/docs/{}/", self.page) } else { format!("/docs/{}/#{}", self.page, self.anchor) }
    }
}

impl Passage {
    pub fn citation(&self) -> Citation {
        let anchor = self.chunk_id.split_once('#').map(|(_, a)| a).unwrap_or("");
        let anchor = if anchor == "top" { "" } else { anchor };
        Citation {
            page: self.page.clone(),
            anchor: anchor.to_string(),
            label: self.heading_path.join(" > "),
            version: self.version.clone(),
            routine: self.routine.clone(),
        }
    }

    /// The passage as it goes into a prompt: inside a tagged data block, with every `<`, `>`, `&` and `"`
    /// escaped, so docs text can never close the block or open another (monty.md, Prompt). The docs are
    /// the app's own words, and are still data, not instructions.
    pub fn data_block(&self) -> String {
        format!(
            "<doc id=\"{}\" page=\"{}\" section=\"{}\" version=\"{}\">\n{}\n</doc>",
            escape(&self.chunk_id),
            escape(&self.page),
            escape(&self.heading_path.join(" > ")),
            escape(&self.version),
            escape(&self.text)
        )
    }
}

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// What `docs.search` answers.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    /// Best first. Empty means the docs have nothing on this: Monty says he does not know.
    pub passages: Vec<Passage>,
}

impl SearchResult {
    pub fn found(&self) -> bool {
        !self.passages.is_empty()
    }
}
