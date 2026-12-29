// Copies: a page with every page and table in it, and a page made again as it
// was. Words go with their marks, blocks with all they carry
use super::*;

const PROPS: &[&str] = &["checked", "language", "name", "namespace", "photo", "size", "icon", "tone", "depth", "column", COLWIDTH, "inline", pictures::WIDTH, pictures::ALIGN, pictures::CAPTION, pictures::ALT, button::BUTTON, web::PREVIEW, shown::SHOWN, synced::SYNCED];

// Adds blocks at the end, the first in the place of `first`. `to`: the page a
// line stands for here, or None where there is none
pub(super) fn write(d: &mut Doc, blocks: &[Block], mut first: Option<String>, to: impl Fn(&str) -> Option<String>) -> Result<(), String> {
    for b in blocks {
        let sub = lines::target(b).and_then(&to);
        // a line without its page is only the words an older app put in it
        if b.kind == LINE && sub.is_none() && b.text.is_empty() { continue; }
        let table = table::is(b);
        let kind = if sub.is_some() { LINE } else if table { "text" } else { KINDS.iter().find(|k| **k == b.kind).copied().unwrap_or("text") };
        let id = match first.take() {
            Some(f) => { d.set_block_type(&f, kind).map_err(err)?; f }
            None => d.add_block(None, usize::MAX, kind).map_err(err)?,
        };
        // a link to a page that is copied with this one leads to its copy
        let mut text = words::part(&b.text, table::lead(b), usize::MAX);
        for s in text.iter_mut() {
            let Some(p) = s.marks.get(links::LINK).and_then(|v| v.as_str()).and_then(&to) else { continue };
            s.marks.insert(links::LINK.into(), json!(p));
            // (its lines have names of their own there)
            s.marks.remove(links::LINE);
        }
        words::put(d, &id, 0, &text)?;
        for k in PROPS { if let Some(v) = b.props.get(*k) { d.set_block_prop(&id, k, v).map_err(err)?; } }
        if table { table::make(d, &id, &table::json(b), &to)?; }
        if let Some(sub) = sub { d.set_block_prop(&id, LINE, &json!(sub)).map_err(err)?; }
    }
    Ok(())
}

fn database(from: &Doc, d: &mut Doc, to: &HashMap<String, String>) -> Result<(), String> {
    for (id, mut def) in from.schema() {
        if let Some(t) = def["target"].as_str().and_then(|t| to.get(t)) { def["target"] = json!(t); }
        d.set_schema(&id, &def).map_err(err)?;
    }
    for (id, def) in from.views() { d.set_view(&id, &def).map_err(err)?; }
    let rows = from.rows();
    for (i, row) in from.order().iter().enumerate() {
        d.add_row(row, i).map_err(err)?;
        for (prop, v) in rows.get(row).into_iter().flatten() { d.set_cell(row, prop, v).map_err(err)?; }
    }
    Ok(())
}

impl Pages {
    /// A copy of a page right behind it, with the pages and tables in it: lines
    /// and relations between them lead to the copies (a template is a page that
    /// is copied). Comments and history stay with the page. A file put into the
    /// page is not stored twice: the copy names the same one (pages_files.rs)
    pub(super) fn duplicate(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?;
        match a["row"].as_str() { Some(row) => self.duplicate_row(page, row), None => self.copy_of(page, None) }
    }

    /// A row again right behind it, with all its cells, and its page where it has one
    fn duplicate_row(&mut self, db: &str, row: &str) -> Result<Value, String> {
        let id = unhex(db).ok_or("not a page")?;
        let mut new = [0u8; 16];
        getrandom::getrandom(&mut new).map_err(err)?;
        let new = hex(&new);
        self.find(db).filter(|(_, n)| n.kind == "database").ok_or("not a database")?;
        let d = self.page_doc(db)?;
        let order = d.order();
        if !order.iter().any(|r| r == row) { return Err("no such row".into()); }
        if order.len() >= db::MAX_ROWS { return Err("that database is full".into()); }
        let cells = d.rows().remove(row).unwrap_or_default();
        let linking = d.schema();
        // its page first: a row is never without the words of the one it is a copy of
        let page = rows::page_of(db, row);
        if self.find(&page).is_some() { self.copy_of(&page, Some(&rows::page_of(db, &new)))?; }
        let d = self.page_doc(db)?;
        d.add_row(&new, usize::MAX).map_err(err)?;
        for (prop, v) in cells.iter().filter(|(p, _)| linking.get(*p).is_none_or(|s| s["as"] != kinds::ID)) { d.set_cell(&new, prop, v).map_err(err)?; }
        kinds::number(d)?;
        d.place_row(&new, Some(row)).map_err(err)?;
        // the rows it links know the copy too
        for (col, def) in linking.iter().filter(|(_, d)| d["type"] == "relation") {
            if let Some(mut t) = self.there(db, col, def)? {
                let l = t.of(row, cells.get(col));
                self.page_doc(db)?.set_cell(&new, col, &both::cell(&l)).map_err(err)?;
                self.link_rows(&mut t, &new, &l)?;
            }
        }
        self.touched.push(id);
        Ok(json!({ "id": new }))
    }

    // `row`: the page is a row's, and its copy is the page of this name
    pub(super) fn copy_of(&mut self, page: &str, row: Option<&str>) -> Result<Value, String> { self.copy_to(page, row, None) }
    /// An empty page that is there becomes the copy: its title and icon stay where it has them
    pub(super) fn copy_into(&mut self, page: &str, into: &str) -> Result<Value, String> { self.copy_to(page, None, Some(into)) }

