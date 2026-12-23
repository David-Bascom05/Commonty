//! What the app hands this crate. Page text is never here: only titles, the
//! path of the page in its sidebar and what kind it is.

use commonty_monty_api::state::cut;
use commonty_monty_api::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Page,
    Database,
    Section,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub space: String,
    pub id: String,
    pub kind: Kind,
    pub title: String,
    /// the titles above it in the sidebar, outermost first
    pub parents: Vec<String>,
    /// the member wrote the title (else it is from a shared section)
    pub mine: bool,
    /// a database's column names
    pub columns: Vec<String>,
    pub updated: u64,
}

fn clean(s: &str, max: usize) -> String {
    cut(
        &s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>(),
        max,
    )
}

/// Titles and where they sit, never bodies: "find it by what it says" is
/// `pages.search`, the service's own search.
pub fn items(pages: &[Page], space: &str) -> Vec<IndexItem> {
    pages
        .iter()
        .filter(|p| p.space == space || space == "space")
        .map(|p| {
            let (kind, place, what) = match p.kind {
                Kind::Page => ("page", "pages.page", "Page"),
                Kind::Database => ("database", "pages.database", "Database"),
                Kind::Section => ("section", "pages.section", "Section"),
            };
            let mut d = what.to_string();
            if !p.parents.is_empty() {
                d.push_str(&format!(" in {}", p.parents.join(" / ")));
            }
            if !p.columns.is_empty() {
                d.push_str(&format!(", columns {}", p.columns.join(", ")));
            }
            IndexItem {
                id: format!("pages:{kind}/{}", p.id),
                kind: kind.into(),
                title: clean(&p.title, 200),
                description: clean(&d, 300),
                place: place.into(),
                origin: if p.mine {
                    Origin::Member
                } else {
                    Origin::Foreign
                },
                updated: p.updated,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagesScreen {
    /// a published place id
    pub place: String,
    pub title: String,
    pub section: Option<String>,
    pub can_edit: Option<bool>,
    pub published: Option<bool>,
    /// the kind of what is selected, never its text: ("block", n) pairs
    pub selected_blocks: usize,
    pub mine: bool,
    pub id: Option<String>,
}

impl PagesScreen {
    pub fn state(&self) -> AppState {
        let origin = if self.mine {
            Origin::Member
        } else {
            Origin::Foreign
        };
        let mut fields = vec![Field {
            name: "title".into(),
            value: self.title.clone(),
            // a page in a shared section has somebody else's title, and the
            // schema cannot say which, so it is always foreign
            origin: Origin::Foreign,
            share: Share::Decide,
        }];
        if let Some(s) = &self.section {
            fields.push(Field {
                name: "section".into(),
                value: s.clone(),
                origin: Origin::Foreign,
                share: Share::Decide,
            });
        }
        if let Some(e) = self.can_edit {
            fields.push(Field {
                name: "can-edit".into(),
                value: e.to_string(),
                origin: Origin::App,
                share: Share::Decide,
            });
        }
        if let Some(p) = self.published {
            fields.push(Field {
                name: "published".into(),
                value: p.to_string(),
                origin: Origin::App,
                share: Share::Decide,
            });
        }
        let visible = match &self.id {
            Some(id) => vec![ItemRef {
                id: format!("pages:page/{id}"),
                kind: "page".into(),
                title: self.title.clone(),
                origin,
            }],
            None => vec![],
        };
        AppState {
            app: "pages".into(),
            place: self.place.clone(),
            title: self.title.clone(),
            summary: format!(
                "Pages, '{}', {} blocks selected",
                self.title, self.selected_blocks
            ),
            selection: vec![],
            visible,
            fields,
            control_in_focus: None,
        }
    }
}
