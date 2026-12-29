//! Notes on cells: one written, changed or taken off. Its words stand in the
//! sheet's `comments`; Excel shows them only where a box is drawn for them too,
//! in the sheet's `vmlDrawing`. No cell is written
use crate::book::{Book, Changed};
use crate::charts::{with_drawing, Files, HEAD};
use crate::formula::{letters, Area, COLUMNS, ROWS};
use crate::load::links;
use crate::package::Package;
use crate::save::{without, TYPES};
use crate::shift::HELD;
use crate::tabs::{rels_of, within};
use crate::tree::{changed, Do, Node};
use crate::xml::{cell_said, cell_text};
use crate::{Refused, DAMAGED};
use std::collections::BTreeMap;

const LOST: Refused = Refused("This note can't be changed safely here. Nothing was changed.");
const BUTTONS: Refused = Refused("This sheet has buttons that notes can't be written beside here. Open the file in Excel to do that.");
const LONGEST: usize = 32_767; // letters of a note, as Excel takes
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";
/// the names a box is written in
const NAMES: [(&str, &str); 3] = [("v", "urn:schemas-microsoft-com:vml"), ("o", "urn:schemas-microsoft-com:office:office"), ("x", "urn:schemas-microsoft-com:office:excel")];
/// how the words look, as Excel writes them
const LOOK: &str = "<sz val=\"9\"/><color indexed=\"81\"/><rFont val=\"Tahoma\"/><family val=\"2\"/>";
/// of a box: letters to a line, px of a line and of a row
const WIDE: usize = 26;
const LINE: usize = 15;
const ROW: usize = 20;

impl Book {
    /// These words as the note of a cell; none: no note. The page reads the file
    /// of `Changed` anew
    pub fn note(&mut self, sheet: usize, row: u32, column: u32, words: &str, now: f64) -> Result<Changed, Refused> {
        let s = self.sheets.get(sheet).ok_or(DAMAGED)?;
        let file = s.file.clone().ok_or(DAMAGED)?;
        if s.locked {
            return Err(Refused("The sheet is protected in Excel, so its notes can't be changed here."));
        }
        if row >= ROWS || column >= COLUMNS {
            return Err(DAMAGED);
        }
        // of cells made one, the first has it
        let (r, c) = s.merged.iter().find(|m| m.holds(row, column)).map_or((row, column), |m| (m.top, m.left));
        let words = words.replace("\r\n", "\n").replace('\r', "\n").trim_end().to_string();
        if words.encode_utf16().count() > LONGEST {
            return Err(Refused("A note can have 32,767 characters at most."));
        }
        let mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        let own = links(&mid.package, &file)?;
        let of = |kind: &str| own.iter().find(|(_, (k, n))| k == kind && mid.package.has(n)).map(|(id, (_, n))| (id.clone(), n.clone()));
        for (_, name) in own.values().filter(|(k, n)| k == "threadedComment" && mid.package.has(n)) {
            if said(&mid.package.text(name)?, "threadedComment")?.contains_key(&(r, c)) {
                return Err(Refused("This is a conversation written in Excel. It can only be changed there."));
            }
        }
        let had = of("comments");
        let mut wanted = had.as_ref().map(|(_, n)| said(&mid.package.text(n)?, "comment")).transpose()?.unwrap_or_default();
        if wanted.get(&(r, c)).map_or("", |w| w) == words {
            return Ok(self.told(&[]));
        }
        if words.is_empty() { drop(wanted.remove(&(r, c))) } else { drop(wanted.insert((r, c), words.clone())) }
        let strict = mid.package.text(&mid.main)?.contains(STRICT);
        let mut f = Files { p: &mid.package, out: BTreeMap::new(), fresh: BTreeMap::new() };
        list(&mut f, &file, had, (r, c), &words, wanted.is_empty(), strict)?;
        boxes(&mut f, &file, sheet, (r, c), &words, strict)?;
        let mut new = Book::open(f.p.grown(&f.out, &f.fresh)?).map_err(|_| LOST)?;
        let is = links(&new.package, &file)?.into_values().find(|(k, n)| k == "comments" && new.package.has(n)).map(|(_, n)| said(&new.package.text(&n)?, "comment")).transpose()?.unwrap_or_default();
        if !mid.has_the_cells_of(&new) || is != wanted {
            return Err(LOST);
        }
        self.carry(&mut new, Default::default(), &Some, now)?;
        let at = (sheet, r, c);
        self.became(new, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some(at)))
    }
}

