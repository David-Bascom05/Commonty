//! The walk's PDF: lease.pdf in Files, four pages made here, behind the
//! viewer's own rules (`Sessions`). A save changes the open one alone:
//! storage is not here, pdf.rs's own test has it
use commonty_shared_pdf::{Sessions, Viewer};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

// the JPEG 2000 picture of `scans`, 37 by 29 grays
const JPX: &str = "ff4fff5100290000000000250000001d0000000000000000000000250000001d00000000000000000001070101ff52000c06040001000104043f01ff5c00074040484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e30ff90000a0000000003950001ff93ff9100040000df874358608af820c808120204808120204808ff920c6401bcb8092367c4386aea0d3b9512d92a0686ebff4ee37e83ce27e8f52f76ddbdbb9e0a8fde39903abc637a0a980679ec072fbeb1043dfcf26efad1642aac0058b1c4417e0cfa7c2920de8eb104b6d69431f328b5a4323270ca48f51dad264ce488e58a17a9db22a65c488e295eb5151e2014b6fb48b3e76b1e5d4f09a125d371436f51e9512bdcb9ce23d2a257aa257b895d561e413a0614b6880000800008000080a000000000000000000a000000000000000000a248049009201262b6dd5ff5d5ff2eaffaeae2aaff5557fd557fd5551557fd557fd557fd555127fb4ff69fed34b622d22d2d22d2d22d2d9aa5aa5a5aa5a5aa5a51aa5aa5a5aa5a5aa5a51b5daebb5d76bacab67788887888878888781ff0000f0000f0000f09ff00007800078000784ec0018003000615b6ff9100040001c7dbae36044d089219b8337066e0cfc32041b0a4114831886310c6218c430fb7686108c2118438387070e0e1ff921ce4c01852b6f428280486c29ce34b687989ca23ab3225abf2c2ca76271a1aa800000000000064abb51580400000000000000001a07b64abb50ccd9dab6376b54de26400000000000000000000000000000000000001ddddddd55555555555555492492a64000000000000000000000000000000000000012222222aaaaaaaaaaaaaab6db6aa64000000000000000000000000000000000000017777777fff7fff7fff7fff5b6db2646db5bc5c407761c827d2700c1a24b2c200a747440959b61b64e384906d0643c518ab87d33bd33e7b847d31320666bdb1320672dcd7b6ab8764ec001ec5531482744f3d34e2744f10986ab600000000000000000000000000000000020ff3fcff181fe7f9fe607f9fe7f987bde9b60000000000000000000000000000000002f3ccf33ccfcf33ccf33f3ccf33ccf6b5aab600000000000000000000000000000000020c330cc33c30cc330cf0c330cc33c94a5ab600000000000000000000000000000000020ff3fcff181fe7f9fe607f9fe7f987bde9b61ba5abe9de71ca03a56d3840748e8dc10863fac616150d676dc3a7a225f85fa7a2259d5fa7a2259d5f000000000000000000000000000000000000000000000002ff7fff7fff7ff55f0000000000000000000000000000000000000000000000020000000000002a5f0000000000000000000000000000000000000000000000020000000000002a5fffd9";

// the redacted PDF, made and not written yet
static MADE: Mutex<Option<Vec<u8>>> = Mutex::new(None);

fn sessions() -> &'static Sessions {
    static OPEN: OnceLock<Sessions> = OnceLock::new();
    OPEN.get_or_init(Sessions::new)
}

