use crate::tests::{libreoffice, set, NOW};
use crate::{empty, Area, Book, Lines, Look, Tab};

#[test]
fn a_file_made_here_takes_all_that_can_be_done_and_other_programs_read_it() {
    let mut b = Book::open(empty().unwrap()).unwrap();
    assert_eq!((b.sheet("Sheet1"), b.unsaved()), (Some(0), false));
    set(&mut b, 0, &[("A1", "Rent"), ("B1", "$1,250"), ("B2", "=B1*2")]).unwrap();
    b.dress(0, Area { top: 0, left: 0, bottom: 0, right: 0 }, Look { bold: Some(true), ..Look::default() }, None, None, NOW).unwrap();
    b.lines(Lines { sheet: 0, columns: false, at: 0, count: 1, gone: false }, NOW).unwrap();
    b.tab(&Tab::Add { after: 0 }, NOW).unwrap();
    set(&mut b, 1, &[("A1", "=Sheet1!B3")]).unwrap();
    let saved = b.save().unwrap();
    let again = Book::open(saved.clone()).unwrap();
    assert_eq!(again.formula(1, 0, 0).as_deref(), Some("Sheet1!B3"));
    let Some(mut sheets) = libreoffice(&saved, 2) else { eprintln!("LibreOffice is not installed: not looked at"); return };
    sheets.sort();
    assert_eq!(sheets, ["\"2500\"\n", "|\nRent|\"1250\"\n|\"2500\"\n"]);
}

#[test]
fn nothing_in_it_says_who_made_it_or_when() {
    assert_eq!(empty().unwrap(), empty().unwrap());
    let names = crate::package::Package::open(empty().unwrap()).unwrap().names();
    assert!(!names.iter().any(|n| n.starts_with("docprops")), "{names:?}");
}