/// The notes in a file of them, by their cells
fn said(xml: &str, one: &str) -> Result<BTreeMap<(u32, u32), String>, Refused> {
    let mut out = BTreeMap::new();
    walk(&Node::read(xml, "")?, &mut |n| {
        if n.tag.name == one {
            if let Some(a) = n.tag.attr("ref").and_then(|r| Area::read(&r)) {
                out.insert((a.top, a.left), words(n, xml)?);
            }
        }
        Ok(())
    })?;
    Ok(out)
}
fn walk(all: &[Node], look: &mut dyn FnMut(&Node) -> Result<(), Refused>) -> Result<(), Refused> {
    all.iter().try_for_each(|n| {
        look(n)?;
        walk(&n.kids, look)
    })
}
// what a note says: its runs, without what tells how a word is spoken
fn words(n: &Node, xml: &str) -> Result<String, Refused> {
    let Some(text) = n.kid("text") else { return Ok(String::new()) };
    if text.kids.is_empty() {
        return Ok(cell_said(text.words(xml)?));
    }
    let mut out = String::new();
    for k in &text.kids {
        match k.tag.name {
            "t" => out.push_str(&k.words(xml)?),
            "r" => out.push_str(&k.kid("t").map(|t| t.words(xml)).transpose()?.unwrap_or_default()),
            _ => {}
        }
    }
    Ok(cell_said(out).replace("\r\n", "\n"))
}

/// The file with the words
fn list(f: &mut Files, sheet: &str, had: Option<(String, String)>, (r, c): (u32, u32), words: &str, none: bool, strict: bool) -> Result<(), Refused> {
    let Some((id, name)) = had else {
        let name = f.free("xl/comments", "xml")?;
        f.put(&name, format!("{HEAD}<comments xmlns=\"{}\"><authors><author></author></authors><commentList>{}</commentList></comments>", if strict { STRICT } else { MAIN }, one("", (r, c), 0, words, None)));
        f.is_a(&name, "spreadsheetml.comments")?;
        f.related(sheet, "comments", &name, strict)?;
        return Ok(());
    };
    if none {
        return dropped(f, sheet, &id, &name);
    }
    let xml = f.p.text(&name)?;
    let all = Node::read(&xml, "")?;
    let top = all.iter().find(|n| n.tag.name == "comments").ok_or(DAMAGED)?;
    let p = top.tag.prefix;
    let is_it = |n: &Node| n.tag.name == "comment" && n.tag.attr("ref").and_then(|x| Area::read(&x)).is_some_and(|a| (a.top, a.left) == (r, c));
    let inner = |k: &str, skip: &dyn Fn(&Node) -> bool| top.kid(k).map_or(String::new(), |n| n.kids.iter().filter(|k| !skip(k)).map(|k| k.whole(&xml)).collect());
    let old = top.kid("commentList").and_then(|l| l.kids.iter().find(|n| is_it(n)));
    let mut authors = inner("authors", &|_| false);
    let mut comments = inner("commentList", &|n| old.is_some_and(|o| o.tag.from == n.tag.from));
    if !words.is_empty() {
        // whose it was it stays; a new one has no name, as nobody was asked for theirs
        let by = match old.and_then(|o| o.tag.num("authorId")) {
            Some(n) => n,
            None => {
                let names = top.kid("authors").map_or(&[][..], |a| &a.kids[..]);
                let bare = names.iter().position(|n| n.words(&xml).is_ok_and(|w| w.is_empty()));
                if bare.is_none() {
                    authors.push_str(&format!("<{p}author></{p}author>"));
                }
                bare.unwrap_or(names.len()) as u32
            }
        };
        // in the letters of its last words: the first are often the name of who wrote it
        let look = old.and_then(|o| o.kid("text")).and_then(|t| t.kids.iter().rev().find_map(|k| k.kid("rPr"))).map(|k| k.whole(&xml).to_string());
        comments.push_str(&one(p, (r, c), by, words, look));
    }
    let rest: String = top.kids.iter().filter(|k| !["authors", "commentList"].contains(&k.tag.name)).map(|k| k.whole(&xml)).collect();
    let end = top.tag.from + top.whole(&xml).len();
    f.put(&name, format!("{}{}<{p}authors>{authors}</{p}authors><{p}commentList>{comments}</{p}commentList>{rest}</{p}comments>{}", &xml[..top.tag.from], top.tag.with(&[], false), &xml[end..]));
    Ok(())
}
fn one(p: &str, (r, c): (u32, u32), by: u32, words: &str, look: Option<String>) -> String {
    let look = look.unwrap_or_else(|| format!("<rPr>{LOOK}</rPr>").replace("</", "\u{1}").replace('<', &format!("<{p}")).replace('\u{1}', &format!("</{p}")));
    format!("<{p}comment ref=\"{}{}\" authorId=\"{by}\"><{p}text><{p}r>{look}<{p}t xml:space=\"preserve\">{}</{p}t></{p}r></{p}text></{p}comment>", letters(c), r + 1, cell_text(words))
}

