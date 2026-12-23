//! A help page: a Markdown file whose first lines are a small header marking it as user help.
//!
//! ```text
//! ---
//! help: true
//! title: Add a device
//! id: devices            (optional; defaults to the file's name without .md)
//! routine: settings.add-device-tour   (optional; what "Show me" starts)
//! covers: settings.devices, settings.add-device-tour   (optional; what the coverage check holds it to)
//! ---
//! ```
//!
//! The website's own docs (`docs/guide/*.md`, whose headers carry `title`, `section`, `order` and
//! `description`) are help by where they live; any other page is help only with `help: true`. The design
//! pages are neither and never enter the bundle (monty.md, Docs knowledge).

/// What the header said, and the page's text after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub section: String,
    pub description: String,
    /// The routine id "Show me" starts, as the manifest publishes it (checked in the Help manifest, not here).
    pub routine: Option<String>,
    /// Place and routine ids this page documents (`covers: settings.devices, git.add-repo-tour`), for the
    /// coverage check.
    pub covers: Vec<String>,
    pub body: String,
}

/// `Ok(None)` when the file is not marked as help; `Err` when it is but cannot be used (a bad id), so the
/// build fails instead of quietly dropping a help page.
pub fn parse_page(file_stem: &str, text: &str, in_guide: bool) -> Result<Option<Page>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return Ok(None);
    }
    let (mut help, mut title, mut id, mut routine) = (in_guide, None, None, None);
    let (mut section, mut description) = (String::new(), String::new());
    let mut covers: Vec<String> = Vec::new();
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
                "section" => section = v,
                "description" => description = v,
                "covers" => covers = v.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect(),
                "routine" => routine = Some(v).filter(|r| !r.is_empty()),
                _ => {}
            }
        }
    }
    if !closed || !help {
        return Ok(None);
    }
    let body = strip_placeholders(text.get(header_bytes.min(text.len())..).unwrap_or(""));
    let id = id.unwrap_or_else(|| file_stem.to_string());
    if !valid_id(&id) {
        return Err(format!("help page id {id:?} must be lower-case words of letters and digits joined by '-' (give `id:` in its header)"));
    }
    let title = title
        .filter(|t| !t.is_empty())
        .or_else(|| first_heading(&body))
        .unwrap_or_else(|| id.clone());
    Ok(Some(Page { id, title, section, description, routine, covers, body }))
}

/// Ids appear in links, in citations and in the Help place ids (`help.<id>`, which W2's validator holds to
/// lower-case words joined by `-`): lower-case letters, digits and `-` between them.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id.split('-').all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn first_heading(body: &str) -> Option<String> {
    body.lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// The website fills `{{name}}` with release values (file names, versions) when it renders; the bundle has
/// no release, so a placeholder reads as `<name>`, never as a literal `{{name}}`.
fn strip_placeholders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("}}") {
            Some(j) if after[..j].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => {
                out.push('<');
                out.push_str(&after[..j]);
                out.push('>');
                rest = &after[j + 2..];
            }
            _ => {
                out.push_str("{{");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
