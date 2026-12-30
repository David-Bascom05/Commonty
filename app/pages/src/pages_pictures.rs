//! The pictures in a page that go into its export (docs/design/pages.md,
//! Export): those the page shows, by the window, which reads and draws every
//! kind the person sees there and gives each along, made smaller where it is
//! large. A file's is known by its place, one of Photos' by its id
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The most pictures an export takes, and the bytes of one and of all
const MOST: usize = 1000;
const MAX_ONE: usize = 20_000_000;
const MAX_ALL: usize = 200_000_000;
const PHOTO: &str = "photo:";

/// What the picture of this line is known by, where the page shows one
pub fn of(b: &Value) -> Option<String> {
    let s = |k: &str| b[k].as_str().filter(|x| !x.is_empty());
    let own = || s("name").filter(|n| crate::pages::file_parts(n).is_some() && crate::attach::is_picture(n)).map(String::from);
    match b["type"].as_str()? {
        // (in a page others see the page has a copy)
        "photo" if own().is_some() => own(),
        "photo" => s("photo").map(|p| format!("{PHOTO}{p}")),
        "file" | "preview" => own(),
        _ => None,
    }
}

// each run of a line and of the cells in it
fn runs(b: &mut Value, f: &mut impl FnMut(&mut Value)) {
    for r in b["table"]["rows"].as_array_mut().into_iter().flatten() { for c in r["cells"].as_array_mut().into_iter().flatten() { runs(c, f); } }
    for r in b["spans"].as_array_mut().into_iter().flatten() { f(r); }
}

/// What the window is to give along: `{ key, file | photo }`, each once;
/// `small`: the person's own emoji too, as they are
pub fn wanted(blocks: &[Value], small: bool) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    let mut put = |v: Value| if out.len() < MOST && !out.iter().any(|o| o["key"] == v["key"]) { out.push(v); };
    for b in blocks {
        if let Some(key) = b["picture"].as_str() {
            put(match key.strip_prefix(PHOTO) { Some(id) => json!({ "key": key, "photo": id }), None => json!({ "key": key, "file": key }) });
        }
        if small { runs(&mut b.clone(), &mut |r| if let Some(file) = r["emoji"].as_str() { put(json!({ "key": file, "file": file, "small": true })); }); }
    }
    out
}

/// What the window gave: JPEG or PNG and nothing else, by its key
pub fn given(list: &Value) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let (mut out, mut all) = (BTreeMap::new(), 0);
    for p in list.as_array().into_iter().flatten().take(MOST) {
        let (Some(key), Some(text)) = (p["key"].as_str(), p["base64"].as_str()) else { continue };
        let bytes = STANDARD.decode(text).map_err(|e| format!("a picture: {e}"))?;
        all += bytes.len();
        if bytes.len() > MAX_ONE || all > MAX_ALL { return Err("The pictures in this page are too large for one file".into()); }
        if kind(&bytes).is_some() { out.insert(key.to_string(), bytes); }
    }
    Ok(out)
}
fn kind(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xff, 0xd8, 0xff]) { Some("image/jpeg") } else if b.starts_with(b"\x89PNG\r\n\x1a\n") { Some("image/png") } else { None }
}

/// Into the lines, for a web page: `src` where a picture stands
pub fn put(blocks: &mut [Value], given: &BTreeMap<String, Vec<u8>>) {
    let src = |key: &str| given.get(key).and_then(|b| Some(json!(format!("data:{};base64,{}", kind(b)?, STANDARD.encode(b)))));
    for b in blocks {
        if let Some(s) = b["picture"].as_str().and_then(src) { b["src"] = s; }
        if b.is_object() { runs(b, &mut |r| if let Some(s) = r["emoji"].as_str().and_then(src) { r["src"] = s; }); }
    }
}

