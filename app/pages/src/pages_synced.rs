// Synced blocks (docs/design/pages.md): lines that stand in several places and are the
// same in all of them. The line they are made at has the property `synced` with nothing in
// it, and the lines stand deeper below it, as in a toggle; each other place is a line whose
// `synced` names that page and line. A version without it shows an empty line in either
// place and keeps the property; words typed into the line there make it a line again
use super::*;

pub(super) const SYNCED: &str = "synced";

/// "", or a page and a line of it
pub(super) fn may(v: &str) -> bool { v.is_empty() || parts(v).is_some() }
fn parts(v: &str) -> Option<(&str, &str)> {
    let (page, block) = v.split_once('/')?;
    let name = |b: u8| b.is_ascii_alphanumeric() || b == b'@' || b == b'-';
    (unhex(page).is_some() && (1..=64).contains(&block.len()) && block.bytes().all(name)).then_some((page, block))
}

/// What it says, if the line is one
pub(super) fn of(b: &Block) -> Option<&str> {
    if b.kind != "text" || table::is(b) || button::of(b).is_some() || b.text.iter().any(|s| !s.text.is_empty()) { return None; }
    b.props.get(SYNCED)?.as_str().filter(|v| may(v))
}

// how deep each line stands: at most one deeper than the one above it (nest.js)
fn depths(blocks: &[Block]) -> Vec<u64> {
    let mut last = None;
    blocks.iter().map(|b| { let d = depth(b).unwrap_or(0).min(last.map_or(0, |l: u64| l + 1)); last = Some(d); d }).collect()
}
// the lines that stand in line `i`, up to this one
fn end(blocks: &[Block], i: usize) -> usize {
    let d = depths(blocks);
    (i + 1..blocks.len()).find(|j| d[*j] <= d[i]).unwrap_or(blocks.len())
}

impl Pages {
    /// What a line made synced is to say: the line named as the document names it
    pub(super) fn synced_as(&mut self, page: &str, v: &Value) -> Result<Value, String> {
        let Some(v) = v.as_str().filter(|v| !v.is_empty()) else { return Ok(v.clone()) };
        let (from, block) = parts(v).ok_or("not a synced block")?;
        let (Some((there, _)), Some((here, _))) = (self.find(from), self.find(page)) else { return Err("no such page".into()) };
        // who has this page has that one too
        if there != here { return Err("A synced block stays in the space it was made in".into()); }
        let real = self.real(unhex(from).ok_or("not a page")?, block);
        if !self.page_doc(from)?.blocks().iter().any(|b| b.id == real && of(b) == Some("")) { return Err("That synced block is gone".into()); }
        Ok(json!(format!("{from}/{real}")))
    }

    /// For the window: where the lines are, by the name it knows that line by, or that they are gone
    pub(super) fn synced_shown(&mut self, b: &mut Value) {
        let Some((page, block)) = b[SYNCED].as_str().and_then(parts).map(|(p, l)| (p.to_string(), l.to_string())) else { return };
        let there = self.find(&page).is_some() && self.page_doc(&page).is_ok_and(|d| d.blocks().iter().any(|x| x.id == block && of(x) == Some("")));
        if !there { b[SYNCED] = json!("gone"); return; }
        let id = unhex(&page);
        if let Some(((_, k), _)) = self.alias.iter().find(|((p, _), v)| Some(*p) == id && **v == block) { b[SYNCED] = json!(format!("{page}/{k}")); }
    }

    /// The lines of a page to be read elsewhere (an export): in the place of each line that
    /// names others stand those, once each
    pub(super) fn synced_whole(&mut self, blocks: Vec<Value>, within: &mut Vec<String>) -> Result<Vec<Value>, String> {
        let mut out = vec![];
        for b in blocks {
            let Some(v) = b[SYNCED].as_str().map(str::to_string) else { out.push(b); continue };
            let deep = b["depth"].as_u64().unwrap_or(0);
            let Some((page, line)) = parts(&v) else {
                // (the line the others stand in says nothing itself)
                continue;
            };
            let real = self.real(unhex(page).ok_or("not a page")?, line);
            let name = format!("{page}/{real}");
            if within.contains(&name) || within.len() > 8 || self.find(page).is_none() { continue; }
            let all = self.shown(page)?;
            let Some(i) = all.iter().position(|x| x["id"] == real) else { continue };
            let level = crate::pages_md::outline(&all).into_iter().map(|(d, _)| d as u64).collect::<Vec<_>>();
            let to = (i + 1..all.len()).find(|j| level[*j] <= level[i]).unwrap_or(all.len());
            let mut inner = vec![];
            for (x, d) in all[i + 1..to].iter().zip(&level[i + 1..to]) {
                let mut x = x.clone();
                x["depth"] = json!((d - level[i] - 1 + deep).min(DEEPEST));
                inner.push(x);
            }
            within.push(name);
            out.extend(self.synced_whole(inner, within)?);
            within.pop();
        }
        Ok(out)
    }

