//! ~/Commonty in the file managers' places (files-drive.md, What it looks
//! like: Linux): a line in GTK's bookmarks (Nautilus, Files) and an entry
//! in KDE's places (Dolphin), each added once and taken off when the drive
//! is turned off. KDE's file is only changed when it exists: written new
//! it would stand in for KDE's own default places.
use std::path::{Path, PathBuf};

const TITLE: &str = "Commonty";

/// Where each list is, under the person's config and data folders
pub(crate) struct Places {
    pub gtk: PathBuf,
    pub kde: PathBuf,
}

impl Places {
    pub fn here() -> Option<Places> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"));
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".local/share"));
        Some(Places { gtk: config.join("gtk-3.0").join("bookmarks"), kde: data.join("user-places.xbel") })
    }
}

// a path as a file URI, each byte outside the safe set escaped
fn uri(p: &Path) -> String {
    let mut out = String::from("file://");
    for b in p.as_os_str().as_encoded_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn write(path: &Path, text: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| std::io::Error::other("no name"))?;
    commonty_storage::boxes::atomic_write(dir, name, text, None).map_err(|e| std::io::Error::other(e.to_string()))
}

// the GTK list as it is, byte for byte (a line need not be UTF-8); none
// yet only when there is no file, any other failure said and nothing written
fn read_gtk(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn first_word(line: &[u8]) -> &[u8] {
    line.split(|b| *b == b' ').next().unwrap_or_default()
}

/// The folder in both lists, once
pub(crate) fn add(places: &Places, folder: &Path) -> std::io::Result<()> {
    let u = uri(folder);
    let gtk = read_gtk(&places.gtk)?.unwrap_or_default();
    if !gtk.split(|b| *b == b'\n').any(|l| first_word(l) == u.as_bytes()) {
        let mut text = gtk;
        if !text.is_empty() && !text.ends_with(b"\n") {
            text.push(b'\n');
        }
        text.extend_from_slice(format!("{u} {TITLE}\n").as_bytes());
        write(&places.gtk, &text)?;
    }
    if let Ok(kde) = std::fs::read_to_string(&places.kde) {
        let href = format!("href=\"{u}\"");
        if !kde.contains(&href) {
            if let Some(end) = kde.rfind("</xbel>") {
                let entry = format!(
                    " <bookmark {href}>\n  <title>{TITLE}</title>\n  <info>\n   <metadata owner=\"http://freedesktop.org\">\n    <bookmark:icon name=\"folder-cloud\"/>\n   </metadata>\n   <metadata owner=\"http://www.kde.org\">\n    <ID>commonty-drive</ID>\n   </metadata>\n  </info>\n </bookmark>\n"
                );
                write(&places.kde, format!("{}{entry}{}", &kde[..end], &kde[end..]).as_bytes())?;
            }
        }
    }
    Ok(())
}

/// The folder off both lists, nothing else changed
pub(crate) fn remove(places: &Places, folder: &Path) -> std::io::Result<()> {
    let u = uri(folder);
    if let Some(gtk) = read_gtk(&places.gtk)? {
        let lines: Vec<&[u8]> = gtk.strip_suffix(b"\n").unwrap_or(&gtk).split(|b| *b == b'\n').collect();
        let kept: Vec<&[u8]> = lines.iter().copied().filter(|l| first_word(l) != u.as_bytes()).collect();
        if kept.len() != lines.len() {
            let mut text = kept.join(&b'\n');
            if !text.is_empty() {
                text.push(b'\n');
            }
            write(&places.gtk, &text)?;
        }
    }
    if let Ok(kde) = std::fs::read_to_string(&places.kde) {
        let href = format!("<bookmark href=\"{u}\">");
        if let Some(start) = kde.find(&href) {
            if let Some(len) = kde[start..].find("</bookmark>") {
                let mut end = start + len + "</bookmark>".len();
                if kde[end..].starts_with('\n') {
                    end += 1;
                }
                // the line's leading spaces go with it
                let begin = kde[..start].rfind('\n').map_or(start, |n| if kde[n + 1..start].trim().is_empty() { n + 1 } else { start });
                write(&places.kde, format!("{}{}", &kde[..begin], &kde[end..]).as_bytes())?;
            }
        }
    }
    Ok(())
}