/// Each picture and file of the page beside it (whole.rs): the files' places, and how many
/// photos of Photos stay behind. `mark` and what follows it is where one leads, until its
/// place among all is known
pub fn beside(blocks: &mut [Value], mark: &str, web: bool) -> (Vec<String>, usize) {
    let (mut files, mut photos) = (vec![], 0);
    let mut lead = |f: &str| { files.push(f.to_string()); json!(format!("{mark}f{}", hex::encode(f))) };
    for b in blocks {
        if let Some(f) = b["stored"].as_str().map(str::to_string) {
            let key = if b["picture"] == f.as_str() { "src" } else { "href" };
            b[key] = lead(&f);
        } else if b["type"] == "photo" { photos += 1; }
        if web && b.is_object() { runs(b, &mut |r| if let Some(f) = r["emoji"].as_str().map(str::to_string) { r["src"] = lead(&f); }); }
    }
    (files, photos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages_pdf::{export_pdf, Signs, With};

    const PIC: &str = ".commonty/pages/0123456789abcdef0123456789abcdef/f/0123456789abcdef/beach.jpg";
    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(vec![]);
        image::RgbImage::from_pixel(w, h, image::Rgb([20, 90, 160])).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }
    fn page() -> Vec<Value> {
        let mut b = vec![json!({ "type": "text", "text": "Before" }), json!({ "type": "file", "name": PIC }), json!({ "type": "photo", "photo": "p1" }),
            json!({ "type": "file", "name": PIC.replace("beach.jpg", "plan.pdf") }), json!({ "type": "text", "text": ":cat:", "spans": [{ "text": ":cat:", "marks": [], "emoji": "cat.png" }] })];
        for x in &mut b { if let Some(k) = of(x) { x["picture"] = json!(k); } }
        b
    }

    #[test]
    fn the_pictures_the_page_shows_are_asked_for_once() {
        let mut b = page();
        b.push(b[1].clone());
        let keys = |small| wanted(&b, small).iter().map(|p| p["key"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(keys(false), [PIC, "photo:p1"]);
        assert_eq!(keys(true), [PIC, "photo:p1", "cat.png"]);
    }

    #[test]
    fn a_web_page_holds_its_pictures_and_loads_nothing() {
        let mut b = page();
        let g = given(&json!([{ "key": PIC, "base64": STANDARD.encode(jpeg(4, 4)) }, { "key": "cat.png", "base64": STANDARD.encode(b"\x89PNG\r\n\x1a\nx") },
            { "key": "photo:p1", "base64": STANDARD.encode("<svg onload=alert(1)>") }])).unwrap();
        put(&mut b, &g);
        let t = crate::pages_md::export_html("T", &b);
        assert_eq!((t.matches("<img src=\"data:image/jpeg;base64,").count(), t.matches("<img src=\"data:image/png;base64,").count()), (1, 1), "{t}");
        assert!(t.contains("default-src 'none'; style-src 'unsafe-inline'; img-src data:") && !t.contains("svg") && t.contains("<p>Photo</p>") && t.contains("File: "));
        assert!(!crate::pages_md::export_html("T", &page()).contains("img"), "none given: none, and nothing may load");
        assert!(given(&json!([{ "key": "a", "base64": "?" }])).is_err());
    }

    // each at its own size, never wider or higher than the sheet, and once in the file
    #[test]
    fn a_pdf_has_the_pictures_in_their_places() {
        let mut b = page();
        b.push(b[1].clone());
        let mut signs = Signs::default();
        signs.picture(PIC, jpeg(1600, 1200));
        signs.picture("photo:p1", jpeg(100, 3000));
        signs.picture("not one", vec![1, 2, 3]);
        let pdf: String = export_pdf("T", &b, &With { own: &[], signs: &signs }).iter().map(|b| *b as char).collect();
        assert_eq!((pdf.matches("/P0 Do").count(), pdf.matches("/P1 Do").count(), pdf.matches("/Subtype /Image").count()), (2, 1, 2));
        assert!(pdf.contains("q 483.00 0 0 362.25 56.00 "), "as wide as the words");
        assert!(!pdf.contains("beach.jpg") && pdf.contains("plan.pdf"));
        for at in pdf.lines().filter(|l| l.contains(" cm /P")).map(|l| l.split(' ').filter_map(|x| x.parse::<f32>().ok()).collect::<Vec<_>>()) {
            assert!(at[0] <= 483.1 && at[5] >= 56.0 && at[5] + at[3] <= 786.1, "on the sheet: {at:?}");
        }
        assert!(pdf.matches("/Type /Page ").count() >= 3, "one too high for what is left goes on the next sheet");
        let none: String = export_pdf("T", &page(), &With { own: &[], signs: &Signs::default() }).iter().map(|b| *b as char).collect();
        assert!(none.contains("beach.jpg") && none.contains("(Photo) Tj") && !none.contains("/XObject"));
    }
}
