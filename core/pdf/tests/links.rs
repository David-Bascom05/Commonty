//! Links and the contents list: where they go, and what a file cannot make them do
mod support;
use commonty_pdf::{Cancel, Document, Goal, Heading, Limits, Link, ObjId};

fn read(objects: &[(u32, &str)]) -> (Vec<Vec<Link>>, Vec<Heading>, bool) {
    let d = Document::open(support::classic(objects), Limits::default(), &Cancel::new()).unwrap();
    let c = Cancel::new();
    let pages = d.pages(&c).unwrap();
    let places = d.places(&pages, &c).unwrap();
    (pages.iter().map(|p| d.links(p, &pages, &places)).collect(), d.outline(&pages, &places, &c).unwrap(), d.has_outline())
}

/// Two pages of 200 by 100, the first with `annots`, and what else the catalog and the file have
fn with(annots: &str, catalog: &str, more: &[(u32, &str)]) -> (Vec<Vec<Link>>, Vec<Heading>, bool) {
    let (cat, one) = (format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"), format!("<< /Type /Page /Parent 2 0 R /Annots [{annots}] >>"));
    let mut all = vec![(1, &cat[..]), (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 100] >>"), (3, &one[..]), (4, "<< /Type /Page /Parent 2 0 R >>")];
    all.extend_from_slice(more);
    read(&all)
}

fn link(to: &str) -> String {
    format!("<< /Type /Annot /Subtype /Link /Rect [10 80 60 90] {to} >>")
}

fn goal(to: &str, catalog: &str, more: &[(u32, &str)]) -> Option<Goal> {
    with(&link(to), catalog, more).0[0].first().map(|l| l.goal.clone())
}

#[test]
fn a_link_is_where_it_is_shown_and_goes_to_a_place() {
    let (links, ..) = with(&link("/Dest [4 0 R /XYZ 0 70 0]"), "", &[]);
    assert_eq!(links, [vec![Link { bounds: [10.0, 10.0, 60.0, 20.0], goal: Goal::Page(1, Some(30.0)), at: 0 }], vec![]]);
}

#[test]
fn every_way_to_name_a_place_is_read() {
    let to = |page, y| Some(Goal::Page(page, y));
    assert_eq!(goal("/A << /S /GoTo /D [4 0 R /FitH 40] >>", "", &[]), to(1, Some(60.0)));
    assert_eq!(goal("/Dest [4 0 R /FitR 0 10 50 90]", "", &[]), to(1, Some(10.0)));
    assert_eq!(goal("/Dest [4 0 R /Fit]", "", &[]), to(1, None));
    assert_eq!(goal("/Dest [1 /XYZ null null null]", "", &[]), to(1, None));
    // past the page's edge is its edge
    assert_eq!(goal("/Dest [4 0 R /XYZ 0 9999 0]", "", &[]), to(1, Some(0.0)));
    // by a name, the old way and the new
    assert_eq!(goal("/Dest /two", "/Dests << /two [4 0 R /Fit] >>", &[]), to(1, None));
    let tree = [(5, "<< /Kids [6 0 R 5 0 R] >>"), (6, "<< /Limits [(a) (z)] /Names [(one) [3 0 R /Fit] (two) << /D [4 0 R /FitH 100] >>] >>")];
    assert_eq!(goal("/Dest (two)", "/Names << /Dests 5 0 R >>", &tree), to(1, Some(0.0)));
    assert_eq!(goal("/A << /S /GoTo /D (one) >>", "/Names << /Dests 5 0 R >>", &tree), to(0, None));
    // no such name, no such page, a name of itself
    assert_eq!(goal("/Dest (three)", "/Names << /Dests 5 0 R >>", &tree), None);
    assert_eq!(goal("/Dest [9 /Fit]", "", &[]), None);
    assert_eq!(goal("/Dest [-1 /Fit]", "", &[]), None);
    assert_eq!(goal("/Dest /me", "/Dests << /me /me >>", &[]), None);
}

#[test]
fn only_the_web_and_mail_are_addresses() {
    let uri = |u: &str| goal(&format!("/A << /S /URI /URI ({u}) >>"), "", &[]);
    for good in ["https://example.org/a?b=c#d", "HTTP://example.org", "mailto:sam@example.org"] {
        assert_eq!(uri(good), Some(Goal::Address(good.into())));
    }
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "ftp://example.org", "example.org", "https://", "", "data:text/html,x", "https://exam ple.org", "https://exam\\nple.org", "https://ex\\303\\244mple.org", "smb://host/share"] {
        assert_eq!(uri(bad), None, "{bad}");
    }
    // what a mail would be given besides (text, files) is not taken along
    assert_eq!(uri("mailto:sam@example.org?attach=/etc/passwd&body=x"), Some(Goal::Address("mailto:sam@example.org".into())));
    assert_eq!(uri("mailto:?body=x"), None);
    assert_eq!(uri(&format!("https://example.org/{}", "a".repeat(3000))), None);
    for act in ["/S /Launch /F (calc.exe)", "/S /JavaScript /JS (app.alert)", "/S /GoToR /F (other.pdf) /D [0 /Fit]", "/S /SubmitForm /F (https://example.org)", "/S /Named /N /Print"] {
        assert_eq!(goal(&format!("/A << {act} >>"), "", &[]), None, "{act}");
    }
}

#[test]
fn a_link_not_to_be_seen_is_not_there() {
    assert_eq!(goal("/F 2 /Dest [4 0 R /Fit]", "", &[]), None);
    assert_eq!(goal("/F 32 /Dest [4 0 R /Fit]", "", &[]), None);
    let none = |a: &str| assert!(with(a, "", &[]).0[0].is_empty(), "{a}");
    none("<< /Subtype /Link /Rect [500 500 600 600] /Dest [4 0 R /Fit] >>");
    none("<< /Subtype /Link /Rect [1 2] /Dest [4 0 R /Fit] >>");
    none("<< /Subtype /Text /Rect [10 80 60 90] /Dest [4 0 R /Fit] >>");
    none("17 9 0 R null");
}

#[test]
fn the_contents_list_is_read_in_order() {
    let list = [
        (5, "<< /First 6 0 R >>"),
        (6, "<< /Title (One) /Next 8 0 R /First 7 0 R /Dest [3 0 R /Fit] >>"),
        (7, "<< /Title (  Under\\n one ) /A << /S /GoTo /D [4 0 R /XYZ 0 50 0] >> >>"),
        (8, "<< /Title <FEFF005A006F00EB> >>"),
    ];
    let (_, out, has) = with("", "/Outlines 5 0 R", &list);
    let h = |title: &str, depth, goal, at| Heading { title: title.into(), depth, goal, at: ObjId::new(at, 0) };
    assert!(has);
    assert_eq!(out, [h("One", 0, Some(Goal::Page(0, None)), 6), h("Under one", 1, Some(Goal::Page(1, Some(50.0))), 7), h("Zoë", 0, None, 8)]);
    let (_, out, has) = with("", "", &[]);
    assert!(out.is_empty() && !has);
}

#[test]
fn a_contents_list_that_goes_round_ends() {
    let round = [(5, "<< /First 6 0 R >>"), (6, "<< /Title (A) /First 6 0 R /Next 7 0 R >>"), (7, "<< /Title (B) /First 5 0 R /Next 6 0 R >>")];
    let (_, out, _) = with("", "/Outlines 5 0 R", &round);
    assert_eq!(out.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["A", "B", ""]);
}