    /// Lines of their own again. At a line that names others, those are written there; at
    /// the line they are made at, first in every place that names it
    pub(super) fn unsync(&mut self, a: &Value) -> Result<Value, String> {
        let (page, block) = (a["page"].as_str().ok_or("no page")?.to_string(), a["block"].as_str().ok_or("no line")?);
        let id = unhex(&page).ok_or("not a page")?;
        self.find(&page).ok_or("no such page")?;
        let block = self.real(id, block);
        let blocks = self.page_doc(&page)?.blocks();
        let i = blocks.iter().position(|b| b.id == block).ok_or("no such block")?;
        if !of(&blocks[i]).ok_or("not a synced block")?.is_empty() { self.written_out(&page, &block)?; return Ok(json!({ "pages": [page] })); }
        let name = format!("{page}/{block}");
        let mut pages = vec![];
        for (p, kind) in self.every_page() {
            if kind == "database" || !unhex(&p).is_some_and(|id| self.pages.contains_key(&id)) || self.find(&p).is_none() { continue; }
            let named: Vec<String> = self.page_doc(&p)?.blocks().iter().filter(|b| of(b) == Some(name.as_str())).map(|b| b.id.clone()).collect();
            for b in &named { self.written_out(&p, b)?; }
            if !named.is_empty() { pages.push(p); }
        }
        let (did, r) = self.tracked(&page, |p| -> Result<(), String> {
            let d = p.page_doc(&page)?;
            let blocks = d.blocks();
            let i = blocks.iter().position(|b| b.id == block).ok_or("no such block")?;
            let (level, to) = (depths(&blocks), end(&blocks, i));
            for j in i + 1..to { d.set_block_prop(&blocks[j].id, "depth", &json!(level[j] - 1)).map_err(err)?; }
            if to == i + 1 { d.set_block_prop(&block, SYNCED, &Value::Null) } else { d.delete_block(&block) }.map_err(err)
        })?;
        self.kept_step(&page, did)?;
        r?;
        if !pages.contains(&page) { pages.push(page); }
        Ok(json!({ "pages": pages }))
    }

    fn kept_step(&mut self, page: &str, did: Tracked) -> Result<(), String> {
        let step = STEP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.page_doc(page)?.keep_step(did, Some(step));
        self.touched.push(unhex(page).ok_or("not a page")?);
        Ok(())
    }

    // the lines a line names, written in its place
    fn written_out(&mut self, page: &str, block: &str) -> Result<(), String> {
        let blocks = self.page_doc(page)?.blocks();
        let i = blocks.iter().position(|b| b.id == block).ok_or("no such block")?;
        let (deep, column) = (depths(&blocks)[i], column(&blocks[i]));
        let from = of(&blocks[i]).and_then(parts).map(|(p, l)| (p.to_string(), l.to_string()));
        let (mut lines, mut lent) = (vec![], vec![]);
        if let Some((from, line)) = from.filter(|(p, _)| self.find(p).is_some()) {
            let d = self.page_doc(&from)?;
            lent = own::pictures(d);
            let all = d.blocks();
            if let Some(i) = all.iter().position(|b| b.id == line) {
                let level = depths(&all);
                for j in i + 1..end(&all, i) {
                    // (a page that stands among them stays where it is)
                    if lines::target(&all[j]).is_some() { continue; }
                    let mut b = all[j].clone();
                    b.props.insert("depth".into(), json!((level[j] - level[i] - 1 + deep).min(DEEPEST)));
                    b.props.remove("column");
                    b.props.remove(COLWIDTH);
                    if let Some(n) = column { b.props.insert("column".into(), json!(n)); }
                    lines.push(b);
                }
            }
        }
        let (did, r) = self.tracked(page, |p| -> Result<(), String> {
            let d = p.page_doc(page)?;
            if lines.is_empty() { return d.set_block_prop(block, SYNCED, &Value::Null).map_err(err); }
            for (n, b) in lines.iter().enumerate() {
                copy::write(d, std::slice::from_ref(b), None, |_| None)?;
                let now = d.blocks();
                let new = now.last().ok_or("no such block")?.id.clone();
                let at = now.iter().position(|x| x.id == block).ok_or("no such block")? + 1 + n;
                if at < now.len() - 1 { d.move_block(&new, None, at).map_err(err)?; }
            }
            d.delete_block(block).map_err(err)?;
            own::lend(&lent, d)
        })?;
        self.kept_step(page, did)?;
        r
    }

