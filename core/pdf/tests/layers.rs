//! Layers that are not shown when a PDF is opened: not drawn, not read as text, no link in them
mod support;
use commonty_pdf::{Cancel, Document, Limits};

const TWO: [&str; 2] = ["<< /Type /OCG /Name (One) >>", "<< /Type /OCG /Name (Two) >>"];

// red under /A, blue under /B, a form of layer `form`, and a link of it; objects 10 and 11 are the layers, 12 a membership
fn page(first: &str, content: &str, member: &str) -> Document {
    let c = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    let form = "0 1 0 rg 0 0 50 50 re f BT /F1 12 Tf 5 5 Td (in the form) Tj ET";
    let f = format!("<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /OC 12 0 R /Resources << /Font << /F1 5 0 R >> >> /Length {} >>\nstream\n{form}\nendstream", form.len());
    let file = support::classic(&[
        (1, &format!("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [10 0 R 11 0 R] /D << {first} >> >> >>")),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Annots [7 0 R] /Resources << /Font << /F1 5 0 R >> /XObject << /X 6 0 R >> /Properties << /A 10 0 R /B 11 0 R /M 12 0 R >> >> >>"),
        (4, &c),
        (5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
        (6, &f),
        (7, "<< /Type /Annot /Subtype /Link /Rect [0 0 50 50] /OC 12 0 R /A << /S /URI /URI (https://example.org/) >> >>"),
        (10, TWO[0]),
        (11, TWO[1]),
        (12, member),
    ]);
    Document::open(file, Limits::default(), &Cancel::new()).unwrap()
}

// the colours at the middle of the left and right halves, the text, and how many links
fn seen(d: &Document) -> ([[u8; 3]; 2], String, usize) {
    let (stop, pages) = (Cancel::new(), d.pages(&Cancel::new()).unwrap());
    let b = d.render_page(&pages[0], 1.0, &stop).unwrap();
    let at = |x: usize, y: usize| { let o = (y * b.width + x) * 4; [b.data[o], b.data[o + 1], b.data[o + 2]] };
    let links = d.links(&pages[0], &pages, &d.places(&pages, &stop).unwrap());
    ([at(40, 100), at(150, 100)], d.page_text(&pages[0], &stop).unwrap().plain().replace('\n', "|"), links.len())
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255; 3];
const BOTH: &str = "/OC /A BDC 1 0 0 rg 0 0 100 200 re f BT /F1 12 Tf 10 150 Td (first) Tj ET EMC /OC /B BDC 0 0 1 rg 100 0 100 200 re f BT /F1 12 Tf 110 100 Td (second) Tj ET EMC";
const ONE: &str = "<< /Type /OCMD /OCGs [10 0 R] >>";

#[test]
fn a_layer_that_is_off_is_not_drawn_read_or_linked() {
    let s = |first: &str| seen(&page(first, BOTH, ONE));
    assert_eq!(s(""), ([RED, BLUE], "first|second".into(), 1));
    assert_eq!(s("/OFF [10 0 R]"), ([WHITE, BLUE], "second".into(), 0));
    assert_eq!(s("/OFF [11 0 R]"), ([RED, WHITE], "first".into(), 1));
    assert_eq!(s("/BaseState /OFF"), ([WHITE, WHITE], String::new(), 0));
    assert_eq!(s("/BaseState /OFF /ON [10 0 R]"), ([RED, WHITE], "first".into(), 1));
    // not settings at all: everything is shown
    assert_eq!(s("/OFF 7 /BaseState (OFF)"), ([RED, BLUE], "first|second".into(), 1));
}

#[test]
fn what_follows_a_hidden_layer_goes_on_as_if_it_had_been_drawn() {
    // the colour and the place of the text come from within it, and layers within others end one by one
    let c = "BT /F1 12 Tf 10 150 Td /OC /A BDC 1 0 0 rg (xxxx) Tj /Span << /MCID 0 >> BDC (yy) Tj EMC (zz) Tj EMC (seen) Tj ET 0 0 100 120 re f";
    let (shown, hidden) = (page("", c, ONE), page("/OFF [10 0 R]", c, ONE));
    assert_eq!((seen(&shown).1, seen(&hidden).1), ("xxxxyyzzseen".into(), "seen".into()));
    assert_eq!(seen(&hidden).0[0], RED);
    let x = |d: &Document| { let p = d.pages(&Cancel::new()).unwrap(); d.page_text(&p[0], &Cancel::new()).unwrap().glyphs.last().unwrap().x1 };
    assert_eq!(x(&shown), x(&hidden));
    // a picture and an ending too many hurt nothing
    let c = "EMC EMC /OC /A BDC q 100 0 0 200 0 0 cm BI /W 1 /H 1 /CS /RGB /BPC 8 ID \x01\x01\x01 EI Q EMC EMC 0 0 1 rg 100 0 100 200 re f";
    assert_eq!(seen(&page("/OFF [10 0 R]", c, ONE)).0, [WHITE, BLUE]);
    assert_eq!(seen(&page("", c, ONE)).0, [[1; 3], BLUE]);
}

#[test]
fn several_layers_say_together_what_is_shown() {
    let is = |off: &str, member: &str| seen(&page(&format!("/OFF [{off}]"), "/X Do", member)).1 == "in the form";
    let (none, one, two) = ("", "10 0 R", "10 0 R 11 0 R");
    for (member, shown) in [
        ("<< /Type /OCMD /OCGs [10 0 R 11 0 R] >>", [true, true, false]),
        ("<< /Type /OCMD /OCGs [10 0 R 11 0 R] /P /AnyOn >>", [true, true, false]),
        ("<< /Type /OCMD /OCGs [10 0 R 11 0 R] /P /AllOn >>", [true, false, false]),
        ("<< /Type /OCMD /OCGs [10 0 R 11 0 R] /P /AnyOff >>", [false, true, true]),
        ("<< /Type /OCMD /OCGs [10 0 R 11 0 R] /P /AllOff >>", [false, false, true]),
        ("<< /Type /OCMD /OCGs 10 0 R >>", [true, false, false]),
        // no layer that is there: it says nothing
        ("<< /Type /OCMD /OCGs [null 99 0 R] /P /AllOff >>", [true, true, true]),
        ("<< /Type /OCMD /OCGs [] >>", [true, true, true]),
        // an expression goes before the rest
        ("<< /Type /OCMD /OCGs [10 0 R] /VE [/Not 10 0 R] >>", [false, true, true]),
        ("<< /Type /OCMD /VE [/And [/Not 10 0 R] 11 0 R] >>", [false, true, false]),
        ("<< /Type /OCMD /VE [/Or 10 0 R 11 0 R] >>", [true, true, false]),
        // and one that is none is passed over
        ("<< /Type /OCMD /OCGs [10 0 R] /VE [/Xor 10 0 R] >>", [true, false, false]),
        ("<< /Type /OCMD /OCGs [10 0 R] /VE 12 0 R >>", [true, false, false]),
    ] {
        assert_eq!([is(none, member), is(one, member), is(two, member)], shown, "{member}");
    }
    // one that leads into itself ends
    let round = page("", "/X Do", "[/And 12 0 R 12 0 R 12 0 R]");
    assert_eq!(seen(&round).1, "in the form");
    let round = page("", "/X Do", "<< /Type /OCMD /VE [/And [/Or 13 0 R 13 0 R] 10 0 R] >>");
    assert_eq!(seen(&round).1, "in the form");
}

#[test]
fn a_layer_switched_is_so_everywhere_until_it_is_let_go() {
    let d = page("/OFF [11 0 R] /Order [(no) 10 0 R [(Under) 11 0 R] 10 0 R 5 0 R]", BOTH, ONE);
    let said = |d: &Document| d.layers().iter().map(|l| (l.name.clone(), l.depth, l.layer)).collect::<Vec<_>>();
    assert_eq!(said(&d), [("One".into(), 0, Some((10, true))), ("Under".into(), 0, None), ("Two".into(), 1, Some((11, false)))]);
    assert!(d.show_layer(11, true) && d.show_layer(10, false));
    assert_eq!(seen(&d), ([WHITE, BLUE], "second".into(), 0));
    // what an update makes of it keeps that, another file does not
    let more = [d.data(), b"\n% more\n"].concat();
    assert_eq!(seen(&d.changed(more, &Cancel::new()).unwrap()).1, "second");
    assert_eq!(seen(&d.changed(page("", BOTH, ONE).data().to_vec(), &Cancel::new()).unwrap()).1, "first|second");
    d.show_layers_as_told();
    assert_eq!(seen(&d).1, "first");
    // no layer, a locked one, and one of a group
    assert!(!d.show_layer(5, true) && !d.show_layer(99, false));
    let d = page("/Locked [10 0 R]", BOTH, ONE);
    assert!(!d.show_layer(10, false) && d.layers()[0].locked && seen(&d).1 == "first|second");
    let d = page("/OFF [11 0 R] /RBGroups [[10 0 R 11 0 R]]", BOTH, ONE);
    assert!(d.show_layer(11, true) && seen(&d).1 == "second");
    assert!(d.show_layer(11, false) && seen(&d).1.is_empty());
}

#[test]
fn a_list_of_layers_that_nests_without_end_or_is_none_ends() {
    let deep = format!("/Order {}10 0 R{}", "[".repeat(60), "]".repeat(60));
    // past the deepest it is not read, and all of them are listed
    assert_eq!(page(&deep, BOTH, ONE).layers().len(), 2);
    assert_eq!(page("/Order 12 0 R", BOTH, "[12 0 R 10 0 R 12 0 R]").layers().iter().filter(|l| l.layer.is_some()).count(), 1);
    assert_eq!(page("/Order (none)", BOTH, ONE).layers().len(), 2);
}
