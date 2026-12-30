//! Every page in one file (docs/design/pages.md, Export): a zip with a folder for
//! each section, a file for each page, and beside it a folder with the pages inside
//! it and its pictures and files. A table is a CSV. What could not be read is named
//! and everything else is there
use crate::pages::{file_name, file_stem};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Seek, Write};
use zip::write::SimpleFileOptions;

/// What the file is called when nobody says otherwise
pub const NAME: &str = "Pages.zip";
// a page's own files, in the folder beside it
const FILES: &str = "files";
// bytes a zip says without its larger numbers
const SMALL: u64 = 0xffff_ffff;

/// An action on the pages, as the window asks
pub type Ask<'a> = &'a dyn Fn(&Value) -> Result<Value, String>;
/// A page's file, by its place, written there
pub type Read<'a> = &'a dyn Fn(&str, &mut dyn Write) -> Result<(), String>;

// a name nothing else in this folder has, whatever the case of its letters
fn alone(had: &mut HashSet<String>, name: &str) -> String {
    let (stem, ending) = match name.rfind('.') { Some(i) if i > 0 => name.split_at(i), _ => (name, "") };
    let mut n = 1;
    loop {
        let one = if n == 1 { name.to_string() } else { format!("{stem} {n}{ending}") };
        if had.insert(one.to_lowercase()) { return one; }
        n += 1;
    }
}

// from the file `at` to the file `to`, as an address
fn way(at: &str, to: &str) -> String {
    let (from, to): (Vec<&str>, Vec<&str>) = (at.split('/').collect(), to.split('/').collect());
    let same = from[..from.len() - 1].iter().zip(&to[..to.len() - 1]).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..".to_string(), from.len() - 1 - same);
    let encoded = |s: &&str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    up.chain(to[same..].iter().map(encoded)).collect::<Vec<_>>().join("/")
}

// `text` with an address where it says one by the mark: `to` knows which
fn addressed(text: &str, mark: &str, to: impl Fn(&str) -> Option<String>) -> String {
    let mut parts = text.split(mark);
    let mut out = parts.next().unwrap_or_default().to_string();
    for p in parts {
        let n = p.bytes().take_while(u8::is_ascii_alphanumeric).count();
        out.push_str(&to(&p[..n]).unwrap_or_else(|| "#".into()));
        out.push_str(&p[n..]);
    }
    out
}

