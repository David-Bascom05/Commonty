// Lines to another page: written there with all they carry, then taken out here,
// so that whatever goes wrong between leaves them twice and never nowhere
use super::*;

impl Pages {
    /// `blocks`, in their order, to the page `to`: at its end, or behind `after`
    /// (null: at its top), the first `depth` deep, and in the columns `columns` there
    /// (one for each, null: none). A page's line takes its page along. Gives where they stood and what they are called there, so that the
    /// same goes the other way
    pub(super) fn move_lines(&mut self, a: &Value) -> Result<Value, String> {
        let (page, to) = (a["page"].as_str().ok_or("no page")?, a["to"].as_str().ok_or("no place")?);
        let from: Vec<&str> = a["blocks"].as_array().ok_or("no blocks")?.iter().filter_map(Value::as_str).collect();
        if from.is_empty() || from.len() > MAX_EDITS { return Err("not lines to move".into()); }
        let (section, _) = self.find(page).ok_or("no such page")?;
        let (there, place) = self.find(to).ok_or("no such page")?;
        if to == page || there != section || place.kind == "database" { return Err("lines cannot go there".into()); }
        let depth_to = a["depth"].as_u64().unwrap_or(0);
        if depth_to > DEEPEST { return Err("not a depth".into()); }
        let (id, tid) = (unhex(page).ok_or("not a page")?, unhex(to).ok_or("not a page")?);
        // all of it is looked at before any of it is changed
        for sub in from.iter().filter_map(|b| Self::line_of(b)) {
            let (_, n) = self.find(sub).ok_or("no such page")?;
            if sub == to || has_page(&n.children, to) { return Err("a page cannot go inside itself".into()); }
        }
        let mut lines = vec![];
        for b in &from { let real = self.block(page, id, b)?; lines.push((Self::line_of(b), real)); }
        let blocks = self.page_doc(page)?.blocks();
        let all = lines.iter().map(|(_, b)| blocks.iter().find(|x| x.id == *b).cloned().ok_or("no such block")).collect::<Result<Vec<_>, _>>()?;
        let first = blocks.iter().position(|x| x.id == lines[0].1).ok_or("no such block")?;
        let was = json!({ "after": first.checked_sub(1).map(|i| match blocks[i].props.get(LINE).and_then(Value::as_str) { Some(p) => format!("{}{p}", lines::ID), None => blocks[i].id.clone() }), "depth": depth(&all[0]).unwrap_or(0), "columns": all.iter().map(column).collect::<Vec<_>>() });
        let columns: Vec<Option<u64>> = (0..from.len()).map(|i| a["columns"][i].as_u64().filter(|n| (1..=COLUMNS).contains(n))).collect();
        let mut after = match a.get("after") {
            Some(Value::String(x)) => Some(self.block(to, tid, x)?),
            Some(_) => None,
            // the empty line a page ends with stays its last
            None => { let l = self.page_doc(to)?.blocks(); let n = l.len(); let bare = l.last().is_some_and(|b| b.kind == "text" && b.text.iter().all(|s| s.text.is_empty())); l.get(n.wrapping_sub(1 + usize::from(bare))).map(|b| b.id.clone()) }
        };
        let base = depth(&all[0]).unwrap_or(0);
        let lent = own::pictures(self.page_doc(page)?);
        let (did, made) = self.tracked(to, |p| -> Result<Vec<String>, String> {
            let mut made = vec![];
            for (((sub, _), b), n) in lines.iter().zip(&all).zip(&columns) {
                let deep = json!((depth(b).unwrap_or(0).saturating_sub(base) + depth_to).min(DEEPEST));
                let new = if let Some(sub) = sub {
                    p.move_page(&json!({ "page": sub, "parent": to }))?;
                    let name = format!("{}{sub}", lines::ID);
                    let real = p.block(to, tid, &name)?;
                    p.page_doc(to)?.set_block_prop(&real, "depth", &deep).map_err(err)?;
                    if let Some(n) = n { p.page_doc(to)?.set_block_prop(&real, "column", &json!(n)).map_err(err)?; }
                    if let Some(v) = b.props.get("inline") { p.page_doc(to)?.set_block_prop(&real, "inline", v).map_err(err)?; }
                    made.push(name);
                    real
                } else {
                    let d = p.page_doc(to)?;
                    let mut b = b.clone();
                    b.props.insert("depth".into(), deep);
                    b.props.remove("column");
                    if let Some(n) = n { b.props.insert("column".into(), json!(n)); }
                    copy::write(d, &[b], None, |p| Some(p.to_string()))?;
                    let new = d.blocks().last().ok_or("no such block")?.id.clone();
                    made.push(new.clone());
                    new
                };
                let d = p.page_doc(to)?;
                let now = d.blocks();
                let place = |x: &str| now.iter().position(|b| b.id == x).ok_or("no such block");
                let i = place(&new)?;
                let at = match &after { Some(x) => { let j = place(x)?; if i < j { j } else { j + 1 } } None => 0 };
                if at != i { d.move_block(&new, None, at).map_err(err)?; }
                after = Some(new);
            }
            own::lend(&lent, p.page_doc(to)?)?;
            Ok(made)
        })?;
        let step = STEP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.page_doc(to)?.keep_step(did, Some(step));
        self.touched.push(tid);
        let made = made?;
        let (did, r) = self.tracked(page, |p| -> Result<(), String> {
            let d = p.page_doc(page)?;
            for (_, b) in lines.iter().filter(|(sub, _)| sub.is_none()) { d.delete_block(b).map_err(err)?; }
            if d.blocks().is_empty() { d.add_block(None, 0, "text").map_err(err)?; }
            Ok(())
        })?;
        self.page_doc(page)?.keep_step(did, Some(step));
        self.touched.push(id);
        r?;
        Ok(json!({ "made": made, "was": was }))
    }
}

