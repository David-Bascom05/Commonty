//! The PDF viewer's backend, shared by the apps (docs/design/pdf.md, The
//! viewer's door). It uses core (`commonty-pdf`) and nothing of any app or of
//! the device: it is handed what to show.
//!
//! The door is two things and no more:
//! - what an app does with it in Rust: [`Sessions::open`] with the bytes (the app
//!   got them its own way: from Files' storage, a mail's attachment, a page's
//!   embed) and the session id it gives back, which the app hands to its own
//!   window code, and [`Sessions::close`];
//! - what the window asks of it, one JSON action at a time, through the
//!   shell's single `pdf` command: [`Sessions::handle`].
//!
//! Opening is the app's, so an app decides what may be opened and by whom.
#![forbid(unsafe_code)]

use commonty_pdf::{Cancel, Document, Error, Limits};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// How many PDFs one window keeps open at once
pub const MAX_OPEN: usize = 8;

/// Why a PDF could not be shown: the window then shows the file card (name, size, a way to save it)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// not a PDF
    NotPdf,
    /// encrypted, and not with the empty password
    Encrypted,
    /// past a limit, or too broken to read: what it was
    Unreadable(String),
    /// the viewer already holds `MAX_OPEN` PDFs
    TooMany,
    /// stopped
    Stopped,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::NotPdf => write!(f, "This is not a PDF file."),
            Failure::Encrypted => write!(f, "This PDF is locked with a password."),
            Failure::Unreadable(why) => write!(f, "This PDF cannot be shown: {why}."),
            Failure::TooMany => write!(f, "Too many PDFs are open."),
            Failure::Stopped => write!(f, "Stopped."),
        }
    }
}

/// One page as the window lays it out: its size as shown, in points (1/72 inch)
#[derive(Clone, Debug, PartialEq)]
pub struct PageInfo {
    pub width: f64,
    pub height: f64,
}

/// What the window needs before it draws anything
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub title: Option<String>,
    pub pages: Vec<PageInfo>,
    /// things in the file that were not as they should be and were read round
    pub warnings: usize,
}

pub struct Viewer {
    doc: Document,
    info: Info,
}

impl Viewer {
    pub fn open(bytes: Vec<u8>, cancel: &Cancel) -> Result<Viewer, Failure> {
        let doc = Document::open(bytes, Limits::default(), cancel).map_err(|e| match e {
            Error::NotPdf => Failure::NotPdf,
            Error::Encrypted => Failure::Encrypted,
            Error::Cancelled => Failure::Stopped,
            e => Failure::Unreadable(e.to_string()),
        })?;
        let pages = doc.pages(cancel).map_err(|e| if e == Error::Cancelled { Failure::Stopped } else { Failure::Unreadable(e.to_string()) })?;
        let info = Info {
            title: doc.title(),
            pages: pages.iter().map(|p| { let (width, height) = p.size(); PageInfo { width, height } }).collect(),
            warnings: doc.warnings().len(),
        };
        Ok(Viewer { doc, info })
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }
}

/// The PDFs open in a window, by the id the app handed its window code
#[derive(Default)]
pub struct Sessions {
    next: Mutex<(u64, HashMap<u64, Arc<Viewer>>)>,
}

impl Sessions {
    pub fn new() -> Sessions {
        Sessions::default()
    }

    /// Reads `bytes` as a PDF and keeps it open; the id is what the app gives its window code
    pub fn open(&self, bytes: Vec<u8>, cancel: &Cancel) -> Result<u64, Failure> {
        if self.lock().1.len() >= MAX_OPEN {
            return Err(Failure::TooMany);
        }
        let v = Arc::new(Viewer::open(bytes, cancel)?);
        let mut g = self.lock();
        if g.1.len() >= MAX_OPEN {
            return Err(Failure::TooMany);
        }
        g.0 += 1;
        let id = g.0;
        g.1.insert(id, v);
        Ok(id)
    }

    pub fn close(&self, id: u64) {
        self.lock().1.remove(&id);
    }

    pub fn get(&self, id: u64) -> Option<Arc<Viewer>> {
        self.lock().1.get(&id).cloned()
    }

    /// Everything open dropped (a lock)
    pub fn close_all(&self) {
        self.lock().1.clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (u64, HashMap<u64, Arc<Viewer>>)> {
        self.next.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One action from the window (`{ "do": "info" | "close", "session": id }`)
    pub fn handle(&self, action: &Value) -> Result<Value, String> {
        let id = action["session"].as_u64().ok_or("no session")?;
        match action["do"].as_str() {
            Some("info") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let i = v.info();
                Ok(json!({
                    "title": i.title,
                    "pages": i.pages.iter().map(|p| json!({ "w": p.width, "h": p.height })).collect::<Vec<_>>(),
                    "warnings": i.warnings,
                }))
            }
            Some("close") => {
                self.close(id);
                Ok(json!({ "ok": true }))
            }
            _ => Err("unknown action".into()),
        }
    }
}