/// All of them into `out`, as `format` (markdown or html): how many there are, what is
/// not in it, and how many photos of Photos stand in them, which stay there
pub fn write<W: Write + Seek>(ask: Ask, read: Read, format: &str, out: W) -> Result<Value, String> {
    let ending = match format { "markdown" => "md", "html" => "html", _ => return Err("all pages go out as markdown or html".into()) };
    let o = ask(&json!({ "do": "open" }))?;
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    // where each goes: every page's place is known before the first is written
    let mut names: HashMap<String, HashSet<String>> = HashMap::new();
    let mut at: HashMap<String, (String, String)> = HashMap::new(); // a page: its folder, its file
    let mut sections: HashMap<String, String> = HashMap::new();
    let tree: Vec<&Value> = o["tree"].as_array().into_iter().flatten().collect();
    let mut order: Vec<(&Value, bool)> = vec![];
    for n in &tree {
        let (id, section) = (s(n, "id"), s(n, "section"));
        if at.contains_key(&id) { continue; }
        let folder = match n["parent"].as_str().and_then(|p| at.get(p)) {
            Some((f, _)) => f.clone(),
            None => sections.entry(section.clone()).or_insert_with(|| {
                let title = match section.as_str() {
                    "private" => "Private".to_string(),
                    "shared" => "Shared".to_string(),
                    _ => o["spaces"].as_array().into_iter().flatten().find(|x| x["id"] == section.as_str()).map_or("Space".into(), |x| file_stem(&s(x, "title"))),
                };
                alone(names.entry(String::new()).or_default(), &title)
            }).clone(),
        };
        let table = n["kind"] == "database";
        let stem = alone(names.entry(folder.clone()).or_insert_with(|| HashSet::from([FILES.to_string()])), &file_stem(&s(n, "title")));
        let to = format!("{folder}/{stem}");
        at.insert(id, (to.clone(), format!("{to}.{}", if table && ending == "md" { "csv" } else { ending })));
        order.push((n, table));
    }
    let mut mark = [0u8; 16];
    getrandom::getrandom(&mut mark).map_err(|e| e.to_string())?;
    let mark = hex::encode(mark);

    let mut zip = zip::ZipWriter::new(out);
    let words = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let say = |e: zip::result::ZipError| e.to_string();
    let (mut pages, mut photos, mut left) = (0, 0, vec![]);
    for (n, table) in order {
        let id = s(n, "id");
        let (folder, file) = &at[&id];
        let title = Some(s(n, "title")).filter(|t| !t.is_empty()).unwrap_or("Untitled".into());
        let mut files: Vec<String> = vec![];
        let mut made: Vec<(String, String)> = vec![];
        if table {
            match ask(&json!({ "do": "export", "page": id, "format": "csv" })) {
                Ok(r) => made.push((format!("{folder}.csv"), s(&r, "text"))),
                // (locked meanwhile: nothing more can be read)
                Err(e) if e == "locked" => return Err(e),
                Err(_) => { left.push(title); continue; }
            }
            files = ask(&json!({ "do": "files", "page": id })).ok().and_then(|r| r["files"].as_array().map(|l| l.iter().map(|f| s(f, "name")).collect())).unwrap_or_default();
        }
        if !table || ending == "html" {
            match ask(&json!({ "do": "export", "page": id, "format": format, "mark": mark })) {
                Ok(r) => {
                    for f in r["files"].as_array().into_iter().flatten().filter_map(Value::as_str) { files.push(f.to_string()); }
                    photos += r["photos"].as_u64().unwrap_or(0);
                    made.push((file.clone(), s(&r, "text")));
                }
                Err(e) if e == "locked" => return Err(e),
                Err(_) => { left.push(title); continue; }
            }
        }
        pages += 1;
        // each file's place, then the words that lead there
        let mut had = HashSet::new();
        let mut placed: HashMap<String, String> = HashMap::new();
        let mut each = vec![];
        for f in files {
            if placed.contains_key(&f) { continue; }
            let to = format!("{folder}/{FILES}/{}", alone(&mut had, &crate::attach::save_name(&f)));
            placed.insert(f.clone(), to.clone());
            each.push((f, to));
        }
        for (f, to) in &each {
            zip.start_file(to.as_str(), SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true)).map_err(say)?;
            if let Err(e) = read(f, &mut zip) {
                if e == "locked" { return Err(e); }
                zip.abort_file().map_err(say)?;
                left.push(format!("{} in {title}", file_name(f)));
                placed.remove(f);
            }
        }
        for (to, text) in made {
            let text = addressed(&text, &mark, |key| match key.split_at_checked(1)? {
                ("p", page) => at.get(page).map(|(_, x)| way(&to, x)),
                ("f", hexed) => placed.get(&String::from_utf8(hex::decode(hexed).ok()?).ok()?).map(|x| way(&to, x)),
                _ => None,
            });
            zip.start_file(to.as_str(), words.large_file(text.len() as u64 > SMALL)).map_err(say)?;
            zip.write_all(text.as_bytes()).map_err(|e| commonty_app_core::files::plain(&e))?;
        }
    }
    zip.finish().map_err(say)?;
    Ok(json!({ "pages": pages, "left": left, "photos": photos, "unread": o["behind"] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::Pages;
    use std::cell::RefCell;
    use std::io::Read as _;

    fn zipped(p: Pages, format: &str) -> (Value, std::collections::BTreeMap<String, String>) {
        let (p, mut out) = (RefCell::new(p), std::io::Cursor::new(vec![]));
        let r = write(&|a| if a["do"] == "files" { Ok(json!({ "files": [] })) } else { p.borrow_mut().handle(a) },
            &|f, to| if f.ends_with("gone.pdf") { to.write_all(b"half").unwrap(); Err("no box answered".into()) } else { to.write_all(f.as_bytes()).map_err(|e| e.to_string()) }, format, &mut out).unwrap();
        let mut z = zip::ZipArchive::new(out).unwrap();
        let all = (0..z.len()).map(|i| { let mut f = z.by_index(i).unwrap(); let mut t = String::new(); f.read_to_string(&mut t).unwrap(); (f.name().unwrap().to_string(), t) }).collect();
        (r, all)
    }

    fn some() -> Pages {
        let mut p = crate::pages::tests::pages();
        let add = |p: &mut Pages, title: &str, parent: Option<&str>, kind: &str| {
            let id = p.handle(&json!({ "do": "add_page", "parent": parent, "section": "private", "kind": kind })).unwrap()["id"].as_str().unwrap().to_string();
            p.handle(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
            id
        };
        let trip = add(&mut p, "Trip: Rome", None, "page");
        add(&mut p, "trip: Rome", None, "page");
        add(&mut p, "Where we stay", Some(&trip), "page");
        add(&mut p, "Costs", Some(&trip), "database");
        let edits: Vec<Value> = [("f", "beach.jpg"), ("g", "beach.jpg"), ("h", "gone.pdf"), ("i", "plan.pdf")].iter().enumerate().flat_map(|(i, (b, name))| {
            let place = crate::pages::file_path(&trip, name).unwrap();
            [json!({ "do": "add_block", "after": null, "new": format!("{b}{i}"), "type": "file" }), json!({ "do": "set_prop", "block": format!("{b}{i}"), "key": "name", "value": place })]
        }).collect();
        p.handle(&json!({ "do": "edit", "page": trip, "edits": edits })).unwrap();
        p
    }

    #[test]
    fn every_page_is_there_with_its_files_and_leads_to_the_others() {
        for (format, end) in [("markdown", "md"), ("html", "html")] {
            let (r, all) = zipped(some(), format);
            assert_eq!((r["pages"].as_u64(), &r["left"], r["photos"].as_u64()), (Some(4), &json!(["gone.pdf in Trip: Rome"]), Some(0)), "{all:?}");
            let at = "Private/Trip_ Rome";
            let mut want = vec![format!("{at}.{end}"), format!("Private/trip_ Rome 2.{end}"), format!("{at}/Where we stay.{end}"), format!("{at}/Costs.csv"),
                format!("{at}/files/beach 2.jpg"), format!("{at}/files/beach.jpg"), format!("{at}/files/plan.pdf")];
            if format == "html" { want.push(format!("{at}/Costs.html")); }
            want.sort();
            assert_eq!(all.keys().cloned().collect::<Vec<_>>(), want);
            let page = &all[&format!("{at}.{end}")];
            assert!(page.contains("Trip_%20Rome/files/beach.jpg") && page.contains("Trip_%20Rome/files/beach%202.jpg") && page.contains(&format!("Trip_%20Rome/Where%20we%20stay.{end}")) && page.contains(&format!("Trip_%20Rome/Costs.{}", if end == "md" { "csv" } else { end })) && page.contains("Trip_%20Rome/files/plan.pdf") && page.contains("gone.pdf"), "{page}");
            assert!(!page.contains(".commonty"), "no place of ours: {page}");
        }
    }

    #[test]
    fn a_name_stands_once_and_a_way_leads_there() {
        let mut had = HashSet::new();
        assert_eq!(["a.png", "A.png", "a.png", ".x", ".x"].map(|n| alone(&mut had, n)), ["a.png", "A 2.png", "a 3.png", ".x", ".x 2"]);
        assert_eq!(way("Private/A.md", "Private/A/files/b c.png"), "A/files/b%20c.png");
        assert_eq!(way("Private/A/B.md", "Shared/C.md"), "../../Shared/C.md");
        assert_eq!(addressed("x (MARKp1) y MARKz", "MARK", |k| (k == "p1").then(|| "there".into())), "x (there) y #");
    }
}