/// The box in which Excel shows it, or that box gone
fn boxes(f: &mut Files, sheet: &str, no: usize, (r, c): (u32, u32), words: &str, strict: bool) -> Result<(), Refused> {
    let xml = f.text(sheet)?.ok_or(DAMAGED)?;
    let all = Node::read(&xml, "sheetData")?;
    let id = all.iter().find(|n| n.tag.name == "worksheet").and_then(|n| n.kid("legacyDrawing")).and_then(|n| n.tag.attr("id")).map(String::from);
    let had = match id {
        Some(id) => Some(links(f.p, sheet)?.remove(&id).filter(|(_, n)| f.p.has(n)).map(|(_, n)| (id, n)).ok_or(LOST)?),
        None => None,
    };
    let Some((id, name)) = had else {
        if words.is_empty() {
            return Ok(());
        }
        let name = f.free("xl/drawings/vmlDrawing", "vml")?;
        let names: String = NAMES.iter().map(|(k, n)| format!(" xmlns:{k}=\"{n}\"")).collect();
        // (each sheet has a thousand numbers of its own for its boxes)
        let first = (no + 1) * 1024 + 1;
        f.put(&name, format!("<xml{names}><o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{}\"/></o:shapelayout>{SHAPE}{}</xml>", no + 1, shape((r, c), first, words)));
        let types = f.text(TYPES)?.ok_or(DAMAGED)?;
        let known = Node::read(&types, "")?.iter().flat_map(|t| &t.kids).any(|k| k.tag.name == "Default" && k.tag.attr("Extension").is_some_and(|e| e.eq_ignore_ascii_case("vml")));
        if !known {
            f.put(TYPES, within(&types, &|p| format!("<{p}Default Extension=\"vml\" ContentType=\"application/vnd.openxmlformats-officedocument.vmlDrawing\"/>"))?);
        }
        let id = f.related(sheet, "vmlDrawing", &name, strict)?;
        f.put(sheet, with_drawing(&xml, "legacyDrawing", &id, strict)?);
        return Ok(());
    };
    let xml = f.p.text(&name)?;
    // (Excel writes the words of a button as a web page has them, with ends left out)
    let all = Node::read(&xml, "").map_err(|_| BUTTONS)?;
    let (mut old, mut shapes, mut last, mut typed) = (None, 0, no as u32 * 1024 + 1024, false);
    walk(&all, &mut |n| {
        if n.tag.name == "shapetype" {
            typed |= n.tag.attr("id").as_deref() == Some("_x0000_t202");
        }
        if n.tag.name == "shape" {
            shapes += 1;
            last = last.max(n.tag.attr("id").and_then(|i| i.strip_prefix("_x0000_s").and_then(|n| n.parse().ok())).unwrap_or(0));
            if place(n, &xml)? == Some((r, c)) {
                old = Some(n.tag.from);
            }
        }
        Ok(())
    })?;
    match old {
        Some(_) if words.is_empty() && shapes == 1 => {
            dropped(f, sheet, &id, &name)?;
            let xml = f.text(sheet)?.ok_or(DAMAGED)?;
            f.put(sheet, changed(&xml, "sheetData", &mut |n| Ok(Do { gone: n.tag.name == "legacyDrawing", ..Do::default() }))?.ok_or(LOST)?);
        }
        Some(at) => {
            let new = changed(&xml, "", &mut |n| Ok(if n.tag.from != at { Do::default() } else if words.is_empty() { Do { gone: true, ..Do::default() } } else { Do { xml: taller(n.whole(&xml), words)?, ..Do::default() } }))?;
            if let Some(new) = new {
                f.put(&name, new);
            }
        }
        None if words.is_empty() => {}
        None => {
            let top = all.iter().find(|n| n.tag.name == "xml").ok_or(LOST)?;
            let lacks: String = NAMES.iter().filter(|(k, n)| top.tag.said(&format!("xmlns:{k}")) != Some(n)).map(|(k, n)| format!(" xmlns:{k}=\"{n}\"")).collect();
            let new = format!("{}{}", if typed { "" } else { SHAPE }, shape((r, c), last as usize + 1, words));
            let new = if lacks.is_empty() { new } else { new.replace("<v:shapetype ", &format!("<v:shapetype{lacks} ")).replace("<v:shape ", &format!("<v:shape{lacks} ")) };
            f.put(&name, within(&xml, &|_| new.clone())?);
        }
    }
    Ok(())
}
const SHAPE: &str = "<v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>";