/// `n` pages that say "Page 1" and on, the last with a form of one line; on
/// the first a link to the last and one to the web, and a contents list
pub fn file(n: usize) -> Vec<u8> {
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /Outlines {1} 0 R /AcroForm << /Fields [{0} 0 R] /DA (/F1 12 Tf 0 g) >> >>", 4 + 2 * n, 7 + 2 * n),
        format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for i in 0..n {
        let text = format!("BT /F1 40 Tf 72 720 Td (Page {}) Tj ET", i + 1);
        let mut on = String::new();
        if i == 0 {
            on += &format!("{} 0 R {} 0 R ", 5 + 2 * n, 6 + 2 * n);
        }
        if i + 1 == n {
            on += &format!("{} 0 R", 4 + 2 * n);
        }
        let form = if on.is_empty() { on } else { format!(" /Annots [{on}]") };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R{form} >>", 5 + 2 * i));
        objects.push(format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()));
    }
    objects.push("<< /Type /Annot /Subtype /Widget /F 4 /FT /Tx /T (name) /TU (Full name) /Rect [72 600 300 624] >>".into());
    let last = 2 + 2 * n;
    objects.push(format!("<< /Type /Annot /Subtype /Link /Rect [72 640 200 660] /Dest [{last} 0 R /XYZ 0 700 0] >>"));
    objects.push("<< /Type /Annot /Subtype /Link /Rect [72 600 200 620] /A << /S /URI /URI (https://example.org/lease) >> >>".into());
    objects.push(format!("<< /First {} 0 R >>", 8 + 2 * n));
    objects.push(format!("<< /Title (Start) /Dest [4 0 R /Fit] /Next {} 0 R >>", 9 + 2 * n));
    objects.push(format!("<< /Title (Signing) /Dest [{last} 0 R /Fit] >>"));
    written(&objects)
}

