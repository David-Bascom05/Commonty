//! The contents list changed, as other programs read it too
mod support;
use commonty_pdf::{Cancel, Document, Goal};
use commonty_pdf_edit::{contents, save, Arrangement, Entry, Refused, To, DEEPEST, MOST_LINES};
use support::{objects, open, stream, table};

fn line(title: &str, depth: usize, to: To) -> Entry {
    Entry { title: title.into(), depth, to }
}
fn put(d: &Document, to: &[Entry]) -> Result<Document, Refused> {
    contents(d, to, &Cancel::new()).map(|n| open(n.data().to_vec()))
}
// each line, how deep, and the page it goes to
fn list(d: &Document) -> Vec<(String, usize, Option<usize>)> {
    let c = Cancel::new();
    let p = d.pages(&c).unwrap();
    d.outline(&p, &d.places(&p, &c).unwrap(), &c).unwrap().into_iter().map(|h| (h.title, h.depth, match h.goal { Some(Goal::Page(n, _)) => Some(n), _ => None })).collect()
}
fn says(all: &[(&str, usize, usize)]) -> Vec<(String, usize, Option<usize>)> {
    all.iter().map(|(t, d, p)| (t.to_string(), *d, Some(*p))).collect()
}
fn told(bytes: &[u8], args: &[&str]) -> String {
    let f = std::env::temp_dir().join(format!("commonty-contents-{}-{:?}.pdf", std::process::id(), std::thread::current().id()));
    std::fs::write(&f, bytes).unwrap();
    let out = std::process::Command::new("qpdf").args(args.iter().map(|a| if *a == "FILE" { f.to_str().unwrap() } else { a })).output().unwrap();
    std::fs::remove_file(&f).unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}
fn first(d: &Document) -> Document {
    put(d, &[line("Rent", 0, To::Page(0, 40.0)), line("How much", 1, To::Page(1, 0.0)), line("When", 1, To::Page(2, 0.0)), line("Größe der Räume", 0, To::Page(4, 100.0))]).unwrap()
}

#[test]
fn a_file_without_a_list_gets_one_that_other_programs_read() {
    for f in [table(&objects(5)), stream(&objects(5))] {
        let d = open(f);
        assert!(!d.has_outline());
        let new = first(&d);
        assert!(new.data().starts_with(d.data()));
        assert_eq!(list(&new), says(&[("Rent", 0, 0), ("How much", 1, 1), ("When", 1, 2), ("Größe der Räume", 0, 4)]));
        told(new.data(), &["--check", "FILE"]);
        let read = told(new.data(), &["--json=2", "--json-key=outlines", "FILE"]);
        let mut at = 0;
        for (t, page) in [("Rent", 1), ("How much", 2), ("When", 3), ("Größe der Räume", 5)] {
            // a line's page stands before its title, and before the lines under it
            let i = at + read[at..].find("\"destpageposfrom1\"").unwrap();
            assert!(read[i..].starts_with(&format!("\"destpageposfrom1\": {page}")) && read.contains(&format!("\"title\": \"{t}\"")), "{t}: {read}");
            at = i + 1;
        }
    }
}

#[test]
fn lines_are_renamed_moved_and_taken_out_and_keep_where_they_go() {
    for f in [table(&objects(5)), stream(&objects(5))] {
        let d = first(&open(f));
        let new = put(&d, &[line("Größe der Räume", 0, To::There(3)), line("When to pay", 1, To::There(2)), line("Rent", 1, To::There(0)), line("New", 2, To::Page(3, 1e9))]).unwrap();
        assert_eq!(list(&new), says(&[("Größe der Räume", 0, 4), ("When to pay", 1, 2), ("Rent", 1, 0), ("New", 2, 3)]));
        told(new.data(), &["--check", "FILE"]);
        // what was taken out and what a line said before are not in the file any more
        let all = told(new.data(), &["--qdf", "--object-streams=disable", "FILE", "-"]);
        assert!(!all.contains("How much") && !all.contains("(When)"), "{all}");
        let none = put(&new, &[]).unwrap();
        assert!(!none.has_outline() && !told(none.data(), &["--qdf", "--object-streams=disable", "FILE", "-"]).contains("Rent"));
    }
}

#[test]
fn a_line_that_was_closed_stays_closed_and_what_it_held_besides_stays_too() {
    let mut o = objects(3);
    let n = o.iter().map(|(n, _)| *n).max().unwrap() + 1;
    let (top, closed, web) = (n, n + 1, n + 2);
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /Outlines {top} 0 R /PageMode /UseOutlines >>");
    let page = o.iter().find(|(_, s)| s.contains("/Type /Page ")).unwrap().0;
    o.push((top, format!("<< /Type /Outlines /First {closed} 0 R /Last {closed} 0 R /Count 1 >>")));
    o.push((closed, format!("<< /Title (Closed) /Parent {top} 0 R /First {web} 0 R /Last {web} 0 R /Count -1 /C [1 0 0] /F 2 /Dest [{page} 0 R /Fit] >>")));
    o.push((web, format!("<< /Title (On the web) /Parent {closed} 0 R /A << /S /URI /URI (https://example.org/) >> >>")));
    let d = open(stream(&o));
    let new = put(&d, &[line("Closed", 0, To::There(0)), line("On the web", 1, To::There(1)), line("More", 1, To::Page(1, 0.0))]).unwrap();
    let got = told(new.data(), &["--qdf", "--object-streams=disable", "FILE", "-"]);
    assert!(got.contains("/Count -2") && got.contains("/F 2") && got.contains("https://example.org/"), "{got}");
}

#[test]
fn the_list_follows_pages_that_move() {
    let d = first(&open(table(&objects(5))));
    let mut a = Arrangement::of(5);
    a.reorder(4, 0);
    let moved = open(save(&d, &a, &Cancel::new()).unwrap().data().to_vec());
    assert_eq!(list(&moved), says(&[("Rent", 0, 1), ("How much", 1, 2), ("When", 1, 3), ("Größe der Räume", 0, 0)]));
}

#[test]
fn what_is_no_list_of_this_file_is_refused() {
    let d = first(&open(table(&objects(5))));
    let there = |n| line("Rent", 0, To::There(n));
    for (to, why) in [
        (vec![there(9)], Refused::OtherFile),
        (vec![there(0), there(0)], Refused::OtherFile),
        (vec![line("x", 0, To::Page(5, 0.0))], Refused::OtherFile),
        (vec![line("x", 0, To::Page(0, f64::NAN))], Refused::OtherFile),
        (vec![line(" ", 0, To::Page(0, 0.0))], Refused::OtherFile),
        (vec![line("x", 1, To::Page(0, 0.0))], Refused::TooMuch),
        (vec![there(0), line("x", 2, To::Page(0, 0.0))], Refused::TooMuch),
        (vec![line(&"x".repeat(501), 0, To::Page(0, 0.0))], Refused::TooMuch),
        ((0..=MOST_LINES).map(|_| line("x", 0, To::Page(0, 0.0))).collect(), Refused::TooMuch),
        ((0..=DEEPEST).map(|n| line("x", n, To::Page(0, 0.0))).collect(), Refused::TooMuch),
        (vec![there(0), line("How much", 1, To::There(1)), line("When", 1, To::There(2)), line("Größe der Räume", 0, To::There(3))], Refused::Unchanged),
    ] {
        assert_eq!(put(&d, &to).err(), Some(why), "{:?}", to.first());
    }
}