    /// Lines went to another page: the places that named one of them name it there.
    /// `went`: each line's name before and now
    pub(super) fn synced_moved(&mut self, page: &str, to: &str, went: &[(String, String)]) -> Result<(), String> {
        for (p, kind) in self.every_page() {
            if kind == "database" || !unhex(&p).is_some_and(|id| self.pages.contains_key(&id)) || self.find(&p).is_none() { continue; }
            let d = self.page_doc(&p)?;
            let mut any = false;
            for b in d.blocks() {
                let Some((_, new)) = of(&b).and_then(parts).filter(|(of, _)| *of == page).and_then(|(_, l)| went.iter().find(|(was, _)| was == l)) else { continue };
                d.set_block_prop(&b.id, SYNCED, &json!(format!("{to}/{new}"))).map_err(err)?;
                any = true;
            }
            if any { self.touched.push(unhex(&p).ok_or("not a page")?); }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{edit, first, mem, pages, public, World};

    fn read(p: &mut Pages, page: &str) -> Vec<Value> { p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].as_array().unwrap().clone() }
    fn says(p: &mut Pages, page: &str) -> Vec<(String, String, u64)> {
        read(p, page).iter().map(|b| (b["type"].as_str().unwrap().into(), b["text"].as_str().unwrap_or_default().into(), b["depth"].as_u64().unwrap_or(0))).collect()
    }
    // a page with a synced block of two lines, and another that shows it
    fn made(p: &mut Pages) -> (String, String) {
        let (page, b) = first(p);
        edit(p, &page, json!([{ "do": "set_prop", "block": b, "key": "synced", "value": "" },
            { "do": "add_block", "after": b, "new": "one", "type": "h2" }, { "do": "set_text", "block": "one", "text": "Hours" }, { "do": "set_prop", "block": "one", "key": "depth", "value": 1 },
            { "do": "add_block", "after": "one", "new": "two", "type": "todo" }, { "do": "set_text", "block": "two", "text": "Nine to five" }, { "do": "set_prop", "block": "two", "key": "depth", "value": 1 },
            { "do": "mark", "block": "two", "start": 0, "end": 4, "key": "bold" },
            { "do": "add_block", "after": "two", "new": "end", "type": "text" }, { "do": "set_text", "block": "end", "text": "after" }]));
        let (other, o) = first(p);
        edit(p, &other, json!([{ "do": "set_text", "block": o, "text": "top" }, { "do": "add_block", "after": o, "new": "s", "type": "text" }, { "do": "set_prop", "block": "s", "key": "synced", "value": format!("{page}/{b}") }]));
        (page, other)
    }
    fn line(t: &str, s: &str, d: u64) -> (String, String, u64) { (t.into(), s.into(), d) }

    #[test]
    fn a_line_names_the_lines_it_shows() {
        let mut p = pages();
        let (page, other) = made(&mut p);
        assert_eq!(says(&mut p, &page), [line("synced", "", 0), line("h2", "Hours", 1), line("todo", "Nine to five", 1), line("text", "after", 0)]);
        let b = read(&mut p, &other);
        assert_eq!((&b[1]["type"], b[1]["synced"].as_str().unwrap().split_once('/').unwrap().0), (&json!("synced"), page.as_str()));
        // in an export it is what it shows, and as it is now
        edit(&mut p, &page, json!([{ "do": "set_text", "block": "one", "text": "New hours" }]));
        let md = p.handle(&json!({ "do": "export", "page": other, "format": "markdown" })).unwrap()["text"].as_str().unwrap().to_string();
        assert!(md.contains("top") && md.contains("## New hours") && md.contains("- [ ] **Nine**") && !md.contains("after"), "{md}");
        // words typed into it, by an older app, make it a line
        edit(&mut p, &other, json!([{ "do": "set_text", "block": "s", "text": "x" }]));
        assert_eq!(says(&mut p, &other)[1], line("text", "x", 0));
    }

    #[test]
    fn lines_of_their_own_again() {
        let mut p = pages();
        let (page, other) = made(&mut p);
        // at the place that names them
        p.handle(&json!({ "do": "unsync", "page": other, "block": "s" })).unwrap();
        let theirs = [line("text", "top", 0), line("h2", "Hours", 0), line("todo", "Nine to five", 0)];
        assert_eq!(says(&mut p, &other), theirs);
        assert_eq!(read(&mut p, &other)[2]["spans"][0]["marks"], json!(["bold"]));
        edit(&mut p, &page, json!([{ "do": "set_text", "block": "one", "text": "Changed" }]));
        assert_eq!(says(&mut p, &other), theirs);
        p.handle(&json!({ "do": "undo", "page": other })).unwrap();
        assert_eq!(says(&mut p, &other), [line("text", "top", 0), line("synced", "", 0)]);
        // at the line they are made at: everywhere
        let b = read(&mut p, &page)[0]["id"].clone();
        let r = p.handle(&json!({ "do": "unsync", "page": page, "block": b })).unwrap();
        assert_eq!(r["pages"].as_array().unwrap().len(), 2);
        assert_eq!(says(&mut p, &other), [line("text", "top", 0), line("h2", "Changed", 0), line("todo", "Nine to five", 0)]);
        assert_eq!(says(&mut p, &page), [line("h2", "Changed", 0), line("todo", "Nine to five", 0), line("text", "after", 0)]);
        assert!(p.handle(&json!({ "do": "unsync", "page": page, "block": "end" })).is_err());
    }

    #[test]
    fn one_that_goes_to_another_page_is_found_there() {
        let mut p = pages();
        let (page, other) = made(&mut p);
        let (third, _) = first(&mut p);
        let b = read(&mut p, &page);
        p.handle(&json!({ "do": "move_lines", "page": page, "to": third, "blocks": [b[0]["id"], b[1]["id"], b[2]["id"]] })).unwrap();
        assert!(read(&mut p, &other)[1]["synced"].as_str().unwrap().starts_with(&third));
        // deleted, the place says so
        let b = read(&mut p, &third);
        let id = b.iter().find(|x| x["type"] == "synced").unwrap()["id"].clone();
        edit(&mut p, &third, json!([{ "do": "delete_block", "block": id }]));
        assert_eq!(read(&mut p, &other)[1]["synced"], "gone");
    }

    // one that shows itself, by way of another, ends; and what is no name of a line is refused
    #[test]
    fn it_ends_and_refuses() {
        let mut p = pages();
        let (page, other) = made(&mut p);
        let of = read(&mut p, &other)[1]["synced"].clone();
        edit(&mut p, &page, json!([{ "do": "add_block", "after": "two", "new": "in", "type": "text" }, { "do": "set_prop", "block": "in", "key": "depth", "value": 1 }, { "do": "set_prop", "block": "in", "key": "synced", "value": of }]));
        for x in [&page, &other] {
            let md = p.handle(&json!({ "do": "export", "page": x, "format": "markdown" })).unwrap()["text"].as_str().unwrap().to_string();
            assert!((1..=2).contains(&md.matches("Hours").count()), "{md}");
        }
        for bad in [json!("x"), json!(3), json!(format!("{page}/")), json!(format!("{page}/a/b")), json!(format!("{}/1@1", "0".repeat(32))), json!(format!("{page}/two"))] {
            assert!(p.handle(&json!({ "do": "edit", "page": other, "edits": [{ "do": "set_prop", "block": "s", "key": "synced", "value": bad }] })).is_err(), "{bad}");
        }
    }

    #[test]
    fn both_places_change_the_same_lines_on_two_devices() {
        let w = World::default();
        let links = vec![vec![public(1), public(2)]];
        let (mut ma, mut mb) = (mem(&w, 1, links.clone()), mem(&w, 2, links));
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (page, other) = made(&mut a);
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let l = read(&mut b, &page);
        edit(&mut b, &page, json!([{ "do": "set_prop", "block": l[2]["id"], "key": "checked", "value": true }]));
        edit(&mut a, &page, json!([{ "do": "set_text", "block": "two", "text": "Nine to six" }]));
        a.push(&mut ma).unwrap();
        b.push(&mut mb).unwrap();
        for (p, m) in [(&mut a, &ma), (&mut b, &mb)] {
            p.pull(m).unwrap();
            let l = read(p, &page);
            assert_eq!((&l[2]["text"], &l[2]["checked"]), (&json!("Nine to six"), &json!(true)));
            let named = read(p, &other)[1]["synced"].as_str().unwrap().split_once('/').unwrap().1.to_string();
            assert_eq!(l[0]["id"], json!(named));
        }
    }
}
