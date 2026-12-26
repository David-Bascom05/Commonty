mod support;
use commonty_pdf::{text_string, Cancel, Document, Limits};

fn open(b: Vec<u8>) -> Document {
    Document::open(b, Limits::default(), &Cancel::new()).unwrap()
}

#[test]
fn one_page_with_its_size() {
    let d = open(support::one_page("Hello"));
    let pages = d.pages(&Cancel::new()).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].size(), (612.0, 792.0));
    assert_eq!(pages[0].rotate, 0);
}

#[test]
fn a_tree_with_inherited_boxes_and_rotation() {
    let f = support::classic(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 /MediaBox [0 0 200 100] /Rotate 90 >>"),
        (3, "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R] /Count 2 >>"),
        (4, "<< /Type /Page /Parent 3 0 R >>"),
        (5, "<< /Type /Page /Parent 3 0 R /MediaBox [0 0 300 400] /CropBox [10 10 110 60] /Rotate 0 >>"),
        (6, "<< /Type /Page /Parent 2 0 R /Rotate -90 >>"),
    ]);
    let pages = open(f).pages(&Cancel::new()).unwrap();
    assert_eq!(pages.iter().map(|p| p.id.num).collect::<Vec<_>>(), [4, 5, 6]);
    // 200x100 turned 90 degrees reads 100 wide, 200 high
    assert_eq!(pages[0].size(), (100.0, 200.0));
    assert_eq!(pages[1].size(), (100.0, 50.0));
    assert_eq!(pages[2].rotate, 270);
}

#[test]
fn a_loop_in_the_tree_and_a_missing_kid_are_survived() {
    let f = support::classic(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [2 0 R 3 0 R 9 0 R] /Count 1 >>"),
        (3, "<< /Type /Page /Parent 2 0 R >>"),
    ]);
    let pages = open(f).pages(&Cancel::new()).unwrap();
    assert_eq!(pages.len(), 1);
}

#[test]
fn a_tree_too_deep_is_refused() {
    let mut objs: Vec<(u32, String)> = vec![(1, "<< /Type /Catalog /Pages 2 0 R >>".into())];
    for i in 2..60u32 {
        objs.push((i, format!("<< /Type /Pages /Kids [{} 0 R] /Count 1 >>", i + 1)));
    }
    objs.push((60, "<< /Type /Page >>".into()));
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let d = open(support::classic(&refs));
    assert!(matches!(d.pages(&Cancel::new()), Err(commonty_pdf::Error::Limit(_))));
}

#[test]
fn the_title_in_both_encodings() {
    assert_eq!(text_string(b"Plain \x84 dash"), "Plain \u{2014} dash");
    assert_eq!(text_string(&[0xfe, 0xff, 0x00, b'H', 0x00, b'i', 0x26, 0x3a]), "Hi\u{263a}");
    let f = support::classic(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, "<< /Type /Page /Parent 2 0 R >>"),
        (4, "<< /Title (My \\(small\\) file) >>"),
    ]);
    // the trailer names the information dictionary (a byte for byte replacement: the table's offsets still hold)
    let patched = String::from_utf8_lossy(&f).replace("/Root 1 0 R", "/Root 1 0 R /Info 4 0 R");
    assert_eq!(open(patched.into_bytes()).title().as_deref(), Some("My (small) file"));
}
