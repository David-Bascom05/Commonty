//! A test tool: the first bytes of a page's decoded content
use commonty_pdf::{Cancel, Document, Limits};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = Document::open(std::fs::read(&a[1]).unwrap(), Limits::default(), &Cancel::new()).unwrap();
    let pages = d.pages(&Cancel::new()).unwrap();
    let n: usize = a[2].parse().unwrap();
    if let Some(name) = a.get(4) {
        let res = d.dict_get(&pages[n - 1].dict, "Resources").unwrap();
        let xo = d.dict_get(res.as_dict().unwrap(), "XObject").unwrap();
        let obj = d.resolve(xo.as_dict().unwrap().get(&commonty_pdf::Name::new(name)).unwrap());
        if let commonty_pdf::Object::Stream(st) = &*obj { println!("dict: {:?}", st.dict); }
        let data = d.stream_data(&obj, &Cancel::new()).unwrap();
        println!("{}", String::from_utf8_lossy(&data[..data.len().min(1500)]));
        return;
    }
    let c = d.page_content(&pages[n - 1], &Cancel::new()).unwrap();
    let m: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1500);
    println!("{}", String::from_utf8_lossy(&c[..c.len().min(m)]));
}