/// The cell a box is the note of
fn place(n: &Node, xml: &str) -> Result<Option<(u32, u32)>, Refused> {
    let Some(data) = n.kid("ClientData").filter(|d| d.tag.attr("ObjectType").as_deref() == Some("Note")) else { return Ok(None) };
    let num = |k: &str| data.kid(k).map(|x| x.words(xml)).transpose().map(|w| w.and_then(|w| w.trim().parse::<u32>().ok()));
    Ok(num("Row")?.zip(num("Column")?))
}
// rows a box needs for its words, the rows as high as they usually are
fn rows(words: &str) -> u32 {
    let lines: usize = words.split('\n').map(|l| l.chars().count().div_ceil(WIDE).max(1)).sum();
    ((lines * LINE + 10).div_ceil(ROW)).clamp(4, 40) as u32
}
fn shape((r, c): (u32, u32), number: usize, words: &str) -> String {
    // beside its cell, a little higher; at the end of the sheet as near as there is room
    let (high, left) = (rows(words), (c + 1).min(COLUMNS - 3));
    let top = r.saturating_sub(1).min(ROWS - 1 - high);
    format!("<v:shape id=\"_x0000_s{number}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:60pt;margin-top:2pt;width:108pt;height:{}pt;z-index:1;visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\"><v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/><v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"></div></v:textbox><x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:Anchor>{left}, 15, {top}, 10, {}, 50, {}, 10</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{r}</x:Row><x:Column>{c}</x:Column></x:ClientData></v:shape>", high * 15, left + 2, top + high)
}
// a box that is too low for its new words, as high as they need; None where it is not
fn taller(whole: &str, words: &str) -> Result<Option<String>, Refused> {
    changed(whole, "", &mut |k| {
        if k.tag.name != "Anchor" {
            return Ok(Do::default());
        }
        let mut p: Vec<u32> = k.words(whole)?.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let needs = p.get(2).map_or(0, |top| (top + rows(words)).min(ROWS - 1));
        if p.len() != 8 || p[6] >= needs {
            return Ok(Do::default());
        }
        p[6] = needs;
        Ok(Do { words: Some(p.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")), ..Do::default() })
    })
}

/// What a sheet used is gone, with its file, unless something else uses that too
fn dropped(f: &mut Files, sheet: &str, id: &str, name: &str) -> Result<(), Refused> {
    let rels = rels_of(sheet);
    let text = f.text(&rels)?.ok_or(DAMAGED)?;
    f.put(&rels, without(&text, "Relationship", &|t| t.attr("Id").as_deref() == Some(id))?);
    let low = name.to_lowercase();
    let uses = |p: &Package, of: &str| Ok::<_, Refused>(links(p, of)?.values().filter(|(_, to)| to.to_lowercase() == low).count());
    let mut used = 0;
    for of in f.p.names().iter().filter(|n| !n.contains("/_rels/") && !n.starts_with("_rels/")) {
        used += uses(f.p, of)?;
    }
    if used > 1 {
        return Ok(());
    }
    let types = f.text(TYPES)?.ok_or(DAMAGED)?;
    f.put(TYPES, without(&types, "Override", &|t| t.attr("PartName").is_some_and(|n| n.trim_start_matches('/').to_lowercase() == low))?);
    for name in [name.to_string(), rels_of(name)] {
        if f.p.has(&name) {
            f.out.insert(name, None);
        }
    }
    Ok(())
}
