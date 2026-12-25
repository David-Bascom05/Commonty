use std::io::{BufRead, Write};
fn main() {
    let mut p = commonty_app_pages::pages::Pages::new([7; 32]);
    for l in std::io::stdin().lock().lines() {
        let a: serde_json::Value = serde_json::from_str(&l.unwrap()).unwrap();
        let r = if a["do"] == "theirs" { p.edited_elsewhere(a["page"].as_str().unwrap(), [9; 32], &a["edits"]).map(|_| serde_json::json!({})) } else { p.handle(&a) };
        println!("{}", match r { Ok(v) => serde_json::json!({ "ok": v }), Err(e) => serde_json::json!({ "err": e }) });
        std::io::stdout().flush().unwrap();
    }
}
