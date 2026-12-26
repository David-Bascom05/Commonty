//! The walk's PDF: lease.pdf in Files, four pages made here, behind the
//! viewer's own rules (`Sessions`). A save changes the open one alone:
//! storage is not here, pdf.rs's own test has it
use commonty_shared_pdf::{Sessions, Viewer};
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};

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

pub fn open() -> Result<Value, String> {
    sessions().open(file(4), &commonty_pdf::Cancel::new()).map(|id| json!(id)).map_err(|e| e.to_string())
}

pub fn handle(action: &Value) -> Result<Value, String> {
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

/// What the `pdf:` scheme answers in the walk
pub fn scheme(path: &str) -> tauri::http::Response<Vec<u8>> {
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
