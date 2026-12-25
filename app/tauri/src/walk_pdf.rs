//! The walk's PDF: lease.pdf in Files, four pages made here, behind the
//! viewer's own rules (`Sessions`). A save changes the open one alone:
//! storage is not here, pdf.rs's own test has it
use commonty_shared_pdf::Sessions;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn sessions() -> &'static Sessions {
    static OPEN: OnceLock<Sessions> = OnceLock::new();
    OPEN.get_or_init(Sessions::new)
}

/// `n` pages that say "Page 1" and on, the last with a form of one line
pub fn file(n: usize) -> Vec<u8> {
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{0} 0 R] /DA (/F1 12 Tf 0 g) >> >>", 4 + 2 * n),
        format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for i in 0..n {
        let text = format!("BT /F1 40 Tf 72 720 Td (Page {}) Tj ET", i + 1);
        let form = if i + 1 == n { format!(" /Annots [{} 0 R]", 4 + 2 * n) } else { String::new() };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R{form} >>", 5 + 2 * i));
        objects.push(format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()));
    }
    objects.push("<< /Type /Annot /Subtype /Widget /F 4 /FT /Tx /T (name) /TU (Full name) /Rect [72 600 300 624] >>".into());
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
    if !matches!(action["do"].as_str(), Some("save" | "sign")) {
        return sessions().handle(action);
    }
    if action["do"] == "sign" && action["pin"].as_str().unwrap_or("").is_empty() {
        return Ok(json!({ "pin": true }));
    }
    let id = action["session"].as_u64().ok_or("no session")?;
    let viewer = sessions().get(id).ok_or("this PDF is not open")?;
    let stop = commonty_pdf::Cancel::new();
    let new = if action["do"] == "sign" {
        viewer.signed(action["name"].as_str().unwrap_or(""), 1_772_366_400, &[7; 32], &stop)
    } else {
        viewer.changed(action, &stop)
    }
    .map_err(|e| e.to_string())?;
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
