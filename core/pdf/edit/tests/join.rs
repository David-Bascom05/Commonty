//! Pages of other PDFs put after a file's own
mod support;
use commonty_pdf::{Cancel, Dict, Document, Goal, Name, Object};
use commonty_pdf_edit::{fields, fill, join, save, Arrangement, Placed, Refused};
use support::{objects, open, shown, stream, swap, table};

fn joined(a: &[u8], others: &[(&[u8], &[usize])]) -> Result<Document, Refused> {
    let docs: Vec<Document> = others.iter().map(|(b, _)| open(b.to_vec())).collect();
    let with: Vec<(&Document, Vec<usize>)> = docs.iter().zip(others).map(|(d, (_, p))| (d, p.to_vec())).collect();
    let new = join(&open(a.to_vec()), &with, &Cancel::new())?;
    // read by qpdf too, where it is there (GitHub's machine has it)
    if std::env::var_os("COMMONTY_PDF_TOOLS").is_some() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("j.pdf");
        std::fs::write(&at, new.data()).unwrap();
        let out = std::process::Command::new("qpdf").arg("--check").arg(&at).output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    Ok(open(new.data().to_vec()))
}
fn other(n: usize) -> Vec<(usize, String)> {
    let mut o = objects(n);
    for (_, b) in &mut o {
        *b = b.replace("(Page ", "(Leaf ");
    }
    o
}
fn words(d: &Document) -> String {
    shown(d).iter().map(|(t, turn)| if *turn == 0 { t.clone() } else { format!("{t} at {turn}") }).collect::<Vec<_>>().join(", ")
}
fn has(d: &Document, what: &str) -> bool {
    d.data().windows(what.len()).any(|w| w == what.as_bytes())
}

#[test]
fn pages_of_others_come_after_the_files_own() {
    for a in [table(&objects(4)), stream(&objects(4))] {
        for b in [table(&other(5)), stream(&other(5))] {
            let d = joined(&a, &[(&b, &[4, 1]), (&a, &[3])]).unwrap();
            assert_eq!(words(&d), "Page 1, Page 2, Page 3, Page 4 at 90, Leaf 5 at 90, Leaf 2, Page 4 at 90");
            // an update: the file's own bytes stay, and nothing of the pages left out comes along
            assert!(d.data().starts_with(&a) && !has(&d, "(Leaf 1)") && !has(&d, "(Leaf 3)"));
            assert_eq!(d.pages(&Cancel::new()).unwrap()[4].size(), (400.0, 301.0));
            // then arranged like any other
            let to = Arrangement::placed(7, [5, 0, 4].map(|page| Placed { page, quarters: 0 }).to_vec()).unwrap();
            let new = save(&d, &to, &Cancel::new()).unwrap();
            assert_eq!(words(&new), "Leaf 2, Page 1, Leaf 5 at 90");
            assert!(!has(&new, "(Page 2)") && !has(&new, "(Page 4)"));
        }
    }
}

#[test]
fn what_cannot_be_added_changes_nothing() {
    let (a, b) = (table(&objects(2)), table(&other(2)));
    for pages in [&[][..], &[2], &[0, 0]] {
        assert_eq!(joined(&a, &[(&b, pages)]).err(), Some(Refused::OtherFile));
    }
    // one whose cross-reference table leads nowhere is read by guessing: that is no ground to copy from
    let torn = swap(&b, "startxref", "startxxxx");
    assert!(matches!(joined(&a, &[(&torn, &[0])]), Err(Refused::Damaged(_))));
    let c = Cancel::new();
    let (x, y) = (open(a), open(b));
    c.stop();
    assert!(join(&x, &[(&y, vec![0])], &c).is_err());
}

// a page with a field "name" that says `v`, typed in a font called F1
fn form(what: fn(usize) -> Vec<(usize, String)>, v: &str, base: &str) -> Vec<u8> {
    let mut o = what(1);
    let n = o.len();
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{} 0 R] /DA (/F1 12 Tf 0 g) /DR << /Font << /F1 {} 0 R >> >> >> >>", n + 1, n + 2);
    o[5].1 = o[5].1.replace(" >>", &format!(" /Annots [{} 0 R] >>", n + 1));
    o.push((n + 1, format!("<< /Type /Annot /Subtype /Widget /F 4 /Rect [40 200 200 220] /FT /Tx /T (name) /V ({v}) >>")));
    o.push((n + 2, format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} >>")));
    table(&o)
}

#[test]
fn a_field_both_have_stays_two() {
    let c = Cancel::new();
    let (a, b) = (form(objects, "Ada", "Helvetica"), form(other, "Bo", "Courier"));
    let d = joined(&a, &[(&b, &[0]), (&b, &[0])]).unwrap();
    let all = |d: &Document| d.pages(&c).unwrap().iter().flat_map(|p| fields(d, p)).map(|f| (f.of, f.value)).collect::<Vec<_>>();
    let was = all(&d);
    assert_eq!(was.iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["Ada", "Bo", "Bo"]);
    let new = fill(&d, &[(was[1].0, "Cleo".into())], &c).unwrap();
    assert_eq!(all(&new).iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["Ada", "Cleo", "Bo"]);
    // typed in its own font, though the file has another of that name
    let get = |d: &Dict, k: &str| new.dict_get(d, k).unwrap().as_dict().unwrap().clone();
    let form = get(new.catalog().unwrap().as_dict().unwrap(), "AcroForm");
    let of = &new.resolve(&new.dict_get(&form, "Fields").unwrap().as_array().unwrap()[1]);
    let Object::String(look) = &*new.dict_get(of.as_dict().unwrap(), "DA").unwrap() else { panic!() };
    assert_eq!(look.bytes, b"/F1-1 12 Tf 0 g");
    let fonts = get(&get(&form, "DR"), "Font");
    for (name, base) in [("F1", "Helvetica"), ("F1-1", "Courier"), ("F1-2", "Courier")] {
        assert_eq!(get(&fonts, name)[&Name::new("BaseFont")], Object::Name(Name::new(base)));
    }
    // a PDF without a form gets theirs
    let d = joined(&table(&objects(1)), &[(&b, &[0])]).unwrap();
    assert_eq!(all(&d)[0].1, "Bo");
}

