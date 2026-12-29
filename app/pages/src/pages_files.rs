// Files put into a page from a device (docs/design/pages.md, Files of a page):
// each is an object of the page's own, whole, and a block of the kind `file`
// names it. A block that goes, or a page in Deleted, takes no file with it
use super::*;

/// Where a page keeps a file put into it: under a random part of its own, so
/// two of one name never meet
pub fn file_path(page: &str, name: &str) -> Result<String, String> {
    let mut id = [0u8; 8];
    getrandom::getrandom(&mut id).map_err(err)?;
    let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{ROOT}{page}/f/{id}/{name}"))
}

/// The page and the random part of a file put into a page, or None for any other name
pub fn file_parts(path: &str) -> Option<(&str, &str)> {
    let (page, rest) = path.strip_prefix(ROOT)?.split_once("/f/")?;
    let (id, name) = rest.split_once('/')?;
    let one = !name.is_empty() && !name.contains('/');
    (one && unhex(page).is_some() && id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then_some((page, id))
}

/// Whether a path is a page's copy of one of a person's own emoji: `<its id>.png`
pub(super) fn a_picture(path: &str) -> bool {
    file_parts(path).is_some() && file_name(path).strip_suffix(".png").is_some_and(commonty_app_core::emoji::an_id)
}

/// A file's own name
pub fn file_name(path: &str) -> &str { path.rsplit('/').next().unwrap_or(path) }

fn named_in(d: &Doc) -> impl Iterator<Item = String> {
    let lines: Vec<String> = d.blocks().iter().filter_map(|b| b.props.get("name")?.as_str().filter(|n| file_parts(n).is_some()).map(String::from)).collect();
    lines.into_iter().chain(kinds::files(d))
}

impl Pages {
    /// The files put into a page, as its blocks and a table's cells name them
    pub fn files_of(&mut self, page: &str) -> Result<Vec<String>, String> {
        let d = self.page_doc(page)?;
        Ok(named_in(d).collect())
    }

    /// The files these documents name, in their lines, their tables and as a page's sign
    pub(crate) fn files_in<'a>(&self, docs: impl Iterator<Item = &'a DocId>) -> Vec<String> {
        let signs = self.all_nodes();
        docs.filter_map(|id| Some((id, self.pages.get(id)?))).flat_map(|(id, d)| {
            let sign = signs.iter().find(|(_, n, _)| unhex(&n.page).as_ref() == Some(id)).map(|(_, n, _)| [n.own.clone(), look::file(&n.look).unwrap_or_default()]);
            named_in(d).chain(sign.into_iter().flatten().filter(|s| file_parts(s).is_some())).collect::<Vec<_>>()
        }).collect()
    }
    pub(crate) fn files_all(&self) -> Vec<String> { self.files_in(self.pages.keys()) }

    /// `page_loose` (attach.rs)
    pub(crate) fn loose(&mut self, page: &str) -> Result<Vec<Value>, String> {
        let mut all = vec![self.find(page).ok_or("no such page")?.1];
        let mut i = 0;
        while i < all.len() { let more = all[i].children.clone(); all.extend(more); i += 1; }
        Ok(all.iter().filter_map(|n| Some((n, self.pages.get(&unhex(&n.page)?)?))).flat_map(|(n, d)| d.blocks().into_iter().filter_map(|b| {
            let own = |k: &str| b.props.get(k).and_then(|v| v.as_str()).map(String::from);
            let name = own("name").filter(|x| !x.is_empty());
            if name.as_deref().is_some_and(|x| file_parts(x).is_some()) { return None; }
            let (kind, of) = if b.kind == "photo" { ("photo", own("photo")?) } else if b.kind == "file" && own("namespace").is_none() { ("file", name?) } else { return None };
            Some(json!({ "page": n.page, "block": b.id, kind: of }))
        }).collect::<Vec<_>>()).collect())
    }

    /// The pages kept as `id`: a page and all inside it, or every one of the
    /// person's own. None: no such page, or it is deleted
    pub(crate) fn kept_pages(&self, id: &str) -> Option<Vec<PageNode>> {
        fn walk(n: &PageNode, out: &mut Vec<PageNode>) {
            out.push(PageNode { children: vec![], ..n.clone() });
            n.children.iter().for_each(|c| walk(c, out));
        }
        let mut out = vec![];
        if id == "all" {
            out.extend(self.all_nodes().into_iter().filter(|(s, ..)| s == PRIVATE).map(|(_, n, _)| PageNode { children: vec![], ..n }));
        } else {
            walk(&self.find(id).filter(|(s, _)| s == PRIVATE)?.1, &mut out);
        }
        Some(out)
    }

    /// Every file a page shows: those its lines and a table's cells name, its pictures of
    /// the person's own emoji, its icon and its cover
    pub(crate) fn all_files_of(&self, n: &PageNode) -> Vec<String> {
        let signs = [n.icon.clone(), n.own.clone(), look::file(&n.look).unwrap_or_default()];
        let mut out: Vec<String> = signs.into_iter().filter(|f| file_parts(f).is_some()).collect();
        if let Some(d) = unhex(&n.page).and_then(|id| self.pages.get(&id)) {
            out.extend(named_in(d));
            out.extend(own::pictures(d).into_iter().map(|p| p.1));
        }
        out
    }

    /// Whether a file may be put into this page now
    pub fn takes_files(&mut self, page: &str) -> Result<(), String> {
        if self.behind() { return Err(self.why_behind()); }
        self.page_doc(page).map(|_| ())
    }
}
