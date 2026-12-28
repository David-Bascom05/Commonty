//! What a link to a page shows to people without Commonty (links.md, Pages):
//! the page as its export has it, and the files put into it. Only what is
//! named here goes out: no id, no comment, no history, and of another page
//! nothing, unless the person chose the pages inside too.
use super::*;

/// What is kept of a block, and of a run of its text.
const OF_BLOCK: &[&str] = &["type", "text", "depth", "column", "checked", "icon", "tone"];
const OF_RUN: &[&str] = &["text", "marks", "link", "color", "highlight"];

fn only(v: &Value, keys: &[&str]) -> serde_json::Map<String, Value> {
    keys.iter().filter_map(|k| v.get(*k).filter(|x| !x.is_null()).map(|x| (k.to_string(), x.clone()))).collect()
}

fn words_of(v: &Value, keys: &[&str]) -> Value {
    let mut out = only(v, keys);
    if let Some(runs) = v["spans"].as_array() {
        out.insert("spans".into(), runs.iter().map(|r| Value::Object(only(r, OF_RUN))).collect());
    }
    Value::Object(out)
}

fn block(b: &Value) -> Value {
    let mut out = words_of(b, OF_BLOCK);
    if b["type"] == "table" {
        let cell = |c: &Value| words_of(c, &["text"]);
        let rows: Vec<Vec<Value>> = b["table"]["rows"].as_array().into_iter().flatten().map(|r| r["cells"].as_array().into_iter().flatten().map(cell).collect()).collect();
        out["table"] = json!({ "header": b["table"]["header"] == true, "side": b["table"]["side"] == true, "rows": rows });
    }
    out
}

impl Pages {
    /// `{title, blocks, files: [{path, name}]}`; a block of the kind `file`
    /// names one of them. Null: the page is deleted.
    pub(super) fn shown_outside(&mut self, page: &str, inside: bool) -> Result<Value, String> {
        // a link reads it on its own: that is not the person looking at it
        let last = self.last.clone();
        let out = self.outside(page, inside);
        self.last = last;
        out
    }

    fn outside(&mut self, page: &str, inside: bool) -> Result<Value, String> {
        if self.behind() { return Err(self.why_behind()); }
        let Some((_, node)) = self.find(page) else {
            let sections: Vec<String> = self.sidebars.keys().cloned().collect();
            let deleted = sections.iter().any(|s| self.deleted(s).iter().any(|d| d["id"] == page));
            return if deleted { Ok(Value::Null) } else { Err("this page is not here yet".into()) };
        };
        // a table that is a page: its title is above it already
        let (title, blocks) = if node.kind == "database" { (node.title.clone(), self.rows_as_table(page)?.split_off(1)) } else { self.gathered(page, inside)? };
        let mut files: Vec<Value> = Vec::new();
        let mut taken = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for b in &blocks {
            // the line a page inside stands on is that page's title
            if b["type"] == LINE {
                if inside {
                    let title = b["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Untitled");
                    out.push(json!({ "type": "text", "text": format!("{} {title}", b["icon"].as_str().unwrap_or_default()).trim() }));
                }
                continue;
            }
            // a photo or a file of another place: that is another thing to share
            if b["type"] == "photo" { continue; }
            if b["type"] == "file" {
                let Some(path) = b["name"].as_str().filter(|n| file_parts(n).is_some()) else { continue };
                let had = files.iter().find(|f| f["path"] == path).map(|f| f["name"].clone());
                let name = had.unwrap_or_else(|| {
                    let name = file_name(path);
                    let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
                    let free = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{stem} ({n}){end}"))).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or_default();
                    taken.insert(free.to_lowercase());
                    files.push(json!({ "path": path, "name": free }));
                    json!(free)
                });
                out.push(json!({ "type": "file", "text": "", "name": name, "depth": b["depth"], "column": b["column"] }));
                continue;
            }
            out.push(block(b));
        }
        Ok(json!({ "title": title, "blocks": out, "files": files }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{edit, first, pages};

    #[test]
    fn a_page_shown_outside_says_nothing_of_a_page_that_was_not_chosen() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_title", "title": "Trip" }, { "do": "set_text", "block": b, "text": "Pack the tent" }]));
        let sub = p.handle(&json!({ "do": "add_page", "parent": page, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let sb = p.handle(&json!({ "do": "read", "page": sub })).unwrap()["blocks"][0]["id"].clone();
        edit(&mut p, &sub, json!([{ "do": "set_title", "title": "Money" }, { "do": "set_text", "block": sb, "text": "none left" }]));
        p.handle(&json!({ "do": "comment_add", "page": page, "block": b, "text": "is it dry?" })).ok();
        p.last = Some(sub.clone());
        let one = p.shown_outside(&page, false).unwrap();
        assert_eq!(one["title"], "Trip");
        let said = one.to_string();
        assert!(said.contains("Pack the tent"));
        // not the other page, not the comment, not one id
        for not in ["Money", "none left", "is it dry", page.as_str(), sub.as_str(), b.as_str(), "\"id\""] { assert!(!said.contains(not), "{not}: {said}"); }
        let all = p.shown_outside(&page, true).unwrap().to_string();
        assert!(all.contains("Money") && all.contains("none left") && !all.contains(sub.as_str()));
        assert_eq!(p.last.as_deref(), Some(sub.as_str()), "where Pages opens is as it was");
        // deleted: nothing of it is shown, and one unknown here is not taken for that
        p.handle(&json!({ "do": "delete_page", "page": page })).unwrap();
        assert!(p.shown_outside(&page, false).unwrap().is_null());
        assert!(p.shown_outside(&"0".repeat(page.len()), false).is_err());
    }
}