#[test]
fn a_hidden_layer_stays_hidden() {
    let layered = |what: fn(usize) -> Vec<(usize, String)>, first: &str| {
        let mut o = what(1);
        let n = o.len();
        o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [{0} 0 R {1} 0 R] /D << {2} /Order [{0} 0 R {1} 0 R] >> >> >>", n + 1, n + 2, first.replace("SECRET", &format!("{} 0 R", n + 1)).replace("OPEN", &format!("{} 0 R", n + 2)));
        o[4].1 = o[4].1.replace("/Resources <<", &format!("/Resources << /Properties << /A {} 0 R /B {} 0 R >>", n + 1, n + 2));
        let text = "/OC /A BDC 1 0 0 rg 0 0 150 400 re f EMC /OC /B BDC 0 0 1 rg 150 0 150 400 re f EMC";
        o[6].1 = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
        o.push((n + 1, "<< /Type /OCG /Name (Secret) >>".into()));
        o.push((n + 2, "<< /Type /OCG /Name (Open) >>".into()));
        table(&o)
    };
    let c = Cancel::new();
    for a in [table(&objects(1)), layered(objects, "/BaseState /OFF /ON [SECRET]")] {
        for first in ["/OFF [SECRET]", "/BaseState /OFF /ON [OPEN]"] {
            let d = joined(&a, &[(&layered(other, first), &[0])]).unwrap();
            let cat = d.catalog().unwrap();
            let all = d.dict_get(cat.as_dict().unwrap(), "OCProperties").unwrap();
            let now = d.dict_get(all.as_dict().unwrap(), "D").unwrap();
            let is = |k: &str| -> Vec<String> {
                d.dict_get(now.as_dict().unwrap(), k).unwrap().as_array().unwrap().iter().map(|l| format!("{} {}", l.as_ref().unwrap().num, match &d.resolve(l).as_dict().unwrap()[&Name::new("Name")] { Object::String(s) => String::from_utf8_lossy(&s.bytes).into_owned(), _ => panic!() })).collect()
            };
            // the last of each is the one that came, and what the page names
            let (on, off) = (is("ON").pop().unwrap(), is("OFF").pop().unwrap());
            assert!(on.ends_with(" Open") && off.ends_with(" Secret"), "{first} {on} {off}");
            let page = &d.pages(&c).unwrap()[1];
            let res = d.dict_get(&page.dict, "Resources").unwrap();
            let named = d.dict_get(res.as_dict().unwrap(), "Properties").unwrap();
            assert_eq!(named.as_dict().unwrap()[&Name::new("A")].as_ref().unwrap().num.to_string(), off.split(' ').next().unwrap());
        }
    }
}

#[test]
fn contents_and_links_lead_to_the_pages_that_came() {
    let c = Cancel::new();
    let linked = |what: fn(usize) -> Vec<(usize, String)>, title: &str| {
        let mut o = what(2);
        let n = o.len();
        // both files have a place called "end", each its own second page
        o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /Dests << /end [8 0 R /Fit] >> /Outlines {} 0 R >>", n + 1);
        o[5].1 = o[5].1.replace(" >>", " /StructParents 0 /Annots [<< /Type /Annot /Subtype /Link /Rect [0 0 50 50] /Dest /end >>] >>");
        o.push((n + 1, format!("<< /Type /Outlines /First {0} 0 R /Last {1} 0 R /Count 2 >>", n + 2, n + 3)));
        o.push((n + 2, format!("<< /Title ({title} one) /Parent {} 0 R /Next {} 0 R /Dest [6 0 R /Fit] >>", n + 1, n + 3)));
        o.push((n + 3, format!("<< /Title ({title} two) /Parent {} 0 R /Prev {} 0 R /A << /S /GoTo /D /end >> >>", n + 1, n + 2)));
        table(&o)
    };
    let contents = |d: &Document| {
        let pages = d.pages(&c).unwrap();
        let places = d.places(&pages, &c).unwrap();
        d.outline(&pages, &places, &c).unwrap().iter().map(|h| match &h.goal { Some(Goal::Page(p, _)) => format!("{} {p}", h.title), g => format!("{} {g:?}", h.title) }).collect::<Vec<_>>().join("; ")
    };
    let (a, b) = (linked(objects, "Page"), linked(other, "Leaf"));
    let d = joined(&a, &[(&b, &[0, 1]), (&b, &[1])]).unwrap();
    assert_eq!(contents(&d), "Page one 0; Page two 1; Leaf one 2; Leaf two 3; Leaf two 4");
    let d = joined(&table(&objects(1)), &[(&b, &[1, 0])]).unwrap();
    assert_eq!(contents(&d), "Leaf one 2; Leaf two 1");
    let pages = d.pages(&c).unwrap();
    let places = d.places(&pages, &c).unwrap();
    let links = d.links(&pages[2], &pages, &places);
    assert!(format!("{links:?}").contains("Page(1,"), "{links:?}");
    // counts in the other's tags would be another's here
    assert!(!has(&d, "StructParents"));
}
