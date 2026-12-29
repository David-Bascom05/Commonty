//! A link to a page, for people without Commonty (links.md, Pages): what
//! pages_given.rs gives, as the parts of a link.
use crate::PagesExt;
use commonty_app_device::device::Device;
use commonty_app_device::links::{stored, From, Want, WHOLE};
use serde_json::{json, Value};

/// The page's name for the lines it draws, beside `whole`, the Markdown one saves.
const LINES: &str = "lines";

/// `from`: `page/<id>`, that page alone; or `pages/<id>`, those inside it too.
pub(crate) fn linked(device: &Device, from: &[String]) -> Result<(String, Vec<Want>), String> {
    let [one] = from else { return Err("say which page".into()) };
    let (page, inside) = match one.split_once('/') {
        Some(("page", id)) => (id, false),
        Some(("pages", id)) => (id, true),
        _ => return Err("say which page".into()),
    };
    let shown = device.pages(&json!({ "do": "shown_outside", "page": page, "inside": inside }))?;
    if shown.is_null() {
        return Ok((String::new(), Vec::new()));
    }
    let title = shown["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Untitled").to_string();
    let blocks = shown["blocks"].as_array().cloned().unwrap_or_default();
    let text = crate::pages_md::export_markdown(&title, &blocks);
    let lines = serde_json::to_vec(&blocks).map_err(|e| e.to_string())?;
    // the same lines are the same bytes: named by them
    use sha2::Digest;
    let version: String = sha2::Sha256::digest([&lines[..], text.as_bytes()].concat()).iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("{}.md", title.replace(['/', '\\'], "_"));
    let size = text.len() as u64;
    let made = move |_: &Device| Ok(vec![(WHOLE.to_string(), text.clone().into_bytes()), (LINES.to_string(), lines.clone())]);
    let mut wants = vec![Want { name, version, thing: None, size, about: Value::Null, from: From::Made(Box::new(made)) }];
    // the files put into it; one that is not stored yet comes when it is
    let files: Vec<(String, String)> = shown["files"].as_array().into_iter().flatten()
        .filter_map(|f| Some((f["path"].as_str()?.to_string(), format!("files/{}", f["name"].as_str()?)))).collect();
    if !files.is_empty() {
        wants.extend(stored(device, &files)?);
    }
    Ok((title, wants))
}