    fn copy_to(&mut self, page: &str, row: Option<&str>, into: Option<&str>) -> Result<Value, String> {
        let (section, node, parent) = self.all_nodes().into_iter().find(|(_, n, _)| n.page == page).ok_or("no such page")?;
        let over = parent.as_ref().and_then(|p| self.find(p)).map(|(_, n)| n);
        let beside = match &over { Some(n) => n.children.clone(), None => self.sidebar(&section)?.pages() };
        let at = beside.iter().position(|n| n.page == page).map_or(usize::MAX, |i| i + 1);
        // parents before what is in them: the page, and the place of its copy's parent
        let mut all: Vec<(&PageNode, Option<usize>)> = vec![(&node, None)];
        let mut i = 0;
        while i < all.len() { let n = all[i].0; all.extend(n.children.iter().map(|c| (c, Some(i)))); i += 1; }
        let mut to: HashMap<String, String> = HashMap::new();
        let mut ids: Vec<DocId> = vec![];
        for (n, up) in &all {
            let mut id = [0u8; 16];
            getrandom::getrandom(&mut id).map_err(err)?;
            if let (None, Some(r)) = (up, into.or(row)) { id = unhex(r).ok_or("not a page")?; }
            // a row's page is the page of the copy's row
            if let (rows::ROW, Some(db)) = (n.kind.as_str(), up.map(|i| &all[i].0.page)) {
                let row = self.page_doc(db)?.order().into_iter().find(|r| rows::page_of(db, r) == n.page);
                if let Some(new) = row.and_then(|r| unhex(&rows::page_of(&to[db], &r))) { id = new; }
            }
            to.insert(n.page.clone(), hex(&id));
            ids.push(id);
        }
        // the copies are whole before the sidebar names them
        let mut docs = vec![];
        for ((n, _), id) in all.iter().zip(&ids).skip(usize::from(into.is_some())) {
            let mut d = Doc::new(*id, &self.device).map_err(err)?;
            let from = self.page_doc(&n.page)?;
            if n.kind == "database" { database(from, &mut d, &to)?; } else { write(&mut d, &from.blocks(), None, |p| to.get(p).cloned())?; }
            own::with(from, &mut d)?;
            if n.kind != "database" && d.blocks().is_empty() { d.add_block(None, 0, "text").map_err(err)?; }
            docs.push((*id, d));
        }
        if let Some(p) = into {
            let from = self.page_doc(page)?;
            let (lines, own) = (from.blocks(), own::pictures(from));
            let d = self.page_doc(p)?;
            let mut had = d.blocks().into_iter().map(|b| b.id);
            let first = had.next();
            for b in had { d.delete_block(&b).map_err(err)?; }
            write(d, &lines, first, |p| to.get(p).cloned())?;
            own::lend(&own, d)?;
        }
        let there = into.and_then(|p| self.find(p)).map(|(_, n)| n);
        let sb = self.sidebar(&section)?;
        let mut made: Vec<String> = vec![];
        for ((n, up), id) in all.iter().zip(&ids) {
            if let (None, Some(t)) = (up, &there) {
                if t.title.trim().is_empty() { sb.set_page(&t.id, "title", &n.title).map_err(err)?; }
                if t.icon.is_empty() && t.own.is_empty() { for (k, v) in [("icon", &n.icon), ("own", &n.own)] { if !v.is_empty() { sb.set_page(&t.id, k, v).map_err(err)?; } } }
                for (k, v) in n.look.iter().filter(|(k, _)| *k != "lock" && !t.look.contains_key(*k)) { sb.set_page(&t.id, k, v).map_err(err)?; }
                made.push(t.id.clone());
                continue;
            }
            let (under, place, title) = match up {
                Some(i) => (Some(made[*i].clone()), usize::MAX, n.title.clone()),
                None if row.is_some() => (over.as_ref().map(|o| o.id.clone()), usize::MAX, n.title.clone()),
                None => (over.as_ref().map(|o| o.id.clone()), at, format!("{} (copy)", n.title).trim().to_string()),
            };
            let new = sb.add_page(under.as_deref(), place, &hex(id), &title, if up.is_none() && row.is_some() { rows::ROW } else { &n.kind }).map_err(err)?;
            if !n.icon.is_empty() { sb.set_page(&new, "icon", &n.icon).map_err(err)?; }
            if !n.own.is_empty() { sb.set_page(&new, "own", &n.own).map_err(err)?; }
            // (a copy is to be written in)
            for (k, v) in n.look.iter().filter(|(k, _)| *k != "lock") { sb.set_page(&new, k, v).map_err(err)?; }
            // (a row made of a template is none)
            if row.is_none() || up.is_some() { for (k, v) in n.form.iter().filter(|(_, v)| up.is_some() || *v != form::OWN) { sb.set_page(&new, k, v).map_err(err)?; } }
            made.push(new);
        }
        let sid = sb.id();
        self.pages.extend(docs);
        self.touched.extend(ids);
        self.touched.push(sid);
        let copy = to[page].clone();
        // its line stands behind the page's own
        if let Some(p) = parent.filter(|_| into.is_none() && over.is_some_and(|o| o.kind != "database")) {
            let pid = unhex(&p).ok_or("not a page")?;
            self.part(&pid)?;
            self.move_line_behind(&p, pid, &copy, page)?;
            self.touched.push(pid);
        }
        Ok(json!({ "id": copy }))
    }
}
