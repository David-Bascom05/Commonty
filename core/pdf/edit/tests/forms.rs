//! Forms filled in, as other programs read them too
mod support;
use commonty_pdf::{Cancel, Document, Limits, Name, Object};
use commonty_pdf_edit::{fields, flat, fill, has_sums, save, Arrangement, Field, Kind, Refused};
use support::{objects, open, stream, table};

/// Three pages, the first with a form: a name (11), a remark of lines (12), a tick box (13),
/// two of one choice (15, 16 under 14), a list to pull down (17), one to see (18), letters in
/// boxes (19), one that is locked (20), a tick box that does not say how it looks (21)
fn form(more: &str) -> Vec<(usize, String)> {
    let mut o = objects(3);
    let page = o.iter().position(|(_, b)| b.contains("/Type /Page /")).unwrap();
    assert_eq!(o.len(), 11);
    let at = o.len() + 1;
    let n = |i: usize| at + i;
    let kids: Vec<String> = [0, 1, 2, 4, 5, 6, 7, 8, 9, 10].iter().map(|i| format!("{} 0 R", n(*i))).collect();
    o[page].1 = o[page].1.replace(" >>", &format!(" /Annots [{}] >>", kids.join(" ")));
    let tops: Vec<String> = [0, 1, 2, 3, 6, 7, 8, 9, 10].iter().map(|i| format!("{} 0 R", n(*i))).collect();
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] /DA (/F1 0 Tf 0 0 1 rg) {more} >> >>", tops.join(" "));
    let look = "<< /Type /XObject /Subtype /Form /BBox [0 0 12 12] /Length 0 >>\nstream\n\nendstream";
    let (on, off) = (n(11), n(12));
    let w = |rect: &str, rest: &str| format!("<< /Type /Annot /Subtype /Widget /F 4 /Rect [{rect}] {rest} >>");
    let states = |s: &str| format!("/AP << /N << /{s} {on} 0 R /Off {off} 0 R >> >> /AS /Off");
    for b in [
        w("40 200 200 220", "/FT /Tx /T (name) /TU (Full name) /V (Old Person) /Ff 2 /MK << /BG [0.9] /BC [0 0 1] >>"),
        w("40 140 200 190", "/FT /Tx /T (remark) /Ff 4096 /DA (/F1 10 Tf 0 g)"),
        w("210 200 222 212", &format!("/FT /Btn /T (read) {}", states("J#e9"))),
        format!("<< /FT /Btn /Ff 49152 /T (pay) /Kids [{} 0 R {} 0 R] >>", n(4), n(5)),
        w("210 180 222 192", &format!("/Parent {} 0 R {}", n(3), states("bank"))),
        w("230 180 242 192", &format!("/Parent {} 0 R {}", n(3), states("card"))),
        w("40 110 200 130", "/FT /Ch /Ff 393216 /T (work) /Opt [[(e) (Employed)] [(s) (Self-employed)]] /V (e)"),
        w("40 60 200 100", "/FT /Ch /T (list) /Opt [(one) (two) (three) (four) (five) (six)] /DA (/F1 12 Tf 0 g)"),
        w("40 30 200 50", "/FT /Tx /Ff 16777216 /MaxLen 8 /T (code)"),
        w("210 30 260 50", "/FT /Tx /Ff 1 /T (fixed) /V (Kept)"),
        w("210 160 222 172", "/FT /Btn /T (bare)"),
        look.into(),
        look.into(),
    ] {
        o.push((o.len() + 1, b));
    }
    o
}
fn on(d: &Document) -> Vec<Field> {
    fields(d, &d.pages(&Cancel::new()).unwrap()[0])
}
fn of(d: &Document, name: &str) -> Field {
    on(d).into_iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no {name}"))
}
fn put(d: &Document, values: &[(&str, &str)]) -> Result<Document, Refused> {
    let values: Vec<(u32, String)> = values.iter().map(|(n, v)| (of(d, n).of, v.to_string())).collect();
    Ok(open(fill(d, &values, &Cancel::new())?.data().to_vec()))
}
fn says(d: &Document, what: &str) -> bool {
    let all: Vec<u8> = d.located().filter_map(|l| d.get(l.id).ok()).flat_map(|o| {
        let mut b = d.stream_data(&o, &Cancel::new()).unwrap_or_default();
        b.extend(format!("{o:?}").into_bytes());
        b
    }).collect();
    let hex: String = what.bytes().map(|b| format!("{b:02x}")).collect();
    let spelt = format!("{:?}", what.as_bytes());
    [hex.as_str(), what, spelt.trim_matches(['[', ']'])].iter().any(|w| all.windows(w.len()).any(|x| x == w.as_bytes()) || d.data().windows(w.len()).any(|x| x == w.as_bytes()))
}