fn written(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut rows = String::new();
    for (i, o) in objects.iter().enumerate() {
        rows += &format!("{:010} 00000 n \n", out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let (at, size) = (out.len(), objects.len() + 1);
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n{rows}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}

// a scanned page in each of the three ways scanners pack one: fax, JBIG2 and
// JPEG 2000 (from core/pdf's own tests, support/scans.txt)
fn scans() -> Vec<u8> {
    let pages = [
        (61, 24, "CCITTFaxDecode", "/K -1 /Columns 61 /Rows 24 /BlackIs1 true", "37903e99b4990fa167d11d18b5fffd3086c373f8e4dc42723db9a2b4d7c21bba878ce47c5da6105d6b42c45db2382421117f9a45c330c47b051111066c43532e32e4474094254ec58e50e19e969a39f33ee90223d09baa7bc27a5dc111db88ed975da1618d7f17111180080080"),
        (220, 90, "JBIG2Decode", "/JBIG2Globals 3 0 R", "0000000130000100000013000000dc0000005a0000000000000000000000000000020622000100000029000000dc0000005a0000000000000000000000000000099df2fb1b593ed120185cbf8d04761607ffac"),
        (37, 29, "JPXDecode", "", JPX),
    ];
    let words = "00000000000100000000c0000003fffdff02fefefe00000008000000082a8b5adcc825c7d78d0e3bae2f9da1e9347301f7bfad3f405073e23fc88c35768a2265670a79e8e27c0b408607f03f83fd2434e2bb527ae9b48757bcaea80f882bdf2b277f30d77f7d9717a277c489252b00d7a49475d36af1e6d7ff7c5cd304a66886e07d57d49580b79a3f3a84c64444c4b7e609d47b2a3ebb6362de62901e226f8e98ea0456bf10e010df5d5cf95bb0dc1f0b157dafc6e96eff1be499873975f6468ca94563ff05bed6c3ffac>";
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [4 0 R 7 0 R 10 0 R] /Count 3 /MediaBox [0 0 595 842] >>".into(),
        format!("<< /Filter /ASCIIHexDecode /Length {} >>\nstream\n{words}\nendstream", words.len()),
    ];
    let paint = "q 495 0 0 400 50 390 cm /Im Do Q";
    for (i, (w, h, filter, how, data)) in pages.into_iter().enumerate() {
        let n = 4 + 3 * i;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /XObject << /Im {} 0 R >> >> >>", n + 1, n + 2));
        objects.push(format!("<< /Length {} >>\nstream\n{paint}\nendstream", paint.len()));
        objects.push(format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter [/ASCIIHexDecode /{filter}] /DecodeParms [null << {how} >>] /Length {} >>\nstream\n{data}>\nendstream", data.len() + 1));
    }
    written(&objects)
}

/// How many pages were drawn since the walk began
static DRAWN: AtomicUsize = AtomicUsize::new(0);

pub fn open(name: &str) -> Result<Value, String> {
    let bytes = match name.rsplit('/').next() {
        Some("scans.pdf") => scans(),
        Some("long.pdf") => file(300),
        _ => file(4),
    };
    sessions().open(bytes, &commonty_pdf::Cancel::new()).map(|id| json!(id)).map_err(|e| e.to_string())
}

pub fn handle(action: &Value) -> Result<Value, String> {
    if action["do"] == "walk_drawn" {
        return Ok(json!(DRAWN.load(Ordering::SeqCst)));
    }
    // how many dots of a page are dark, as its picture for the window is
    // drawn: whether a picture has anything on it no page can tell
    if action["do"] == "walk_ink" {
        let n = |k: &str| action[k].as_u64().unwrap_or(99);
        let viewer = sessions().get(n("session")).ok_or("this PDF is not open")?;
        let page = viewer.document().pages(&commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        let page = page.get(n("page") as usize).ok_or("no such page")?;
        let drawn = viewer.document().render_page(page, 0.5, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!(drawn.data.as_chunks::<4>().0.iter().filter(|p| p[0] < 128).count()));
    }
    if action["do"] == "openLink" {
        let n = |k: &str| action[k].as_u64().unwrap_or(99) as usize;
        let to = action["session"].as_u64().and_then(|id| sessions().get(id)?.address(n("page"), n("index")));
        return to.map(|to| json!({ "opened": to })).ok_or_else(|| "no such link".into());
    }
    if action["do"] == "copy" {
        let open = action["session"].as_u64().is_some_and(|id| sessions().get(id).is_some());
        return if open { Ok(json!({ "saved": true })) } else { Err("this PDF is not open".into()) };
    }
    if action["do"] == "redact" || action["do"] == "redacted" {
        let id = action["session"].as_u64().ok_or("no session")?;
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if action["do"] == "redact" {
            let viewer = sessions().get(id).ok_or("this PDF is not open")?;
            let (bytes, left) = viewer.redacted(action, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
            *made = Some(bytes);
            return Ok(json!({ "left": left, "name": "lease (redacted).pdf" }));
        }
        let bytes = made.take().ok_or("nothing is redacted")?;
        if action["replace"] != true {
            return Ok(json!({ "name": "lease (redacted).pdf" }));
        }
        let new = Viewer::open(bytes, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        let pages = new.info().sizes();
        return Ok(json!({ "session": sessions().replace(id, new), "pages": pages, "beside": false }));
    }
    if action["do"] == "addable" {
        return Ok(json!(["Taxes 2026/lease.pdf", "Taxes 2026/receipt.pdf", "torn.pdf"]));
    }
    if action["do"] == "add" {
        if action["name"] == "torn.pdf" {
            return Err("“torn.pdf” cannot be added: this PDF is damaged.".into());
        }
        let id = sessions().open(file(2), &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "session": id, "pages": sessions().get(id).map(|v| v.info().sizes()) }));
    }
    if action["do"] == "extract" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let (_, what) = viewer.extracted(action, &sessions().guests(action).map_err(|e| e.to_string())?, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "name": format!("lease ({what}).pdf"), "signed": false }));
    }
    if action["do"] != "save" {
        return sessions().handle(action);
    }
    let id = action["session"].as_u64().ok_or("no session")?;
    let viewer = sessions().get(id).ok_or("this PDF is not open")?;
    let new = viewer.changed(action, &sessions().guests(action).map_err(|e| e.to_string())?, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
    let pages = new.info().sizes();
    Ok(json!({ "session": sessions().replace(id, new), "pages": pages, "beside": false }))
}

/// What the `pdf:` scheme answers in the walk, off the window's thread and a
/// few at a time as the app does
pub fn scheme(path: String, responder: tauri::UriSchemeResponder) {
    std::thread::spawn(move || {
        let _turn = crate::pdf::turn(|| true);
        DRAWN.fetch_add(1, Ordering::SeqCst);
        responder.respond(picture(&path));
    });
}

fn picture(path: &str) -> tauri::http::Response<Vec<u8>> {
    let mut it = path.trim_start_matches('/').split('/');
    let asked = (|| Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?)))();
    let png = asked.and_then(|(id, page, scale)| sessions().tile(id, page, scale, &commonty_pdf::Cancel::new()).ok());
    let mut r = tauri::http::Response::new(png.unwrap_or_default());
    if r.body().is_empty() {
        *r.status_mut() = tauri::http::StatusCode::NOT_FOUND;
    } else {
        r.headers_mut().insert("content-type", tauri::http::HeaderValue::from_static("image/png"));
    }
    r
}
