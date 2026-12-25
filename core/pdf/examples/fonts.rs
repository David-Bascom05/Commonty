//! A test tool: lists the fonts of a PDF (subtype, name, encoding, what program they carry)
use commonty_pdf::{Cancel, Document, Limits, Object};
fn main() {
    let f = std::env::args().nth(1).unwrap();
    let d = Document::open(std::fs::read(&f).unwrap(), Limits::default(), &Cancel::new()).unwrap();
    let mut seen = 0;
    for l in d.located().collect::<Vec<_>>() {
        let Ok(o) = d.get(l.id) else { continue };
        let Object::Dict(fd) = &*o else { continue };
        if d.dict_get(fd, "Type").and_then(|t| t.as_name().map(|n| n == "Font")) != Some(true) { continue }
        let name = |k: &str| d.dict_get(fd, k).and_then(|o| o.as_name().and_then(|n| n.as_str().map(String::from))).unwrap_or_default();
        let enc = d.dict_get(fd, "Encoding").map(|e| match &*e { Object::Name(n) => n.as_str().unwrap_or("").to_string(), _ => "(dict/stream)".into() }).unwrap_or_default();
        let desc = d.dict_get(fd, "FontDescriptor").and_then(|x| x.as_dict().cloned()).or_else(|| d.dict_get(fd, "DescendantFonts").and_then(|a| a.as_array().and_then(|a| a.first().map(|x| d.resolve(x))).and_then(|x| x.as_dict().cloned()).and_then(|c| d.dict_get(&c, "FontDescriptor")).and_then(|x| x.as_dict().cloned())));
        let prog = desc.map(|x| ["FontFile", "FontFile2", "FontFile3"].iter().filter(|k| d.dict_get(&x, k).is_some()).map(|k| k.to_string()).collect::<Vec<_>>().join("+")).unwrap_or_default();
        let mut extra = String::new();
        if let Some(x) = d.dict_get(fd, "FontDescriptor").and_then(|x| x.as_dict().cloned()) {
            for k in ["FontFile", "FontFile2", "FontFile3"] {
                if let Some(ff) = d.dict_get(&x, k) {
                    if let Object::Stream(st) = &*ff {
                        let sub = d.dict_get(&st.dict, "Subtype").and_then(|o| o.as_name().and_then(|n| n.as_str().map(String::from))).unwrap_or_default();
                        let data = d.stream_data(&ff, &Cancel::new()).unwrap_or_default();
                        extra = format!(" {k} subtype={sub} len={} head={:02x?}", data.len(), &data[..data.len().min(4)]);
                    }
                }
            }
        }
        println!("{}\t{}\t{}\tenc={}\t{}{}", l.id.num, name("Subtype"), name("BaseFont"), enc, prog, extra);
        seen += 1;
    }
    if seen == 0 { println!("(no font dictionaries)"); }
}