#[test]
fn the_fields_of_a_form_are_read() {
    for f in [table(&form("")), stream(&form(""))] {
        let d = open(f);
        let all = on(&d);
        assert_eq!(all.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Full name", "remark", "read", "pay", "pay", "work", "list", "code", "fixed", "bare"]);
        let name = &all[0];
        assert_eq!((name.value.as_str(), name.required, name.locked, name.size), ("Old Person", true, false, 0.0));
        assert_eq!(name.bounds, [40.0, 180.0, 200.0, 200.0]);
        assert_eq!(all[2].kind, Kind::Tick { state: "Jé".into(), one: false });
        assert_eq!((all[3].of, &all[4].kind), (all[4].of, &Kind::Tick { state: "card".into(), one: true }));
        assert_eq!(all[5].kind, Kind::Choice { options: vec![("e".into(), "Employed".into()), ("s".into(), "Self-employed".into())], typed: true, list: false });
        assert_eq!(all[7].kind, Kind::Text { lines: false, most: Some(8), comb: true });
        assert!(all[8].locked);
        assert!(!has_sums(&d) && has_sums(&open(table(&form("/CO [12 0 R]")))));
        assert!(fields(&d, &d.pages(&Cancel::new()).unwrap()[1]).is_empty());
    }
}

#[test]
fn what_was_filled_in_is_there_and_shown_and_what_was_is_gone() {
    for f in [table(&form("/XFA (Old Person) /NeedAppearances true")), stream(&form("/XFA (Old Person)"))] {
        let d = open(f);
        let new = put(&d, &[("Full name", "Zoë Vale"), ("remark", "One line\nand another"), ("read", "Jé"), ("pay", "card"), ("work", "s"), ("list", "five"), ("code", "AB12"), ("bare", "Yes")]).unwrap();
        let all = on(&new);
        assert_eq!(all.iter().map(|f| f.value.as_str()).collect::<Vec<_>>(), ["Zoë Vale", "One line\nand another", "Jé", "card", "card", "s", "five", "AB12", "Kept", "Yes"]);
        assert!(!says(&new, "Old Person"), "the old value is not in the file");
        assert!(says(&d, "Old Person"));
        // each place looks as its value is
        let page = &new.pages(&Cancel::new()).unwrap()[0];
        let list = new.dict_get(&page.dict, "Annots").unwrap();
        let state = |i: usize| new.resolve(&list.as_array().unwrap()[i]).as_dict().unwrap()[&Name::new("AS")].clone();
        assert_eq!([state(2), state(3), state(4)], [Object::Name(Name(b"J\xe9".to_vec())), Object::Name(Name::new("Off")), Object::Name(Name::new("card"))]);
        let drawn = new.render_page(page, 1.0, &Cancel::new()).unwrap();
        assert_ne!(drawn.to_png().unwrap(), d.render_page(&d.pages(&Cancel::new()).unwrap()[0], 1.0, &Cancel::new()).unwrap().to_png().unwrap());
        // and emptied again
        let empty = put(&new, &[("Full name", ""), ("pay", ""), ("read", ""), ("work", "")]).unwrap();
        assert!(on(&empty).iter().take(6).filter(|f| f.name != "remark").all(|f| f.value.is_empty()));
        assert!(!says(&empty, "Vale"));
    }
}

#[test]
fn a_first_answer_only_adds_to_the_file() {
    let d = open(table(&form("")));
    let new = put(&d, &[("remark", "Hello"), ("bare", "Yes")]).unwrap();
    assert!(new.data().starts_with(d.data()));
    // a signed one is never written anew, whatever goes
    let mut o = form("");
    let n = o.len() + 1;
    o.push((n, "<< /Type /Sig /ByteRange [0 1 2 3] /Contents <00> >>".into()));
    o[0].1 = o[0].1.replace("/Pages", &format!("/Perms << /DocMDP {n} 0 R >> /Pages"));
    let d = open(table(&o));
    assert!(put(&d, &[("Full name", "New")]).unwrap().data().starts_with(d.data()));
}

#[test]
fn a_form_on_a_turned_page_is_where_it_is_shown() {
    let d = open(table(&form("")));
    let mut a = Arrangement::of(3);
    a.rotate(0, 1);
    let turned = save(&d, &a, &Cancel::new()).unwrap();
    assert_eq!(of(&turned, "Full name").bounds, [200.0, 40.0, 220.0, 200.0]);
    assert_eq!(of(&put(&turned, &[("Full name", "New")]).unwrap(), "Full name").value, "New");
}

#[test]
fn what_cannot_be_filled_in_is_refused() {
    let d = open(table(&form("")));
    let no = |n: &str, v: &str| put(&d, &[(n, v)]).err();
    assert_eq!(no("Full name", "Łucja"), Some(Refused::Letter('Ł')));
    assert_eq!(no("Full name", "a\nb"), Some(Refused::Letter('\n')));
    assert_eq!(no("code", "123456789"), Some(Refused::TooMuch));
    for (n, v) in [("fixed", "x"), ("pay", "cash"), ("list", "seven")] {
        assert_eq!(no(n, v), Some(Refused::OtherFile), "{n}");
    }
    assert!(put(&d, &[("work", "Retired")]).is_ok(), "words of one's own");
    assert_eq!(fill(&d, &[], &Cancel::new()).err(), Some(Refused::Unchanged));
    assert_eq!(fill(&d, &[(2, "x".into())], &Cancel::new()).err(), Some(Refused::OtherFile));
    assert_eq!(fill(&open(table(&objects(3))), &[(2, "x".into())], &Cancel::new()).err(), Some(Refused::OtherFile));
    // a field above itself is no field
    let mut o = form("");
    let pay = o.iter().position(|(_, b)| b.contains("(pay)")).unwrap();
    let n = o[pay].0;
    o[pay].1 = o[pay].1.replace("/FT /Btn", &format!("/Parent {n} 0 R"));
    assert!(on(&open(table(&o))).iter().all(|f| f.name != "pay"));
}

#[test]
fn a_form_damaged_anywhere_is_filled_in_right_or_refused() {
    let (whole, mut seed) = (table(&form("")), 7u64);
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let (mut filled, mut refused) = (0, 0);
    for _ in 0..3000 {
        let mut b = whole.clone();
        for _ in 0..=next(3) {
            let at = next(b.len());
            b[at] = if next(2) == 0 { next(256) as u8 } else { b"0123456789/[]<>() "[next(18)] };
        }
        let c = Cancel::new();
        let Ok(d) = Document::open(b, Limits::default(), &c) else { continue };
        let Ok(pages) = d.pages(&c) else { continue };
        let all: Vec<Field> = pages.iter().flat_map(|p| fields(&d, p)).collect();
        for f in all.iter().filter(|f| matches!(f.kind, Kind::Text { .. })) {
            match fill(&d, &[(f.of, "New".into())], &c) {
                Ok(new) => {
                    let got: Vec<Field> = new.pages(&c).unwrap().iter().flat_map(|p| fields(&new, p)).collect();
                    assert!(got.iter().any(|g| g.name == f.name && g.value == "New"));
                    filled += 1;
                }
                Err(_) => refused += 1,
            }
        }
    }
    assert!(filled > 1000 && refused > 10, "{filled} {refused}");
}

// what another program reads on the first page, and the whole file as it takes it apart
fn elsewhere(d: &Document, tag: &str) -> (String, String) {
    let f = std::env::temp_dir().join(format!("commonty-flat-{tag}-{}.pdf", std::process::id()));
    std::fs::write(&f, d.data()).unwrap();
    let run = |p: &str, a: &[&str], end: Option<&str>| std::process::Command::new(p).args(a).arg(&f).args(end).output().unwrap();
    assert!(run("qpdf", &["--check"], None).status.success());
    let text = run("pdftotext", &["-layout", "-l", "1"], Some("-")).stdout;
    let all = run("qpdf", &["--qdf", "--object-streams=disable"], Some("-")).stdout;
    std::fs::remove_file(&f).unwrap();
    (String::from_utf8_lossy(&text).into_owned(), String::from_utf8_lossy(&all).into_owned())
}

#[test]
fn a_form_becomes_part_of_its_page() {
    let c = Cancel::new();
    for (i, f) in [table(&form("")), stream(&form(""))].into_iter().enumerate() {
        let full = put(&open(f), &[("Full name", "Zoë Vale"), ("remark", "One\nTwo"), ("read", "Jé"), ("pay", "card"), ("work", "s"), ("code", "AB12"), ("bare", "Yes")]).unwrap();
        let new = open(flat(&full, &c).unwrap().data().to_vec());
        let (was, now) = (elsewhere(&full, &format!("a{i}")), elsewhere(&new, &format!("b{i}")));
        for w in ["Zoë Vale", "One", "Two", "Self-employed", "Page 1"] {
            assert!(now.0.contains(w), "{w}: {}", now.0);
        }
        // the locked answer had no look of its own: it is drawn, not lost
        assert!(now.0.contains("Kept") && was.1.contains("/AcroForm"));
        for w in ["/AcroForm", "/Widget", "/Annots", "Old Person", "(remark)"] {
            assert!(!now.1.contains(w), "{w}");
        }
        assert!(on(&new).is_empty());
        // but for that one the page looks as it did
        let draw = |d: &Document| d.render_page(&d.pages(&c).unwrap()[0], 1.0, &c).unwrap();
        let (a, b) = (draw(&full), draw(&new));
        assert_eq!(a.data.len(), b.data.len());
        let kept = of(&full, "fixed").bounds;
        let bytes = a.data.len() / (a.width * a.height);
        let off = a.data.chunks(bytes).zip(b.data.chunks(bytes)).enumerate().filter(|(at, (p, q))| {
            let (x, y) = ((at % a.width) as f64, (at / a.width) as f64);
            !(x >= kept[0] - 1.0 && x <= kept[2] + 1.0 && y >= kept[1] - 1.0 && y <= kept[3] + 1.0) && p.iter().zip(*q).any(|(p, q)| p.abs_diff(*q) > 8)
        }).count();
        assert_eq!(off, 0);
        assert_eq!(flat(&new, &c).err(), Some(Refused::Cannot("it has no form")));
    }
}

#[test]
fn what_a_form_hides_does_not_come_to_light_or_along() {
    let c = Cancel::new();
    let mut o = form("");
    let at = |o: &[(usize, String)], w: &str| o.iter().position(|(_, b)| b.contains(w)).unwrap();
    // one hidden, a button for the screen alone, a password that says nothing of its look
    let i = at(&o, "/T (name)");
    o[i].1 = o[i].1.replace("/F 4", "/F 2");
    let d = open(table(&o));
    let (text, all) = elsewhere(&flat(&d, &c).unwrap(), "h");
    assert!(!text.contains("Old Person") && !all.contains("Old Person"));
    let i = at(&o, "/T (code)");
    o[i].1 = o[i].1.replace("/Ff 16777216", "/Ff 8192 /V (hush)");
    assert_eq!(flat(&open(table(&o)), &c).err(), Some(Refused::CannotOn(0, "an answer in its form does not say how it looks")));
    // a page's own content that closes more than it opens cannot be put aside
    assert_eq!(flat(&open(table(&objects(3))), &c).err(), Some(Refused::Cannot("it has no form")));
}