#[cfg(test)]
mod tests {
    use crate::pages::tests::{edit, first, pages};
    use super::*;

    fn read(p: &mut Pages, page: &str) -> Vec<Value> { p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().clone() }
    fn words(p: &mut Pages, page: &str) -> Vec<String> { read(p, page).iter().map(|x| x["text"].as_str().unwrap_or(x["type"].as_str().unwrap_or("-")).to_string()).collect() }
    fn add(p: &mut Pages, parent: Option<&str>) -> String { p.handle(&json!({ "do": "add_page", "parent": parent, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string() }

    #[test]
    fn lines_go_to_another_page_with_all_they_carry_and_back() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let other = add(&mut p, None);
        let sub = add(&mut p, Some(&page));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "top" }, { "do": "add_block", "after": b, "new": "t", "type": "toggle" }, { "do": "set_text", "block": "t", "text": "Shop" }, { "do": "mark", "block": "t", "start": 0, "end": 4, "key": "bold", "value": true }, { "do": "set_prop", "block": "t", "key": "depth", "value": 1 }, { "do": "set_prop", "block": "t", "key": "column", "value": 2 },
            { "do": "add_block", "after": "t", "new": "w", "type": "todo" }, { "do": "set_text", "block": "w", "text": "milk" }, { "do": "set_prop", "block": "w", "key": "checked", "value": true }, { "do": "set_prop", "block": "w", "key": "depth", "value": 2 },
            { "do": "add_block", "after": "w", "new": "g", "type": "text" }, { "do": "add_table", "block": "g", "words": [["a", "b"], ["c"]] }, { "do": "set_prop", "block": "g", "key": "depth", "value": 2 },
            { "do": "add_block", "after": "g", "new": "e", "type": "text" }, { "do": "set_text", "block": "e", "text": "end" }]));
        let line = format!("page:{sub}");
        let was = read(&mut p, &page);
        let r = p.handle(&json!({ "do": "move_lines", "page": page, "to": other, "blocks": ["t", "w", "g", line] })).unwrap();
        let there = read(&mut p, &other);
        assert_eq!(there.iter().map(|x| x["type"].as_str().unwrap()).collect::<Vec<_>>(), ["toggle", "todo", was[3]["type"].as_str().unwrap(), "page", "text"]);
        assert_eq!((&there[0]["spans"], &there[1]["checked"], &there[1]["depth"], &there[0]["depth"]), (&was[1]["spans"], &json!(true), &json!(1), &Value::Null));
        assert_eq!((&was[1]["column"], &there[0]["column"], &r["was"]["columns"][0]), (&json!(2), &Value::Null, &json!(2)), "its column stays behind");
        let cells = |x: &Value| x["table"]["rows"].as_array().map(|r| r.iter().map(|r| r["cells"].as_array().unwrap().iter().map(|c| c["text"].clone()).collect::<Vec<_>>()).collect::<Vec<_>>());
        assert_eq!((cells(&there[2]).unwrap().len(), cells(&there[2])), (2, cells(&was[3])));
        // (the last is the one a table at the end has below it)
        assert_eq!(words(&mut p, &page), ["top", "end", ""]);
        assert_eq!(p.find(&sub).and_then(|_| p.all_nodes().into_iter().find(|(_, n, _)| n.page == sub)).and_then(|(_, _, up)| up), Some(other.clone()));
        // the same the other way: as it was
        p.handle(&json!({ "do": "move_lines", "page": other, "to": page, "blocks": r["made"], "after": r["was"]["after"], "depth": r["was"]["depth"], "columns": r["was"]["columns"] })).unwrap();
        let bare = |l: &[Value]| l.iter().map(|x| { let mut x = x.clone(); x["id"] = json!(""); x["table"] = json!(cells(&x)); x }).collect::<Vec<_>>();
        let back = read(&mut p, &page);
        assert_eq!(bare(&back)[..4], bare(&was)[..4]);
        assert_eq!(back.len(), was.len());
        assert_eq!(words(&mut p, &other), [""]);
    }

    #[test]
    fn a_page_left_with_no_line_has_an_empty_one_and_undo_is_of_each_page() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let other = add(&mut p, None);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "only" }]));
        p.handle(&json!({ "do": "move_lines", "page": page, "to": other, "blocks": [b] })).unwrap();
        assert_eq!((words(&mut p, &page), words(&mut p, &other)), (vec!["".to_string()], vec!["only".to_string(), String::new()]));
        p.handle(&json!({ "do": "undo", "page": page })).unwrap();
        assert_eq!((words(&mut p, &page), words(&mut p, &other)), (vec!["only".to_string()], vec!["only".to_string(), String::new()]));
    }

    #[test]
    fn what_cannot_go_changes_nothing() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        let sub = add(&mut p, Some(&page));
        let deep = add(&mut p, Some(&sub));
        let db = p.handle(&json!({ "do": "add_page", "section": "private", "kind": "database" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "stays" }]));
        let line = format!("page:{sub}");
        for (to, blocks) in [(&page, json!([b])), (&db, json!([b])), (&sub, json!([b, line])), (&deep, json!([b, line])), (&sub, json!([])), (&sub, json!([b, "7@7"]))] {
            assert!(p.handle(&json!({ "do": "move_lines", "page": page, "to": to, "blocks": blocks })).is_err(), "{to} {blocks}");
        }
        assert!(p.handle(&json!({ "do": "move_lines", "page": page, "to": "0".repeat(32), "blocks": [b] })).is_err());
        assert_eq!(words(&mut p, &page)[0], "stays");
        assert_eq!(words(&mut p, &sub).iter().filter(|w| *w == "stays").count(), 0);
    }
}
