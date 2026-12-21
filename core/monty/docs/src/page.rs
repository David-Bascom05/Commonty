//! A help page: a Markdown file whose first lines are a small header marking it as user help.
//!
//! ```text
//! ---
//! help: true
//! title: Add a device
//! id: devices            (optional; defaults to the file's name without .md)
//! routine: settings.add-device-tour   (optional; what "Show me" starts)
//! ---
//! ```
//!
//! Pages without `help: true` (the design pages) never enter the bundle (monty.md, Docs knowledge).

/// What the header said, and the page's text after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub id: String,
    pub title: String,
    /// The routine id "Show me" starts, as the manifest publishes it (checked in the Help manifest, not here).
    pub routine: Option<String>,
    pub body: String,
}

/// `Ok(None)` when the file is not marked as help; `Err` when it is but cannot be used (a bad id), so the
/// build fails instead of quietly dropping a help page.
pub fn parse_page(file_stem: &str, text: &str) -> Result<Option<Page>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return Ok(None);
    }
    let (mut help, mut title, mut id, mut routine) = (false, None, None, None);
    let mut closed = false;
    let mut header_bytes = text.lines().next().map_or(0, str::len) + 1;
    for line in lines {
        header_bytes += line.len() + 1;
        let line = line.trim_end();
        if line == "---" {
            closed = true;
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim().to_string();
            match k.trim() {
                "help" => help = v == "true",
                "title" => title = Some(v),
                "id" => id = Some(v),
                "routine" => routine = Some(v).filter(|r| !r.is_empty()),
                _ => {}
            }
        }
    }
    if !closed || !help {
        return Ok(None);
    }
    let body = text.get(header_bytes.min(text.len())..).unwrap_or("").to_string();
    let id = id.unwrap_or_else(|| file_stem.to_string());
    if !valid_id(&id) {
        return Err(format!("help page id {id:?} must be lower-case letters, digits, '-', '.' or '_' (give `id:` in its header)"));
    }
    let title = title
        .filter(|t| !t.is_empty())
        .or_else(|| first_heading(&body))
        .unwrap_or_else(|| id.clone());
    Ok(Some(Page { id, title, routine, body }))
}

/// Ids appear in links and in citations: lower-case letters, digits, `-`, `.`, `_`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'_'))
}

fn first_heading(body: &str) -> Option<String> {
    body.lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}
