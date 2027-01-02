// The pages inside a page (docs/design/pages.md, Pages inside a page): each
// has a line in it, which is a block of the kind `page` that says where the
// page stands. The sidebar alone says which pages are inside: a line for one
// that is not (deleted, or moved) is not shown, and stands there again when it
// comes back; one without a line stands at the end. So no line that goes, on
// this device or another, takes a page with it
use super::*;

pub(super) const LINE: &str = "page";
pub(super) const ID: &str = "page:";
/// What undo knows the deletion of an inner page by its line as
pub(super) const GONE: &str = "gone:";

pub(super) fn target(b: &Block) -> Option<&str> {
    if b.kind == LINE { b.props.get(LINE)?.as_str() } else { None }
}

fn line_json(n: &PageNode) -> Value {
    json!({ "id": format!("{ID}{}", n.page), "type": LINE, "page": n.page, "kind": n.kind, "title": n.title, "icon": n.icon, "own": own_icon(&n.own), "text": "" })
}

fn write_line(d: &mut Doc, at: usize, sub: &str) -> Result<String, String> {
    let b = d.add_block(None, at, LINE).map_err(err)?;
    d.set_block_prop(&b, LINE, &json!(sub)).map_err(err)?;
    Ok(b)
}

impl Pages {
    /// The page's blocks as they are shown: each page inside it once, at its
    /// first line. An app from before lines draws one as an empty line of text:
    /// what was typed there stands under it, as text
    pub(super) fn shown(&mut self, page: &str) -> Result<Vec<Value>, String> {
        let (_, node) = self.find(page).ok_or("no such page")?;
        let place: HashMap<&str, usize> = node.children.iter().enumerate().map(|(i, n)| (n.page.as_str(), i)).collect();
        let mut stands = vec![false; node.children.len()];
        let mut out = vec![];
        for b in self.page_doc(page)?.blocks() {
            if b.kind != LINE { out.push(block_json(&b)); continue; }
            if let Some(&i) = target(&b).and_then(|p| place.get(p)) {
                if !std::mem::replace(&mut stands[i], true) {
                    let mut v = line_json(&node.children[i]);
                    if let Some(d) = depth(&b) { v["depth"] = json!(d); }
                    if let Some(n) = column(&b) { v["column"] = json!(n); }
                    if b.props.get("inline") == Some(&json!(true)) && node.children[i].kind == "database" { v["inline"] = json!(true); }
                    out.push(v);
                }
            }
            if !b.text.is_empty() {
                let mut v = block_json(&b);
                v["type"] = json!("text");
                out.push(v);
            }
        }
        out.extend(node.children.iter().zip(stands).filter(|(_, s)| !s).map(|(n, _)| line_json(n)));
        own::found(self.page_doc(page)?, &mut out);
        self.name_links(&mut out);
        Ok(out)
    }

    /// A page's blocks as they were, with what the pages in them are called now
    pub(super) fn named(&self, blocks: &[Block]) -> Vec<Value> {
        let mut names: HashMap<String, PageNode> = HashMap::new();
        if blocks.iter().any(|b| b.kind == LINE) { names.extend(self.all_nodes().into_iter().map(|(_, n, _)| (n.page.clone(), n))); }
        let mut out: Vec<Value> = blocks.iter().map(|b| {
            let mut v = block_json(b);
            if let Some(p) = target(b) {
                v[LINE] = json!(p);
                if let Some(n) = names.get(p) {
                    v["title"] = json!(n.title);
                    v["icon"] = json!(n.icon);
                    if let Some(o) = own_icon(&n.own) { v["own"] = json!(o); }
                    if n.kind == "database" && b.props.get("inline") == Some(&json!(true)) { v["inline"] = json!(true); }
                }
            }
            v
        }).collect();
        self.name_links(&mut out);
        out
    }

    /// The page a line stands for, by the line's id
    pub(super) fn line_of(block: &str) -> Option<&str> { block.strip_prefix(ID) }

    /// The document's own block for one the window names. A line that is only
    /// shown is written, with those shown before it
    pub(super) fn block(&mut self, page: &str, id: DocId, block: &str) -> Result<String, String> {
        let Some(sub) = Self::line_of(block) else {
            let b = self.real(id, block);
            let d = self.page_doc(page)?;
            let at = d.blocks().iter().position(|x| x.id == b && x.kind == LINE);
            if let Some(i) = at { free(d, i)?; }
            return Ok(b);
        };
        let (_, node) = self.find(page).ok_or("no such page")?;
        let end = node.children.iter().position(|n| n.page == sub).ok_or("no such block")?;
        let d = self.page_doc(page)?;
        let blocks = d.blocks();
        if let Some(i) = blocks.iter().position(|b| target(b) == Some(sub)) {
            return if blocks[i].text.is_empty() { Ok(blocks[i].id.clone()) } else { free(d, i) };
        }
        let has: std::collections::HashSet<&str> = blocks.iter().filter_map(target).collect();
        let mut last = String::new();
        for n in node.children[..=end].iter().filter(|n| !has.contains(n.page.as_str())) { last = write_line(d, usize::MAX, &n.page)?; }
        Ok(last)
    }

    /// A block, or a page's line, right behind another, or first in the page
    pub(super) fn move_block(&mut self, page: &str, id: DocId, block: &str, after: Option<&str>) -> Result<(), String> {
        if after == Some(block) { return Ok(()); }
        let b = self.block(page, id, block)?;
        let after = after.map(|a| self.block(page, id, a)).transpose()?;
        let d = self.page_doc(page)?;
        // written on two devices at once: the one that moves stays
        if let Some(sub) = Self::line_of(block) {
            while let Some(i) = d.blocks().iter().position(|x| x.id != b && target(x) == Some(sub)) {
                let x = &d.blocks()[i];
                if x.text.is_empty() { d.delete_block(&x.id) } else { d.set_block_type(&x.id, "text") }.map_err(err)?;
            }
        }
        let blocks = d.blocks();
        let place = |id: &str| blocks.iter().position(|x| x.id == id).ok_or("no such block");
        let from = place(&b)?;
        let to = match &after { Some(a) => { let i = place(a)?; if from < i { i } else { i + 1 } } None => 0 };
        if to != from { d.move_block(&b, None, to).map_err(err)?; }
        Ok(())
    }

    /// A page's line right behind another's
    pub(super) fn move_line_behind(&mut self, page: &str, id: DocId, sub: &str, other: &str) -> Result<(), String> {
        self.move_block(page, id, &format!("{ID}{sub}"), Some(&format!("{ID}{other}")))
    }

    /// The page goes to Deleted. Its line stays unseen, for when it is put back
    pub(super) fn delete_line(&mut self, page: &str, sub: &str) -> Result<(), String> {
        let (_, node) = self.find(page).ok_or("no such page")?;
        // gone, or moved elsewhere, since the window drew it
        if !node.children.iter().any(|n| n.page == sub) { return Ok(()); }
        self.delete_page(sub)?;
        self.page_doc(page)?.track_other(&format!("{GONE}{sub}"), "", "gone");
        Ok(())
    }
}

// A line with words in it becomes two blocks: the line, and the words as text
fn free(d: &mut Doc, i: usize) -> Result<String, String> {
    let b = d.blocks()[i].clone();
    let line = match target(&b) { Some(sub) => write_line(d, i, sub)?, None => String::new() };
    d.set_block_type(&b.id, "text").map_err(err)?;
    Ok(line)
}
