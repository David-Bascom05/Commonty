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

mod compare;

use commonty_pdf::{Cancel, Document, Error, Goal, Limits, Link, Places};
use commonty_pdf::layers::{Layers, Listed};
use commonty_pdf_edit::lines::{lines, width, Face, PAD};
pub use commonty_pdf_edit::SEAL_RANDOM;
use commonty_pdf::image::jpeg_of;
pub use commonty_pdf_edit::Sheets;
use commonty_pdf_edit::{Kept, Stays, link, Linked, parted, pictures, shift, sheets, attach, attached, attachment, detach, MOST_ATTACHED, album, MOST_ALBUM, blanks, is_blank, keep_layers, seen_part, flat, bared, details, tell, contents, Entry, To, crop, fields, fill, lighter, lock, unlock, Detail, has_form, has_sums, join, laid, make, mark, marks, is_damaged, mended, Lost, Letters, tall, totals, Made, Making, Of, may_delete, may_save, redact, retype, run, running, Running, Runs, save, pictured, stamped, typed, unmarked, words, Arrangement, Bounds, Change, Field, Figure, Kind, Mark, Photo, Placed, Refused, Shape, BOLD, FRAME};
use serde_json::{json, Value};
pub use commonty_pdf_edit::MOST_FILE as MOST_PICTURE;
use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};

/// Places on pages: each page (from 0), and a box on it as it is shown
pub type Boxes = Vec<(usize, Bounds)>;

/// The most pictures one open PDF is given before it is saved, and how many bytes they are together
const MOST_PHOTOS: usize = 100;
const PHOTOS_WEIGH: usize = 200 << 20;
/// How many PDFs one window keeps open at once
pub const MAX_OPEN: usize = 8;

/// Why a PDF could not be shown: the window then shows the file card (name, size, a way to save it)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// not a PDF
    NotPdf,
    /// encrypted, and the password given (none: the empty one) does not open it
    Encrypted,
    /// past a limit, or too broken to read: what it was
    Unreadable(String),
    /// the viewer already holds `MAX_OPEN` PDFs
    TooMany,
    /// stopped
    Stopped,
    /// the page took longer than it may
    TooSlow,
    /// a letter text on a page cannot have yet
    Letter(char),
    /// the library failed on this file (a bug, caught at the edge): the window shows the file card
    Crashed,
    /// it cannot be changed: why, for the person
    Fixed(&'static str),
    /// a page (from 0) cannot be redacted: why
    Page(usize, &'static str),
    /// the form on a page (from 0) cannot be made part of it: why
    Form(usize, &'static str),
    /// a page (from 0) that cannot be put on a sheet: why
    Sheet(usize, &'static str),
}

impl From<Refused> for Failure {
    fn from(r: Refused) -> Failure {
        match r {
            Refused::Damaged(_) => Failure::Fixed("This PDF is damaged, so it cannot be changed safely. Choose More, then Save a mended copy, and change that one."),
            Refused::Encrypted => Failure::Fixed("This PDF is locked in a way that cannot be kept when it changes. Choose More, then Save without the password, and change that one."),
            Refused::Unchanged => Failure::Fixed("Nothing was changed."),
            Refused::OtherFile => Failure::Fixed("These are not the pages of this PDF."),
            Refused::TooMuch => Failure::Fixed("That is more than one save takes."),
            Refused::OffPage => Failure::Fixed("A mark is not on its page."),
            Refused::NoRoom => Failure::Fixed("There is no room for so many words here. Make the text shorter."),
            Refused::Letter(c) => Failure::Letter(c),
            Refused::Cannot(_) => Failure::Fixed("This PDF cannot be redacted yet."),
            Refused::CannotOn(page, why) => Failure::Page(page, why),
            Refused::ReadBack(_) => Failure::Fixed("The changed PDF did not read back right, so it was not saved."),
            Refused::Pdf(Error::Cancelled) => Failure::Stopped,
            Refused::Pdf(e) => Failure::Unreadable(e.to_string()),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::NotPdf => write!(f, "This is not a PDF file."),
            Failure::Encrypted => write!(f, "This PDF is locked with a password."),
            Failure::Unreadable(why) => write!(f, "This PDF cannot be shown: {why}."),
            Failure::TooMany => write!(f, "Too many PDFs are open."),
            Failure::Stopped => write!(f, "Stopped."),
            Failure::TooSlow => write!(f, "This page takes too long to draw."),
            Failure::Letter(c) => write!(f, "“{c}” cannot be written on a page yet. Letters of Western Europe can."),
            Failure::Crashed => write!(f, "This PDF could not be shown."),
            Failure::Fixed(why) => write!(f, "{why}"),
            Failure::Page(n, why) => write!(f, "Page {} cannot be redacted yet: {why}.", n + 1),
            Failure::Form(n, why) => write!(f, "The form on page {} cannot be fixed: {why}.", n + 1),
            Failure::Sheet(n, why) => write!(f, "Page {} cannot be put on a sheet: {why}.", n + 1),
        }
    }
}

/// One page as the window lays it out: its size as shown, in points (1/72 inch)
#[derive(Clone, Debug, PartialEq)]
pub struct PageInfo {
    pub width: f64,
    pub height: f64,
    /// there is more of it than shows
    pub cut: bool,
    /// how many times 1/72 inch a point of it is (`/UserUnit`, for very large sheets): 1 but for few
    pub unit: f64,
}

/// What the window needs before it draws anything
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub title: Option<String>,
    pub pages: Vec<PageInfo>,
    /// things in the file that were not as they should be and were read round
    pub warnings: usize,
}

impl Info {
    /// The pages' sizes as the window reads them
    pub fn sizes(&self) -> Value {
        let size = |p: &PageInfo| {
            let mut size = json!({ "w": p.width, "h": p.height });
            if p.cut {
                size["cut"] = json!(true);
            }
            if p.unit != 1.0 {
                size["unit"] = json!(p.unit);
            }
            size
        };
        self.pages.iter().map(size).collect()
    }
}

// what a page makes of its points; one that is no size at all is as if it were not there
fn unit(doc: &Document, page: &commonty_pdf::Page) -> f64 {
    let said = page.dict.get(&commonty_pdf::Name::new("UserUnit")).and_then(|u| doc.resolve(u).as_f64());
    said.filter(|u| u.is_finite() && *u > 0.0 && *u <= 75_000.0).unwrap_or(1.0)
}

// a page's PNG
type Picture = Result<Vec<u8>, Failure>;

/// A picture of a page the window asks for
#[derive(Clone, Debug, PartialEq)]
pub enum Which {
    /// the first page's, begun as the file was opened
    Begun,
    /// a page, from 0, and its scale, without the marks: the window draws those over it
    Page(usize, f64),
    /// the same without these marks too, by their places: they are being changed, and are in the page's picture else
    Bare(usize, f64, Vec<usize>),
    /// the same with its marks, for paper and wherever the window draws none
    Whole(usize, f64),
    /// a picture put on that page, by its place among the page's annotations
    Mark(usize, usize),
    /// a picture chosen and not saved yet (`Viewer::hold`)
    Photo(usize),
}

/// What an address of the shell's `pdf:` scheme asks for: "/<session>/<page>/<scale>", the same and
/// "/whole" or "/bare/<place>-<place>", "/<session>/<page>/mark<place>", "/<session>/photo/<which>", or "/<session>/begun"
pub fn asked(path: &str) -> Option<(u64, Which)> {
    let (id, which) = path.trim_start_matches('/').split_once('/')?;
    let which = if which == "begun" { Which::Begun } else {
        let (page, scale) = which.split_once('/')?;
        if page == "photo" {
            return Some((id.parse().ok()?, Which::Photo(scale.parse().ok()?)));
        }
        let page = page.parse().ok()?;
        if let Some(at) = scale.strip_prefix("mark") {
            return Some((id.parse().ok()?, Which::Mark(page, at.parse().ok()?)));
        }
        if let Some((scale, gone)) = scale.split_once("/bare/") {
            let gone = gone.split('-').map(str::parse).collect::<Result<Vec<usize>, _>>().ok().filter(|g| g.len() <= MOST_BARE)?;
            return Some((id.parse().ok()?, Which::Bare(page, scale.parse().ok()?, gone)));
        }
        match scale.strip_suffix("/whole") {
            Some(scale) => Which::Whole(page, scale.parse().ok()?),
            None => Which::Page(page, scale.parse().ok()?),
        }
    };
    Some((id.parse().ok()?, which))
}

// the scale the window will ask for (`scaleFor` in app/web/shared/pdf/pdf.js)
fn first_scale(p: &commonty_pdf::Page, (wide, dots): (f64, f64)) -> Option<f64> {
    // before `min` and `max`, which pass over what is no number
    if !wide.is_finite() || !dots.is_finite() {
        return None;
    }
    let (w, h) = p.size();
    let across = (wide - 32.0).min(w * 1.5);
    let most = (16e6 / (w * h)).sqrt().min(8.0);
    let scale = (across * dots / w / 0.25).round().min((most / 0.25).floor()).max(1.0) * 0.25;
    (across > 0.0 && dots > 0.0 && scale.is_finite()).then_some(scale)
}

pub struct Viewer {
    doc: Document,
    pages: Vec<commonty_pdf::Page>,
    info: Info,
    /// where its links go, read at the first that is asked for
    places: OnceLock<Places>,
    // the first page's picture, begun as the file was opened
    begun: Mutex<Option<Receiver<Picture>>>,
    // the pictures chosen for it, which a save puts in
    photos: Mutex<Vec<Arc<Photo>>>,
}

/// One line of a page's text, where it is on the page as shown (points from the top left)
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    pub text: String,
    pub bounds: [f64; 4],
}

/// Where a search found its words
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: usize,
    pub line: usize,
    pub text: String,
    /// where the line is, as `TextLine` has it
    pub bounds: [f64; 4],
}

// how often one save may put the same page in, and other PDFs beside
const MOST_COPIES: usize = 100;
/// The most hits a search gives, and the longest query it takes
pub const MAX_HITS: usize = 500;
// the marks one picture of a page leaves out
const MOST_BARE: usize = 5000;
pub const MAX_QUERY: usize = 200;
/// How long one go of a search takes, but for the page it is at
const SEARCH_MS: u128 = 20;

impl Viewer {
    pub fn open(bytes: Vec<u8>, cancel: &Cancel) -> Result<Viewer, Failure> {
        Viewer::open_with(bytes, "", cancel)
    }

    /// The same of a file that wants a password. It is not kept
    pub fn open_with(bytes: impl Into<Arc<Vec<u8>>>, password: &str, cancel: &Cancel) -> Result<Viewer, Failure> {
        let doc = Document::open_with(bytes, password, Limits::default(), cancel).map_err(|e| match e {
            Error::NotPdf => Failure::NotPdf,
            Error::Encrypted => Failure::Encrypted,
            Error::Cancelled => Failure::Stopped,
            Error::Limit("file size") => Failure::Fixed("This PDF is larger than 256 MB, the most that can be shown."),
            e => Failure::Unreadable(e.to_string()),
        })?;
        Viewer::of(doc, cancel)
    }

    /// What was made of this one, from its bytes: one with a password is opened as this one was, without asking again
    pub fn made(&self, bytes: Vec<u8>, cancel: &Cancel) -> Result<Viewer, Failure> {
        Viewer::of(self.doc.changed(bytes, cancel).map_err(|e| Failure::Unreadable(e.to_string()))?, cancel)
    }

    /// Whether it has a lock, whatever password opens it
    pub fn has_lock(&self) -> bool {
        self.doc.has_lock()
    }

    fn of(doc: Document, cancel: &Cancel) -> Result<Viewer, Failure> {
        let pages = doc.pages(cancel).map_err(|e| if e == Error::Cancelled { Failure::Stopped } else { Failure::Unreadable(e.to_string()) })?;
        let info = Info {
            title: doc.title(),
            pages: pages.iter().map(|p| { let (width, height) = p.size(); PageInfo { width, height, cut: p.crop_box != p.media_box, unit: unit(&doc, p) } }).collect(),
            warnings: doc.warnings().len(),
        };
        Ok(Viewer { doc, pages, info, places: OnceLock::new(), begun: Mutex::new(None), photos: Mutex::default() })
    }

    /// The lines of page `n` (counted from 0), as the window lays them over the picture of the page
    pub fn text(&self, n: usize, cancel: &Cancel) -> Result<Vec<TextLine>, Failure> {
        let page = self.pages.get(n).ok_or_else(|| Failure::Unreadable("no such page".into()))?;
        let t = self.doc.page_text(page, cancel).map_err(|e| if e == Error::Cancelled { Failure::Stopped } else { Failure::Unreadable(e.to_string()) })?;
        Ok(t.lines().into_iter().map(|l| TextLine { bounds: l.view_box(page), text: l.text }).collect())
    }

    /// The lines that hold `query` (every word of it, in any case) from page `from` on, page by page, as far as
    /// `SEARCH_MS` or `MAX_HITS` goes, and the page to go on from: none when the last was looked through.
    /// Then how many of the pages have no text at all, as a scan has none.
    /// A search of hundreds of pages is many of these, so that the first match is not kept waiting for the last
    pub fn search(&self, query: &str, from: usize, cancel: &Cancel) -> Result<(Vec<Hit>, Option<usize>, usize), Failure> {
        let words: Vec<String> = query.chars().take(MAX_QUERY).collect::<String>().split_whitespace().map(str::to_lowercase).collect();
        let (mut hits, mut mute) = (vec![], 0);
        if words.is_empty() {
            return Ok((hits, None, mute));
        }
        let begun = std::time::Instant::now();
        for n in from..self.pages.len() {
            if n > from && (hits.len() >= MAX_HITS || begun.elapsed().as_millis() >= SEARCH_MS) {
                return Ok((hits, Some(n), mute));
            }
            let lines = self.text(n, cancel)?;
            mute += usize::from(lines.is_empty());
            for (i, l) in lines.into_iter().enumerate() {
                let low = l.text.to_lowercase();
                if words.iter().all(|w| low.contains(w.as_str())) {
                    hits.push(Hit { page: n, line: i, text: l.text, bounds: l.bounds });
                }
            }
        }
        Ok((hits, None, mute))
    }

    /// The first page's picture for a window `room` wide, in its own dots and how many of the screen's each has:
    /// what is given back draws it, on a thread of the caller's, while the window is still being told of the
    /// file. It is asked for as `Which::Begun`. None: the window has not said how wide it is
    pub fn begin(self: &Arc<Self>, room: Option<(f64, f64)>) -> Option<impl FnOnce() + Send + 'static> {
        let scale = first_scale(self.pages.first()?, room?)?;
        let (tx, rx) = std::sync::mpsc::channel();
        *self.begun.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx);
        let me = self.clone();
        // nobody waits for it any more: the file was closed
        Some(move || drop(tx.send(me.tile(0, scale, &Cancel::new()))))
    }

    /// The picture the window asks for (`asked`)
    pub fn picture(&self, which: Which, stop: &Cancel) -> Result<Vec<u8>, Failure> {
        match which {
            Which::Begun => self.begun(),
            Which::Page(n, scale) => self.tile(n, scale, stop),
            Which::Bare(n, scale, gone) => self.drawn(n, scale, self.doc.limits().page_ms, Some(&gone), stop),
            Which::Whole(n, scale) => self.drawn(n, scale, self.doc.limits().page_ms, None, stop),
            Which::Mark(n, at) => self.within(self.doc.limits().page_ms, stop, |work| {
                let page = self.pages.get(n).ok_or(Refused::OtherFile)?;
                Ok(pictured(&self.doc, page, at, work)?)
            }),
            Which::Photo(at) => self.photos().get(at).map(|p| p.seen().to_vec()).ok_or(Failure::Fixed("no such picture")),
        }
    }

    fn photos(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Photo>>> {
        self.photos.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A picture file for a page of this PDF, kept until this is closed or saved: which one it is, for a mark of the
    /// kind "picture", and its size in dots
    pub fn hold(&self, file: &[u8], cancel: &Cancel) -> Result<Value, Failure> {
        let read = std::panic::AssertUnwindSafe(|| Photo::read(file, cancel));
        let photo = std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::Cannot(why) => Failure::Fixed(why),
            e => e.into(),
        })?;
        let mut all = self.photos();
        if all.len() >= MOST_PHOTOS || all.iter().map(|p| p.weight()).sum::<usize>() + photo.weight() > PHOTOS_WEIGH {
            return Err(Failure::Fixed("Save first: no more pictures fit into one save."));
        }
        let (w, h) = photo.size();
        all.push(Arc::new(photo));
        Ok(json!({ "picture": all.len() - 1, "w": w, "h": h }))
    }

    /// The picture `begin` began, once: waited for if it is still being drawn
    fn begun(&self) -> Result<Vec<u8>, Failure> {
        let rx = self.begun.lock().unwrap_or_else(|e| e.into_inner()).take();
        rx.and_then(|rx| rx.recv().ok()).unwrap_or(Err(Failure::Fixed("no picture was begun")))
    }

    /// Page `n` (from 0) drawn at `scale` pixels per point as a PNG. It runs on the caller's thread, which is
    /// meant to be a worker, never the window's; a watchdog stops it after `Limits::page_ms` (or when `stop`
    /// is stopped), and a panic inside the library ends in `Failure::Crashed` and nothing worse.
    pub fn tile(&self, n: usize, scale: f64, stop: &Cancel) -> Result<Vec<u8>, Failure> {
        self.tile_within(n, scale, self.doc.limits().page_ms, stop)
    }

    pub fn tile_within(&self, n: usize, scale: f64, ms: u64, stop: &Cancel) -> Result<Vec<u8>, Failure> {
        self.drawn(n, scale, ms, Some(&[]), stop)
    }

    // `without`: the marks left out beside those the window draws, or none at all
    fn drawn(&self, n: usize, scale: f64, ms: u64, without: Option<&[usize]>, stop: &Cancel) -> Result<Vec<u8>, Failure> {
        if stop.stopped() {
            return Err(Failure::Stopped);
        }
        let page = self.pages.get(n).ok_or_else(|| Failure::Unreadable("no such page".into()))?;
        // asked for no more than the library will draw: a few times the page's own size
        let scale = if scale.is_finite() { scale.clamp(0.05, 8.0) } else { 1.0 };
        self.within(ms, stop, |work| {
            // the marks the window draws over it are not in the picture too
            let bare = without.map(|gone| unmarked(&self.doc, page, gone));
            Ok(self.doc.render_page(bare.as_ref().unwrap_or(page), scale, work).and_then(|b| b.to_png()).map_err(Refused::Pdf)?)
        })
    }

    /// A page as a picture to keep, PNG or JPEG, with so many dots to the inch, and everything on it
    pub fn as_picture(&self, n: usize, dots: f64, jpeg: bool, stop: &Cancel) -> Result<Vec<u8>, Failure> {
        let page = self.pages.get(n).ok_or(Refused::OtherFile)?;
        if !(36.0..=600.0).contains(&dots) {
            return Err(Refused::TooMuch.into());
        }
        // a very large page in as many dots as are drawn at all
        let (w, h) = page.size();
        let most = (self.doc.limits().raster_pixels as f64 * 0.9 / (w * h).max(1.0)).sqrt();
        self.within(self.doc.limits().page_ms * 4, stop, |work| {
            let map = self.doc.render_page(page, (dots / 72.0).min(most), work).map_err(Refused::Pdf)?;
            if !jpeg {
                return Ok(map.to_small_png().map_err(Refused::Pdf)?);
            }
            let rgb: Vec<u8> = map.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            jpeg_of(&rgb, map.width, map.height, 3, 90).ok_or(Failure::Fixed("The picture could not be made."))
        })
    }

    // what `draw` makes, stopped after `ms`, or when `stop` is
    fn within(&self, ms: u64, stop: &Cancel, draw: impl FnOnce(&Cancel) -> Picture) -> Picture {
        let work = Cancel::new();
        let (done, rx) = std::sync::mpsc::channel::<()>();
        let timed_out = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let dog = {
            let (work, stop, flag) = (work.clone(), stop.clone(), timed_out.clone());
            std::thread::spawn(move || {
                let step = std::time::Duration::from_millis(5);
                let start = std::time::Instant::now();
                loop {
                    match rx.recv_timeout(step) {
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if stop.stopped() {
                                work.stop();
                                return;
                            }
                            if start.elapsed().as_millis() as u64 >= ms {
                                flag.store(true, std::sync::atomic::Ordering::Relaxed);
                                work.stop();
                                return;
                            }
                        }
                        _ => return,
                    }
                }
            })
        };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw(&work)));
        let _ = done.send(());
        let _ = dog.join();
        match out {
            Err(_) => Err(Failure::Crashed),
            Ok(Ok(png)) => Ok(png),
            Ok(Err(Failure::Stopped)) => Err(if timed_out.load(std::sync::atomic::Ordering::Relaxed) { Failure::TooSlow } else { Failure::Stopped }),
            Ok(Err(e)) => Err(e),
        }
    }

    /// Whether its pages can be changed and saved, asked before the person begins
    pub fn may_arrange(&self, cancel: &Cancel) -> Result<(), Failure> {
        let ask = std::panic::AssertUnwindSafe(|| may_save(&self.doc, cancel));
        Ok(std::panic::catch_unwind(ask).map_err(|_| Failure::Crashed)??)
    }

    /// Whether a page can be taken out of it, and whether that breaks a signature
    pub fn may_delete(&self, cancel: &Cancel) -> Result<bool, Failure> {
        let ask = std::panic::AssertUnwindSafe(|| may_delete(&self.doc, cancel));
        Ok(std::panic::catch_unwind(ask).map_err(|_| Failure::Crashed)??)
    }

    /// This PDF with only `pages`, in their order and turned so: read back
    /// already, its bytes in `document().data()`. This one stays as it is
    pub fn arranged(&self, pages: Vec<Placed>, cancel: &Cancel) -> Result<Viewer, Failure> {
        let to = Arrangement::placed(self.pages.len(), pages).ok_or(Refused::OtherFile)?;
        let make = std::panic::AssertUnwindSafe(|| save(&self.doc, &to, cancel));
        Viewer::of(std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??, cancel)
    }

    /// Its pages and others, as the window placed them: a page with `"from"` is the PDF's open under that id, one with
    /// `"copy"` is one of its own once more, and one with `"blank"` (`[width, height]`) is empty
    fn mixed(&self, pages: &Value, guests: &Guests, cancel: &Cancel) -> Result<Viewer, Failure> {
        #[derive(PartialEq)]
        enum Whose {
            Guest(u64),
            Own,
            Blank,
        }
        // what comes after the own pages, PDF by PDF. One gives each of its pages once: a second time is one more
        let mut order: Vec<(Whose, Vec<usize>)> = vec![];
        let mut sizes = vec![];
        let mut places = vec![];
        for v in pages.as_array().ok_or(Refused::OtherFile)? {
            let quarters = v["turn"].as_u64().and_then(|n| u8::try_from(n).ok()).ok_or(Refused::OtherFile)?;
            let page = if v["blank"].is_null() { v["page"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or(Refused::OtherFile)? } else {
                let size: (f64, f64) = serde_json::from_value(v["blank"].clone()).map_err(|_| Refused::OtherFile)?;
                sizes.push(size);
                sizes.len() - 1
            };
            let whose = match v["from"].as_u64() {
                _ if !v["blank"].is_null() => Whose::Blank,
                Some(id) => Whose::Guest(id),
                None if v["copy"] == true => Whose::Own,
                None if page < self.pages.len() => { places.push((None, page, quarters)); continue; }
                None => return Err(Refused::OtherFile.into()),
            };
            let nth = order.iter().position(|(w, which)| *w == whose && !which.contains(&page)).unwrap_or_else(|| {
                order.push((whose, vec![]));
                order.len() - 1
            });
            order[nth].1.push(page);
            places.push((Some(nth), order[nth].1.len() - 1, quarters));
        }
        if order.len() > MOST_COPIES {
            return Err(Refused::TooMuch.into());
        }
        let empty = if sizes.is_empty() { None } else { Some(blanks(&sizes, cancel)?) };
        let others: Vec<(&Document, Vec<usize>)> = order.iter().map(|(whose, which)| Some((match whose {
            Whose::Guest(id) => &guests.get(id)?.doc,
            Whose::Own => &self.doc,
            Whose::Blank => empty.as_ref()?,
        }, which.clone()))).collect::<Option<_>>().ok_or(Refused::OtherFile)?;
        let begins: Vec<usize> = others.iter().scan(self.pages.len(), |at, (_, w)| { let here = *at; *at += w.len(); Some(here) }).collect();
        let to = places.into_iter().map(|(nth, n, quarters)| Placed { page: nth.map_or(n, |i| begins[i] + n), quarters }).collect();
        let count = self.pages.len() + others.iter().map(|(_, w)| w.len()).sum::<usize>();
        let to = Arrangement::placed(count, to).ok_or(Refused::OtherFile)?;
        let make = std::panic::AssertUnwindSafe(|| {
            let all = join(&self.doc, &others, cancel)?;
            match save(&all, &to, cancel) {
                // they stay where they came
                Err(Refused::Unchanged) => Ok(all),
                done => done,
            }
        });
        Viewer::of(std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??, cancel)
    }

    /// Some of this PDF's pages (`"pages"`, see `placed`) as a PDF of their own,
    /// and which they are, for its name: "page 3", "pages 2 to 4", "3 pages"
    pub fn extracted(&self, action: &Value, guests: &Guests, cancel: &Cancel) -> Result<(Viewer, String), Failure> {
        if more(&action["pages"]) {
            let new = self.mixed(&action["pages"], guests, cancel)?;
            let what = match new.pages.len() { 1 => "1 page".into(), n => format!("{n} pages") };
            return Ok((new, what));
        }
        let pages = placed(&action["pages"]).filter(|p| p.len() < self.pages.len()).ok_or(Refused::OtherFile)?;
        let what = match &pages[..] {
            [one] => format!("page {}", one.page + 1),
            [a, .., b] if pages.windows(2).all(|w| w[1].page == w[0].page + 1) => format!("pages {} to {}", a.page + 1, b.page + 1),
            _ => format!("{} pages", pages.len()),
        };
        Ok((self.arranged(pages, cancel)?, what))
    }

    /// Whether this PDF is signed; one that cannot be read through is not said to be
    pub fn signed(&self, cancel: &Cancel) -> bool {
        self.may_delete(cancel).unwrap_or(false)
    }

    /// This PDF as the window asks to save it: its pages (`"pages"`, see
    /// `placed`), marks put on and taken off (`"marks"`, see `marked`), or a
    /// form filled in (`"fields"`: `[[of, value]]`, see `fields`), or lines of its
    /// own text changed (`"lines"`: `[[page, line, text]]`, see `typed`), or pages
    /// cropped (`"crop"`: `[[page, box]]`, or null for all of the page), or fields of a
    /// form put on (`"make"`, see `making`) and taken off (`"off"`, their numbers), or with the letters of some it has
    /// changed (`"letters"`: `[[of, letters]]`, see `lettered`), or
    /// links (`"links"`, see `linked`)
    pub fn changed(&self, action: &Value, guests: &Guests, cancel: &Cancel) -> Result<Viewer, Failure> {
        if !action["fields"].is_null() {
            let values: Vec<(u32, String)> = serde_json::from_value(action["fields"].clone()).map_err(|_| Refused::OtherFile)?;
            let make = std::panic::AssertUnwindSafe(|| fill(&self.doc, &values, cancel));
            return Viewer::of(std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??, cancel);
        }
        if !action["make"].is_null() {
            let off: Vec<u32> = serde_json::from_value(action["off"].clone()).map_err(|_| Refused::OtherFile)?;
            let on = action["make"].as_array().and_then(|a| a.iter().map(making).collect::<Option<Vec<Made>>>()).ok_or(Refused::OtherFile)?;
            let letters = match &action["letters"] {
                Value::Null => vec![],
                l => l.as_array().and_then(|a| a.iter().map(|l| Some((u32::try_from(l[0].as_u64()?).ok()?, lettered(&l[1])?))).collect::<Option<Vec<_>>>()).ok_or(Refused::OtherFile)?,
            };
            let make = std::panic::AssertUnwindSafe(|| make(&self.doc, &on, &off, &letters, cancel));
            let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
                Refused::Cannot(_) => Failure::Fixed("This PDF is signed. Changing its form would break the signature."),
                e => e.into(),
            })?;
            return Viewer::of(new, cancel);
        }
        if !action["lines"].is_null() {
            return self.retyped(&action["lines"], cancel);
        }
        if !action["shift"].is_null() {
            return self.shifted(&action["shift"], cancel);
        }
        if action["layers"] == true {
            let make = std::panic::AssertUnwindSafe(|| keep_layers(&self.doc, cancel));
            return Viewer::of(std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??, cancel);
        }
        if !action["crop"].is_null() {
            let pages: Vec<(usize, Option<Bounds>)> = serde_json::from_value(action["crop"].clone()).map_err(|_| Refused::OtherFile)?;
            let make = std::panic::AssertUnwindSafe(|| crop(&self.doc, &pages, cancel));
            let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
                Refused::OffPage => Failure::Fixed("What is left of a page is too small."),
                e => e.into(),
            })?;
            return Viewer::of(new, cancel);
        }
        if !action["links"].is_null() {
            let all = action["links"].as_array().and_then(|a| a.iter().map(linked).collect::<Option<Vec<_>>>()).ok_or(Failure::Fixed("One of the links goes nowhere. Write its address again, or pick a page."))?;
            let make = std::panic::AssertUnwindSafe(|| link(&self.doc, &all, cancel));
            let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
                Refused::OffPage => Failure::Fixed("A link is too small, or not on its page."),
                e => e.into(),
            })?;
            return Viewer::of(new, cancel);
        }
        if let Some(which) = runs(&action["run"]) {
            return self.run(which, &action["run"], cancel);
        }
        if !action["detach"].is_null() {
            let n = action["detach"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or(Refused::OtherFile)?;
            let make = std::panic::AssertUnwindSafe(|| detach(&self.doc, n, cancel));
            let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
                Refused::Cannot("it is signed") => Failure::Fixed("This PDF is signed. Removing a file would break the signature."),
                Refused::Cannot(_) => Failure::Fixed("Something else in this PDF uses this file."),
                e => e.into(),
            })?;
            return Viewer::of(new, cancel);
        }
        if !action["details"].is_null() {
            let to: [String; 4] = serde_json::from_value(action["details"].clone()).map_err(|_| Refused::OtherFile)?;
            let make = std::panic::AssertUnwindSafe(|| tell(&self.doc, &to, cancel));
            let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
                Refused::Cannot(_) => Failure::Fixed("This PDF is signed. Changing its details would break the signature."),
                e => e.into(),
            })?;
            return Viewer::of(new, cancel);
        }
        if !action["contents"].is_null() {
            let to = action["contents"].as_array().and_then(|a| a.iter().map(entry).collect::<Option<Vec<Entry>>>()).ok_or(Refused::OtherFile)?;
            let make = std::panic::AssertUnwindSafe(|| contents(&self.doc, &to, cancel));
            let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
                Refused::Cannot(_) => Failure::Fixed("The contents list of this PDF is too long to be changed."),
                e => e.into(),
            })?;
            return Viewer::of(new, cancel);
        }
        if action["marks"].is_null() {
            if more(&action["pages"]) {
                return self.mixed(&action["pages"], guests, cancel);
            }
            return self.arranged(placed(&action["pages"]).ok_or(Refused::OtherFile)?, cancel);
        }
        let changes = marked(&action["marks"], &self.photos()).ok_or(Refused::OtherFile)?;
        let make = std::panic::AssertUnwindSafe(|| mark(&self.doc, &changes, cancel));
        Viewer::of(std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??, cancel)
    }

    /// This PDF with numbers, words or a watermark over its pages, or without: `{ "kind", "text", .. }`, no `"text"` takes them off.
    /// A watermark may be a `"picture"`, one held (`hold`), in the place of words
    fn run(&self, which: Runs, to: &Value, cancel: &Cancel) -> Result<Viewer, Failure> {
        let whole = |k: &str| to[k].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or(Refused::TooMuch);
        let photo = to["picture"].as_u64().map(|n| self.photos().get(n as usize).cloned().ok_or(Refused::OtherFile)).transpose()?;
        let what = match (to["text"].as_str(), which) {
            (None, Runs::Watermark) if photo.is_some() => photo.map(|photo| Running::Picture { photo }),
            (None, _) => None,
            (Some(text), Runs::Watermark) => Some(Running::Watermark { text: text.into() }),
            (Some(text), Runs::Words) => Some(Running::Words {
                text: text.into(),
                top: to["top"] == true,
                side: whole("side")?.min(9) as u8,
                size: to["size"].as_f64().ok_or(Refused::TooMuch)?,
                from: whole("from")? as usize,
            }),
            (Some(text), Runs::Numbers) => Some(Running::Numbers {
                text: text.into(),
                top: to["top"] == true,
                side: whole("side")?.min(9) as u8,
                size: to["size"].as_f64().ok_or(Refused::TooMuch)?,
                from: whole("from")? as usize,
                first: whole("first")?,
            }),
        };
        let make = std::panic::AssertUnwindSafe(|| run(&self.doc, which, what.as_ref(), cancel));
        let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::Cannot(_) => Failure::Fixed("This PDF is signed. A line on its pages would break the signature."),
            e => e.into(),
        })?;
        Viewer::of(new, cancel)
    }

    /// It with `text` as a watermark on every page
    pub fn watermarked(&self, text: &str, cancel: &Cancel) -> Result<Vec<u8>, Failure> {
        Ok(self.run(Runs::Watermark, &json!({ "text": text }), cancel)?.document().data().to_vec())
    }

    /// Whether its pages can be numbered, told before any of several PDFs is: how many it has
    pub fn numberable(&self, cancel: &Cancel) -> Result<usize, Failure> {
        if self.damaged(cancel).1 {
            return Err(Refused::Damaged("").into());
        }
        if self.may_delete(cancel)? {
            return Err(Failure::Fixed("This PDF is signed. A line on its pages would break the signature."));
        }
        Ok(self.pages.len())
    }

    /// It with numbers on every page (`{ "text", "top", "side", "size", "first" }`, see `run`), and the number after its last
    pub fn numbered(&self, to: &Value, cancel: &Cancel) -> Result<(Vec<u8>, u64), Failure> {
        let mut to = to.clone();
        to["from"] = json!(0);
        if !to["text"].as_str().is_some_and(|t| t.contains("{n}") || t.contains("{n:6}")) {
            return Err(Refused::TooMuch.into());
        }
        let new = self.run(Runs::Numbers, &to, cancel)?;
        Ok((new.document().data().to_vec(), to["first"].as_u64().unwrap_or(0) + self.pages.len() as u64))
    }

    /// The lines and paragraphs of page `n` that can be changed: `[{ "box", "turn", "at", "text", "lines" }]`
    pub fn typed(&self, n: usize) -> Result<Value, Failure> {
        let page = self.pages.get(n).ok_or_else(|| Failure::Unreadable("no such page".into()))?;
        let read = std::panic::AssertUnwindSafe(|| typed(&self.doc, page, &Cancel::new()));
        let lines = std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)??;
        Ok(lines.iter().map(|l| json!({ "box": l.bounds, "turn": l.turn, "at": l.at, "text": l.text, "lines": l.lines })).collect())
    }

    /// This PDF with lines of its text changed: `[[page, line, text]]`
    fn retyped(&self, lines: &Value, cancel: &Cancel) -> Result<Viewer, Failure> {
        let changes: Vec<(usize, usize, String)> = serde_json::from_value(lines.clone()).map_err(|_| Refused::OtherFile)?;
        let make = std::panic::AssertUnwindSafe(|| retype(&self.doc, &changes, cancel));
        let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::OffPage => Failure::Fixed("The line would run off the page. Make it shorter."),
            Refused::Cannot(_) => Failure::Fixed("This PDF is signed. Changing its text would break the signature."),
            e => e.into(),
        })?;
        Viewer::of(new, cancel)
    }

    /// The pictures page `n` itself draws: `[[left, top, right, bottom]]`, the last on top
    pub fn pictures(&self, n: usize, cancel: &Cancel) -> Result<Vec<Bounds>, Failure> {
        let page = self.pages.get(n).ok_or_else(|| Failure::Unreadable("no such page".into()))?;
        let read = std::panic::AssertUnwindSafe(|| pictures(&self.doc, page, cancel));
        Ok(std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)??)
    }

    /// This PDF with some of them elsewhere: `[[page, picture, box or null]]`, null for one taken out
    fn shifted(&self, to: &Value, cancel: &Cancel) -> Result<Viewer, Failure> {
        let changes: Vec<(usize, usize, Option<Bounds>)> = serde_json::from_value(to.clone()).map_err(|_| Refused::OtherFile)?;
        let make = std::panic::AssertUnwindSafe(|| shift(&self.doc, &changes, cancel));
        let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::OffPage => Failure::Fixed("The picture has to stay on the page."),
            Refused::Cannot("it is signed") => Failure::Fixed("This PDF is signed. Changing its pictures would break the signature."),
            Refused::Cannot(_) => Failure::Fixed("This picture is one with what is drawn around it. It can be removed, but not moved."),
            e => e.into(),
        })?;
        Viewer::of(new, cancel)
    }

    /// A new PDF without what is under `action["boxes"]` (`[[page, [left, top, right, bottom]]]`),
    /// read back already: its bytes, and the removed words it still says elsewhere,
    /// `[{ "text", "pages" }]`. This one stays as it is
    pub fn redacted(&self, action: &Value, cancel: &Cancel) -> Result<(Vec<u8>, Value), Failure> {
        let boxes: Vec<(usize, Bounds)> = serde_json::from_value(action["boxes"].clone()).map_err(|_| Refused::OtherFile)?;
        let boxes: Vec<(usize, Vec<Bounds>)> = boxes.into_iter().map(|(page, b)| (page, vec![b])).collect();
        let make = std::panic::AssertUnwindSafe(|| redact(&self.doc, &boxes, cancel));
        let new = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??;
        let left = new.left.iter().map(|(text, pages)| json!({ "text": text, "pages": pages })).collect();
        Ok((new.doc.data().to_vec(), left))
    }

    /// Its layers as they are shown now, and whether the file would show them otherwise
    pub fn layers(&self) -> Result<Value, Failure> {
        let read = std::panic::AssertUnwindSafe(|| (self.doc.layers(), Layers::of(&self.doc) != Layers::told(&self.doc)));
        let (all, other) = std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)?;
        let line = |l: &Listed| json!({ "name": l.name, "depth": l.depth, "id": l.layer.map(|l| l.0), "on": l.layer.is_some_and(|l| l.1), "locked": l.locked });
        Ok(json!({ "layers": all.iter().map(line).collect::<Vec<_>>(), "other": other }))
    }

    /// The pages nothing is seen on, from the page `from` on, and the page to go on at
    pub fn blank_pages(&self, from: usize, cancel: &Cancel) -> Result<(Vec<usize>, Option<usize>), Failure> {
        let begun = std::time::Instant::now();
        let mut out = vec![];
        for (n, page) in self.pages.iter().enumerate().skip(from) {
            if n > from && begun.elapsed().as_millis() >= SEARCH_MS {
                return Ok((out, Some(n)));
            }
            let look = std::panic::AssertUnwindSafe(|| is_blank(&self.doc, page, cancel));
            // one that cannot be drawn is not said to be blank
            if std::panic::catch_unwind(look).is_ok_and(|b| b == Ok(true)) {
                out.push(n);
            }
        }
        Ok((out, None))
    }

    /// What is seen of each page (`seen_part`), from the page `from` on, or of that `one`, and the page to go on at. One
    /// that cannot be drawn is not among them
    pub fn seen_parts(&self, from: usize, one: bool, cancel: &Cancel) -> (Vec<(usize, Option<Bounds>)>, Option<usize>) {
        let begun = std::time::Instant::now();
        let mut out = vec![];
        for (n, page) in self.pages.iter().enumerate().skip(from).take(if one { 1 } else { usize::MAX }) {
            if n > from && begun.elapsed().as_millis() >= SEARCH_MS {
                return (out, Some(n));
            }
            let look = std::panic::AssertUnwindSafe(|| seen_part(&self.doc, page, cancel));
            if let Ok(Ok(part)) = std::panic::catch_unwind(look) {
                out.push((n, part));
            }
        }
        (out, None)
    }

    /// Every place `text` stands at from page `from` on, in any case, as boxes of whole words by page, and the page to
    /// go on from as `search` does. How it is spaced makes no difference, nor a line that ends in it. `inside`: in
    /// longer words too
    pub fn places_of(&self, text: &str, inside: bool, from: usize, cancel: &Cancel) -> Result<(Boxes, Option<usize>), Failure> {
        let tight = |s: &str| -> Vec<char> { compare::plain(s).to_lowercase().chars().filter(|c| !c.is_whitespace()).collect() };
        let what = tight(&text.chars().take(MAX_QUERY).collect::<String>());
        let mut out = vec![];
        if what.is_empty() {
            return Ok((out, None));
        }
        let begun = std::time::Instant::now();
        for (n, page) in self.pages.iter().enumerate().skip(from) {
            if n > from && (out.len() >= MAX_HITS || begun.elapsed().as_millis() >= SEARCH_MS) {
                return Ok((out, Some(n)));
            }
            let read = self.doc.page_text(page, cancel).map_err(|e| Failure::from(Refused::Pdf(e)))?;
            let words = words(&read, page);
            // every letter of the page, and which word it is of
            let all: Vec<(char, usize)> = words.iter().enumerate().flat_map(|(i, w)| tight(&w.text).into_iter().map(move |c| (c, i))).collect();
            let ends = |a: usize, b: usize| all[a].1 != all[b].1 || !all[a].0.is_alphanumeric() || !all[b].0.is_alphanumeric();
            let mut at = 0;
            while at + what.len() <= all.len() {
                let end = at + what.len();
                let is = all[at..end].iter().zip(&what).all(|(a, b)| a.0 == *b) && (inside || ((at == 0 || ends(at - 1, at)) && (end == all.len() || ends(end - 1, end))));
                if !is {
                    at += 1;
                    continue;
                }
                for (i, w) in words.iter().enumerate().take(all[end - 1].1 + 1).skip(all[at].1) {
                    match out.last_mut() {
                        // one box for words that follow one another on a line
                        Some((of, b)) if *of == n && i > all[at].1 && words[i - 1].run == w.run => *b = [b[0].min(w.bounds[0]), b[1].min(w.bounds[1]), b[2].max(w.bounds[2]), b[3].max(w.bounds[3])],
                        _ => out.push((n, w.bounds)),
                    }
                }
                at = end;
            }
            // what a page was cropped by is not shown, and cannot be covered
            let (w, h) = page.size();
            out.retain_mut(|(of, b)| {
                if *of == n {
                    *b = [b[0].max(0.0), b[1].max(0.0), b[2].min(w), b[3].min(h)];
                }
                b[2] - b[0] > 0.5 && b[3] - b[1] > 0.5
            });
        }
        Ok((out, None))
    }

    /// A copy that opens with `password` alone, made with the system's random bytes; the password is not kept
    pub fn with_password(&self, password: &str, random: &[u8; SEAL_RANDOM], cancel: &Cancel) -> Result<Vec<u8>, Failure> {
        let make = std::panic::AssertUnwindSafe(|| lock(&self.doc, password, random, cancel).map(|d| d.data().to_vec()));
        std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::TooMuch => Failure::Fixed("This password is empty or too long."),
            e => e.into(),
        })
    }

    /// A copy that opens without the password this one was opened with
    pub fn without_password(&self, cancel: &Cancel) -> Result<Vec<u8>, Failure> {
        let make = std::panic::AssertUnwindSafe(|| unlock(&self.doc, cancel).map(|d| d.data().to_vec()));
        std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::Unchanged => Failure::Fixed("This PDF has no password."),
            e => e.into(),
        })
    }

    /// A copy whose photos have no more dots than a screen needs (`low`), or paper too
    pub fn made_lighter(&self, low: bool, cancel: &Cancel) -> Result<Vec<u8>, Failure> {
        let make = std::panic::AssertUnwindSafe(|| lighter(&self.doc, if low { Detail::Low } else { Detail::Good }, cancel).map(|d| d.data().to_vec()));
        std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::Unchanged => Failure::Fixed("This PDF would hardly get smaller."),
            e => e.into(),
        })
    }

    /// The files attached to it, for the window: what the PDF says of them
    pub fn files(&self, cancel: &Cancel) -> Result<Value, Failure> {
        let read = std::panic::AssertUnwindSafe(|| attached(&self.doc, cancel));
        let all = std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)??;
        Ok(all.iter().map(|a| json!({ "name": a.name, "about": a.about, "size": a.size, "page": a.page })).collect())
    }

    /// The `n`th of them: the name the PDF gives it, not one to write to, and its bytes
    pub fn file(&self, n: usize, cancel: &Cancel) -> Result<(String, Vec<u8>), Failure> {
        let read = std::panic::AssertUnwindSafe(|| {
            let name = attached(&self.doc, cancel)?.into_iter().nth(n).ok_or(Refused::OtherFile)?.name;
            Ok((name, attachment(&self.doc, n, cancel)?))
        });
        std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::Cannot(_) => Failure::Fixed("This attached file is damaged."),
            e => e.into(),
        })
    }

    /// It with one more file attached
    pub fn with_file(&self, name: &str, bytes: &[u8], cancel: &Cancel) -> Result<Viewer, Failure> {
        if bytes.len() > MOST_ATTACHED {
            return Err(Failure::Fixed("Up to 50 MB can be attached at a time."));
        }
        let make = std::panic::AssertUnwindSafe(|| attach(&self.doc, name, bytes, cancel));
        Viewer::of(std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??, cancel)
    }

    /// A copy without what it carries that its pages do not show
    pub fn made_bare(&self, cancel: &Cancel) -> Result<Vec<u8>, Failure> {
        let make = std::panic::AssertUnwindSafe(|| bared(&self.doc, cancel).map(|d| d.data().to_vec()));
        Ok(std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)??)
    }

    /// A copy with several pages on a sheet, or as a booklet, for a printer
    pub fn made_sheets(&self, how: Sheets, cancel: &Cancel) -> Result<Vec<u8>, Failure> {
        let make = std::panic::AssertUnwindSafe(|| sheets(&self.doc, how, cancel).map(|d| d.data().to_vec()));
        std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::CannotOn(page, why) => Failure::Sheet(page, why),
            e => e.into(),
        })
    }

    /// A copy with its form made part of the pages: the answers seen as they are, and no field left
    pub fn made_flat(&self, cancel: &Cancel) -> Result<Vec<u8>, Failure> {
        let make = std::panic::AssertUnwindSafe(|| flat(&self.doc, cancel).map(|d| d.data().to_vec()));
        std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::Cannot(_) => Failure::Fixed("This PDF has no form."),
            Refused::CannotOn(page, why) => Failure::Form(page, why),
            e => e.into(),
        })
    }

    /// Whether its file is damaged: `(any of it, so much that it cannot be changed)`
    pub fn damaged(&self, cancel: &Cancel) -> (bool, bool) {
        let ask = std::panic::AssertUnwindSafe(|| (is_damaged(&self.doc, cancel) == Ok(true), matches!(may_save(&self.doc, cancel), Err(Refused::Damaged(_)))));
        std::panic::catch_unwind(ask).unwrap_or((true, true))
    }

    /// This damaged PDF as a whole one, what could not be saved of it in words, and whether it was signed
    pub fn made_mended(&self, cancel: &Cancel) -> Result<(Vec<u8>, String, bool), Failure> {
        let make = std::panic::AssertUnwindSafe(|| mended(&self.doc, cancel).map(|(d, lost)| (d.data().to_vec(), lost_said(&lost), may_delete(&d, cancel) == Ok(true))));
        std::panic::catch_unwind(make).map_err(|_| Failure::Crashed)?.map_err(|e| match e {
            Refused::Unchanged => Failure::Fixed("This PDF is not damaged."),
            Refused::Cannot(_) => Failure::Fixed("No page of this PDF can be read any more."),
            Refused::Encrypted => Failure::Fixed("This damaged PDF is locked in a way that a copy cannot keep."),
            Refused::Damaged(_) => Failure::Fixed("This PDF is too damaged to be mended."),
            Refused::ReadBack(_) => Failure::Fixed("The mended copy did not read back right, so it was not saved."),
            e => e.into(),
        })
    }

    /// Where its form is filled in, page by page, and whether the form would
    /// work something out itself
    pub fn fields(&self) -> Result<Value, Failure> {
        let read = std::panic::AssertUnwindSafe(|| {
            let pages: Vec<Vec<Value>> = self.pages.iter().map(|p| fields(&self.doc, p).iter().map(shown).collect()).collect();
            json!({ "pages": pages, "sums": has_sums(&self.doc) })
        });
        std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)
    }

    /// What the form's totals come to with `"fields"` filled in, where they say something else: `[[of, value]]`
    pub fn totals(&self, action: &Value) -> Result<Value, Failure> {
        let values: Vec<(u32, String)> = serde_json::from_value(action["fields"].clone()).map_err(|_| Refused::OtherFile)?;
        let read = std::panic::AssertUnwindSafe(|| totals(&self.doc, &values, &Cancel::new()));
        Ok(json!(std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)??))
    }

    /// The marks page `n` has, as the window draws them; `at` names one to take off
    pub fn marks(&self, n: usize) -> Result<Value, Failure> {
        let page = self.pages.get(n).ok_or_else(|| Failure::Unreadable("no such page".into()))?;
        let read = std::panic::AssertUnwindSafe(|| marks(&self.doc, page));
        let there = std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)?;
        Ok(there.iter().map(|f| {
            let answers: Vec<Value> = f.answers.iter().map(|a| json!({ "at": a.at, "by": a.by, "text": a.text })).collect();
            let mut out = json!({ "at": f.at, "color": hex(f.mark.color), "text": f.mark.text, "by": f.by, "answers": answers });
            if let Some(why) = f.stays {
                out["stays"] = json!(match why {
                    Stays::Locked => "It is locked by whoever made it, so it stays as it is.",
                    Stays::Grouped => "It belongs together with another mark, so it stays as it is.",
                    Stays::File => "It holds a file, so it stays as it is.",
                    Stays::Redaction => "It marks what another program is to black out, so it stays as it is.",
                });
            }
            match &f.mark.shape {
                Shape::Text { at, size, wide } => {
                    let rows = lines(&f.mark.text, *size, wide - 2.0 * PAD);
                    (out["kind"], out["spot"], out["size"], out["wide"]) = (json!("text"), json!(at), json!(size), json!(wide));
                    (out["tall"], out["rows"]) = (json!(tall(rows.len(), *size)), rowed(&rows, *size));
                }
                Shape::Stamp { at, size } => {
                    (out["kind"], out["spot"], out["size"]) = (json!("stamp"), json!(at), json!(size));
                    if let (Ok(Value::Object(laid)), Some(out)) = (stamp_laid(&f.mark.text, *size), out.as_object_mut()) {
                        out.extend(laid);
                    }
                }
                Shape::Picture { from, to, .. } => (out["kind"], out["from"], out["to"]) = (json!("picture"), json!(from), json!(to)),
                Shape::Kept(k) => {
                    (out["kind"], out["name"], out["from"], out["to"]) = (json!("kept"), json!(named(k.kind)), json!(k.from), json!(k.to));
                    (out["lines"], out["grows"], out["worded"], out["mixed"]) = (json!(k.lines), json!(k.grows), json!(k.worded), json!(k.mixed));
                }
                Shape::Highlight(boxes) => (out["kind"], out["boxes"]) = (json!("highlight"), json!(boxes)),
                Shape::Line { boxes, through } => (out["kind"], out["boxes"]) = (json!(if *through { "strike" } else { "underline" }), json!(boxes)),
                Shape::Note(spot) => (out["kind"], out["spot"]) = (json!("note"), json!(spot)),
                Shape::Figure { figure, from, to, width } => {
                    (out["kind"], out["figure"]) = (json!("shape"), json!(FIGURES.iter().find(|(_, f)| f == figure).map(|(n, _)| n)));
                    (out["from"], out["to"], out["width"]) = (json!(from), json!(to), json!(width));
                }
                Shape::Draw { lines, width } => (out["kind"], out["lines"], out["width"]) = (json!("draw"), json!(lines), json!(width)),
            }
            out
        }).collect())
    }

    /// Its comments from page `from` on, as far as `SEARCH_MS` goes, and the page to go on from: the marks that
    /// hold words beside the page, or answers, each as `marks` has it, with its `page`
    pub fn comments(&self, from: usize) -> Result<(Vec<Value>, Option<usize>), Failure> {
        let (begun, mut out) = (std::time::Instant::now(), vec![]);
        for n in from..self.pages.len() {
            if n > from && (out.len() >= MAX_HITS || begun.elapsed().as_millis() >= SEARCH_MS) {
                return Ok((out, Some(n)));
            }
            let Value::Array(there) = self.marks(n)? else { continue };
            out.extend(there.into_iter().filter(|m| {
                let on_page = m["kind"] == "text" || m["kind"] == "stamp" || m["worded"] == true;
                m["answers"].as_array().is_some_and(|a| !a.is_empty()) || (!on_page && m["text"] != "")
            }).map(|mut m| {
                m["page"] = json!(n);
                m
            }));
        }
        Ok((out, None))
    }

    fn places(&self, cancel: &Cancel) -> Result<&Places, Failure> {
        if let Some(there) = self.places.get() {
            return Ok(there);
        }
        let read = self.doc.places(&self.pages, cancel).map_err(|e| Failure::from(Refused::Pdf(e)))?;
        Ok(self.places.get_or_init(|| read))
    }

    /// The links of page `n`: to a page of this PDF, or to an address of the web or of mail
    pub fn links(&self, n: usize, cancel: &Cancel) -> Result<Vec<Link>, Failure> {
        let page = self.pages.get(n).ok_or_else(|| Failure::Unreadable("no such page".into()))?;
        let read = std::panic::AssertUnwindSafe(|| Ok(self.doc.links(page, &self.pages, self.places(cancel)?)));
        std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)?
    }

    /// The address link `index` of page `n` goes to. The shell opens this one, never one the window names
    pub fn address(&self, n: usize, index: usize) -> Option<String> {
        match self.links(n, &Cancel::new()).ok()?.into_iter().nth(index)?.goal {
            Goal::Address(to) => Some(to),
            Goal::Page(..) => None,
        }
    }

    /// Its contents list: `[{ title, depth, page?, down? }]`
    pub fn outline(&self, cancel: &Cancel) -> Result<Value, Failure> {
        let read = std::panic::AssertUnwindSafe(|| {
            let all = self.doc.outline(&self.pages, self.places(cancel)?, cancel).map_err(|e| Failure::from(Refused::Pdf(e)))?;
            Ok(all.iter().map(|h| {
                let mut out = json!({ "title": h.title, "depth": h.depth });
                if let Some(Goal::Page(page, down)) = &h.goal {
                    (out["page"], out["down"]) = (json!(page), json!(down));
                }
                out
            }).collect())
        });
        std::panic::catch_unwind(read).map_err(|_| Failure::Crashed)?
    }

    /// The words of page `n`, to be marked: `[left, top, right, bottom, run]`
    pub fn words(&self, n: usize, cancel: &Cancel) -> Result<Value, Failure> {
        let page = self.pages.get(n).ok_or_else(|| Failure::Unreadable("no such page".into()))?;
        let text = self.doc.page_text(page, cancel).map_err(|e| Failure::from(Refused::Pdf(e)))?;
        Ok(words(&text, page).iter().map(|w| json!([w.bounds[0], w.bounds[1], w.bounds[2], w.bounds[3], w.run])).collect())
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }
}

/// Other open PDFs whose pages are to be put into one, by their ids
pub type Guests = HashMap<u64, Arc<Viewer>>;

/// The PDFs open in a window, by the id the app handed its window code
#[derive(Default)]
pub struct Sessions(Mutex<Held>);

#[derive(Default)]
struct Held {
    last: u64,
    open: HashMap<u64, Arc<Viewer>>,
    // files that want a password, as they came, until it is given; the password itself is never here
    locked: HashMap<u64, Arc<Vec<u8>>>,
}

impl Held {
    fn full(&self) -> bool {
        self.open.len() + self.locked.len() >= MAX_OPEN
    }
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }
}

impl Sessions {
    pub fn new() -> Sessions {
        Sessions::default()
    }

    /// Reads `bytes` as a PDF and keeps it open; the id is what the app gives its window code. One that wants a
    /// password is kept closed under its id: `info` says so, and `unlock` opens it
    pub fn open(&self, bytes: Vec<u8>, cancel: &Cancel) -> Result<u64, Failure> {
        if self.lock().full() {
            return Err(Failure::TooMany);
        }
        let bytes = Arc::new(bytes);
        let read = match Viewer::open_with(bytes.clone(), "", cancel) {
            Ok(v) => Some(Arc::new(v)),
            Err(Failure::Encrypted) => None,
            Err(e) => return Err(e),
        };
        self.put(|g, id| match read {
            Some(v) => drop(g.open.insert(id, v)),
            None => drop(g.locked.insert(id, bytes)),
        })
    }

    fn add(&self, v: Viewer) -> Result<u64, Failure> {
        self.put(|g, id| drop(g.open.insert(id, Arc::new(v))))
    }

    // under an id of its own, if there is room
    fn put(&self, put: impl FnOnce(&mut Held, u64)) -> Result<u64, Failure> {
        let mut g = self.lock();
        if g.full() {
            return Err(Failure::TooMany);
        }
        let id = g.next();
        put(&mut g, id);
        Ok(id)
    }

    /// Whether `id` waits for its password
    pub fn locked(&self, id: u64) -> bool {
        self.lock().locked.contains_key(&id)
    }

    /// Whether `id` is open, or waits for its password
    pub fn holds(&self, id: u64) -> bool {
        let g = self.lock();
        g.open.contains_key(&id) || g.locked.contains_key(&id)
    }

    /// Opens a file that waits for its password, under the same id. False: it is another password. The password
    /// is neither kept nor in any error
    pub fn unlock(&self, id: u64, password: &str, cancel: &Cancel) -> Result<bool, Failure> {
        let bytes = self.lock().locked.get(&id).cloned().ok_or(Failure::Fixed("This PDF is not open."))?;
        let v = match Viewer::open_with(bytes, password, cancel) {
            Err(Failure::Encrypted) => return Ok(false),
            v => v?,
        };
        let mut g = self.lock();
        // closed meanwhile: it stays closed
        if g.locked.remove(&id).is_some() {
            g.open.insert(id, Arc::new(v));
        }
        Ok(true)
    }

    /// `v` in the place of the open PDF `id`, under an id of its own, so that
    /// no picture of the old one is taken for the new. None: `id` is not open
    pub fn replace(&self, id: u64, v: Viewer) -> Option<u64> {
        let mut g = self.lock();
        g.open.remove(&id)?;
        let new = g.next();
        g.open.insert(new, Arc::new(v));
        Some(new)
    }

    pub fn close(&self, id: u64) {
        let mut g = self.lock();
        g.open.remove(&id);
        g.locked.remove(&id);
    }

    pub fn get(&self, id: u64) -> Option<Arc<Viewer>> {
        self.lock().open.get(&id).cloned()
    }

    /// The open PDFs the pages in `action` are `"from"`. An error: one is no longer open
    pub fn guests(&self, action: &Value) -> Result<Guests, Failure> {
        let ids = action["pages"].as_array().into_iter().flatten().filter(|p| !p["from"].is_null()).map(|p| p["from"].as_u64());
        ids.map(|id| id.and_then(|id| Some((id, self.get(id)?))).ok_or(Refused::OtherFile.into())).collect()
    }

    /// A page of an open PDF as a PNG (what the shell's `pdf:` scheme answers with)
    pub fn tile(&self, id: u64, page: usize, scale: f64, stop: &Cancel) -> Result<Vec<u8>, Failure> {
        self.get(id).ok_or_else(|| Failure::Unreadable("this PDF is not open".into()))?.tile(page, scale, stop)
    }

    // the PDF of an action, and the one it is held against
    fn two(&self, action: &Value) -> Result<(Arc<Viewer>, Arc<Viewer>), &'static str> {
        let get = |k: &str| action[k].as_u64().and_then(|id| self.get(id)).ok_or("this PDF is not open");
        Ok((get("session")?, get("with")?))
    }

    /// Everything open dropped (a lock)
    pub fn close_all(&self) {
        let mut g = self.lock();
        g.open.clear();
        g.locked.clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One action from the window (`{ "do": "info" | "unlock" | "text" | "links" | "contents" | "comments" | "search" | "marks" | "words" | "fields" | "totals" | "parts" | "runs" | "attached" | "details" | "layers" | "layer" | "blanks" | "edges" | "places" | "compare" | "compareLook" | "typed" | "retype" | "shiftable" | "shift" | "arrange" | "delete" | "close", "session": id }`).
    /// `save` is the shell's, which has the storage: it makes the new PDF with `Viewer::changed`
    pub fn handle(&self, action: &Value) -> Result<Value, String> {
        let id = action["session"].as_u64().ok_or("no session")?;
        match action["do"].as_str() {
            Some("info") if self.locked(id) => Ok(json!({ "locked": true })),
            Some("unlock") => {
                let password = action["password"].as_str().ok_or("no password")?;
                self.unlock(id, password, &Cancel::new()).map(|open| json!({ "open": open })).map_err(|e| e.to_string())
            }
            Some("info") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let i = v.info();
                // `fixed`: it is damaged so much that only a mended copy can be changed
                let (damaged, fixed) = v.damaged(&Cancel::new());
                Ok(json!({
                    "title": i.title,
                    "pages": i.sizes(),
                    "warnings": i.warnings,
                    "form": has_form(v.document()),
                    "password": v.has_lock(),
                    "damaged": damaged,
                    "fixed": fixed,
                    "contents": v.document().has_outline(),
                    "layers": !v.document().layers().is_empty(),
                }))
            }
            Some("text") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let n = action["page"].as_u64().ok_or("no page")? as usize;
                let lines = v.text(n, &Cancel::new()).map_err(|e| e.to_string())?;
                Ok(json!({ "lines": lines.iter().map(|l| json!({ "text": l.text, "box": l.bounds })).collect::<Vec<_>>() }))
            }
            Some("links") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let n = action["page"].as_u64().ok_or("no page")? as usize;
                let links = v.links(n, &Cancel::new()).map_err(|e| e.to_string())?;
                Ok(json!({ "links": links.iter().map(|l| match &l.goal {
                    Goal::Page(page, down) => json!({ "box": l.bounds, "page": page, "down": down }),
                    Goal::Address(to) => json!({ "box": l.bounds, "address": to }),
                }).collect::<Vec<_>>() }))
            }
            Some("contents") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                Ok(json!({ "contents": v.outline(&Cancel::new()).map_err(|e| e.to_string())? }))
            }
            Some("comments") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let from = usize::try_from(action["from"].as_u64().unwrap_or(0)).map_err(|_| "no such page")?;
                let (comments, next) = v.comments(from).map_err(|e| e.to_string())?;
                Ok(json!({ "comments": comments, "next": next }))
            }
            Some("search") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let q = action["query"].as_str().ok_or("no query")?;
                let from = action["page"].as_u64().unwrap_or(0) as usize;
                let (hits, next, mute) = v.search(q, from, &Cancel::new()).map_err(|e| e.to_string())?;
                Ok(json!({ "next": next, "mute": mute, "hits": hits.iter().map(|h| json!({ "page": h.page, "line": h.line, "text": h.text, "box": h.bounds })).collect::<Vec<_>>() }))
            }
            Some(what @ ("marks" | "words")) => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let n = action["page"].as_u64().ok_or("no page")? as usize;
                let out = if what == "marks" { v.marks(n) } else { v.words(n, &Cancel::new()) };
                Ok(json!({ what: out.map_err(|e| e.to_string())? }))
            }
            Some("lay") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                lay(&v, action).map_err(|e| e.to_string())
            }
            Some("fields") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                v.fields().map_err(|e| e.to_string())
            }
            Some("totals") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                v.totals(action).map_err(|e| e.to_string())
            }
            // what the file says of itself, and how much it carries unseen
            Some("attached") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                Ok(json!({ "files": v.files(&Cancel::new()).map_err(|e| e.to_string())? }))
            }
            Some("details") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let read = std::panic::AssertUnwindSafe(|| details(&v.doc, &Cancel::new()).map_err(Failure::from));
                let d = std::panic::catch_unwind(read).unwrap_or(Err(Failure::Crashed)).map_err(|e| e.to_string())?;
                Ok(json!({ "said": d.said, "by": d.by, "files": d.files, "scripts": d.scripts }))
            }
            Some("layers") => self.get(id).ok_or("this PDF is not open")?.layers().map_err(|e| e.to_string()),
            // one switched, or without `layer` all of them as the file has them; what is drawn and read from then on is so
            Some("layer") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                match action["layer"].as_u64().and_then(|n| u32::try_from(n).ok()) {
                    Some(n) if v.doc.show_layer(n, action["on"] == true) => {}
                    Some(_) => return Err("This layer cannot be switched.".into()),
                    None if action["layer"].is_null() => v.doc.show_layers_as_told(),
                    None => return Err("no such layer".into()),
                }
                v.layers().map_err(|e| e.to_string())
            }
            // its blank pages, part by part
            Some("blanks") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let from = action["from"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
                let (pages, next) = v.blank_pages(from, &Cancel::new()).map_err(|e| e.to_string())?;
                Ok(json!({ "pages": pages, "next": next }))
            }
            // what is left of its pages without their white edges, part by part
            Some("edges") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let from = action["from"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
                let (pages, next) = v.seen_parts(from, action["one"] == true, &Cancel::new());
                Ok(json!({ "pages": pages, "next": next }))
            }
            // every place of a word or a name, to be covered
            Some("places") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let from = action["from"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
                let (boxes, next) = v.places_of(action["text"].as_str().ok_or("no text")?, action["inside"] == true, from, &Cancel::new()).map_err(|e| e.to_string())?;
                Ok(json!({ "boxes": boxes, "next": next }))
            }
            // this PDF beside another that is open: what the words say in one and not in the other, and which pages are the same one
            Some("compare") => {
                let (v, other) = self.two(action)?;
                compare::words(&other, &v, &Cancel::new()).map_err(|e| e.to_string())
            }
            // and what else looks different on one such pair of pages
            Some("compareLook") => {
                let (v, other) = self.two(action)?;
                let page = |k: &str| action[k].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("no page");
                compare::looks(&other, page("was")?, &v, page("now")?, &Cancel::new()).map(|b| json!({ "boxes": b })).map_err(|e| e.to_string())
            }
            // in which parts it is split so that none is larger than `"most"` bytes; `"parts"` of them at most
            Some("parts") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let whole = |k: &str| action[k].as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n > 0).ok_or("no size");
                let (most, parts) = (whole("most")?, whole("parts")?.min(1000));
                let make = std::panic::AssertUnwindSafe(|| parted(&v.doc, most, parts, &Cancel::new()));
                let all = std::panic::catch_unwind(make).map_err(|_| Failure::Crashed.to_string())?.map_err(|e| Failure::from(e).to_string())?;
                Ok(json!(all.iter().map(|p| json!({ "from": p.from, "to": p.to, "bytes": p.bytes })).collect::<Vec<_>>()))
            }
            // which of them its pages have already
            Some("runs") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let has = |which| running(&v.doc, &v.pages, which);
                Ok(json!({ "numbers": has(Runs::Numbers), "words": has(Runs::Words), "watermark": has(Runs::Watermark) }))
            }
            Some("typed") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let n = action["page"].as_u64().ok_or("no page")? as usize;
                Ok(json!({ "lines": v.typed(n).map_err(|e| e.to_string())? }))
            }
            // the lines as the person has them, under an id of its own: to be
            // looked at before it is saved, and closed by the window
            Some("retype") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let new = v.retyped(&action["lines"], &Cancel::new()).and_then(|v| self.add(v)).map_err(|e| e.to_string())?;
                Ok(json!({ "session": new }))
            }
            // the pictures of a page, and them elsewhere: a draft, as for its lines
            Some("shiftable") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let n = action["page"].as_u64().ok_or("no page")? as usize;
                Ok(json!({ "pictures": v.pictures(n, &Cancel::new()).map_err(|e| e.to_string())? }))
            }
            Some("shift") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                let new = v.shifted(&action["pictures"], &Cancel::new()).and_then(|v| self.add(v)).map_err(|e| e.to_string())?;
                Ok(json!({ "session": new }))
            }
            // may the person change it? Refused here with why, or fine
            Some("arrange") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                v.may_arrange(&Cancel::new()).map_err(|e| e.to_string())?;
                Ok(json!({ "ok": true }))
            }
            // the same for taking pages out, asked at the first
            Some("delete") => {
                let v = self.get(id).ok_or("this PDF is not open")?;
                Ok(json!({ "signed": v.may_delete(&Cancel::new()).map_err(|e| e.to_string())? }))
            }
            Some("close") => {
                self.close(id);
                Ok(json!({ "ok": true }))
            }
            _ => Err("unknown action".into()),
        }
    }
}

/// A line of the contents list: `{ "title", "depth" }` with its place in the list as it was (`"of"`), or the `"page"` it
/// goes to and how far `"down"`
fn entry(l: &Value) -> Option<Entry> {
    let whole = |k: &str| usize::try_from(l[k].as_u64()?).ok();
    let to = if l["of"].is_null() { To::Page(whole("page")?, l["down"].as_f64()?) } else { To::There(whole("of")?) };
    Some(Entry { title: l["title"].as_str()?.into(), depth: whole("depth")?, to })
}

fn runs(to: &Value) -> Option<Runs> {
    match to["kind"].as_str()? {
        "numbers" => Some(Runs::Numbers),
        "words" => Some(Runs::Words),
        "watermark" => Some(Runs::Watermark),
        _ => None,
    }
}

// what the window calls each `Face`
const FACES: [&str; 4] = ["sans", "sans-bold", "serif", "serif-bold"];

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn shown(f: &Field) -> Value {
    let mut out = json!({ "of": f.of, "name": f.name, "box": f.bounds, "value": f.value, "locked": f.locked, "required": f.required, "size": f.size, "color": hex(f.color), "face": FACES[f.face as usize], "align": f.align, "drawn": f.drawn, "total": f.total.is_some() });
    match &f.kind {
        Kind::Text { lines, most, .. } => (out["kind"], out["lines"], out["most"]) = (json!("text"), json!(lines), json!(most)),
        Kind::Tick { state, one } => (out["kind"], out["state"], out["one"]) = (json!("tick"), json!(state), json!(one)),
        Kind::Choice { options, typed, .. } => (out["kind"], out["options"], out["typed"]) = (json!("choice"), json!(options), json!(typed)),
    }
    out
}

// what a mended copy lacks, as the person is told
fn lost_said(l: &Lost) -> String {
    let and = |all: &[String]| match all { [] => String::new(), [one] => one.clone(), [some @ .., last] => format!("{} and {last}", some.join(", ")) };
    let mut out = vec![];
    if l.pages > 0 {
        out.push(if l.pages == 1 { "1 page could not be found.".to_string() } else { format!("{} pages could not be found.", l.pages) });
    }
    if l.perhaps_more {
        out.push("It may have had more pages.".into());
    }
    if !l.partly.is_empty() {
        // a long list says no more than its first few
        let few = if l.partly.len() > 6 { 5 } else { l.partly.len() };
        let mut some: Vec<String> = l.partly[..few].iter().map(|p| (p + 1).to_string()).collect();
        if few < l.partly.len() {
            some.push(format!("{} more", l.partly.len() - few));
        }
        out.push(format!("On page{} {}, words, pictures or links may be missing.", if l.partly.len() == 1 { "" } else { "s" }, and(&some)));
    }
    if l.placed > 0 {
        out.push(format!("Check the order of the pages: the place of {} was not sure.", if l.placed == 1 { "1 page".into() } else { format!("{} pages", l.placed) }));
    }
    let of = |is: [bool; 3]| -> Vec<String> { is.iter().zip(["contents list", "form", "attached files"]).filter(|(is, _)| **is).map(|(_, w)| w.to_string()).collect() };
    let gone = of([l.contents, l.form, l.files]);
    if !gone.is_empty() {
        out.push(format!("Not all of its {} could be read.", and(&gone)));
    }
    let mut perhaps: Vec<String> = if l.perhaps_these { ["a contents list", "a form", "attached files"].map(String::from).into() } else { vec![] };
    if l.perhaps_details {
        perhaps.extend(["a title".to_string(), "an author".to_string()]);
    }
    if !perhaps.is_empty() {
        out.push(format!("If it had {}, they are lost.", and(&perhaps)));
    }
    if out.is_empty() { "Everything in it could be saved.".into() } else { out.join(" ") }
}

// how an answer is written: `{ "face", "size" (0: as fits), "color" }`
fn lettered(l: &Value) -> Option<Letters> {
    Some(Letters { face: [Face::Sans, Face::SansBold, Face::Serif, Face::SerifBold][FACES.iter().position(|f| l["face"] == *f)?], size: l["size"].as_f64()?, color: color(&l["color"])? })
}

/// A field to put on a page: `{ "page", "box", "name", "required", "kind" }`, a choice with its `"options"`,
/// a round button with its `"answer"` (those of one name are one field),
/// how its answer is written in `"letters"`: `{ "face", "size" (0: as fits), "color" }`, or null for the usual,
/// a total with what it adds up in `"sum"`: `{ "there": of }` or `{ "new": its place among these }`
fn making(m: &Value) -> Option<Made> {
    let of = |o: &Value| match (o["there"].as_u64(), o["new"].as_u64()) {
        (Some(n), None) => u32::try_from(n).ok().map(Of::There),
        (None, Some(n)) => usize::try_from(n).ok().map(Of::New),
        _ => None,
    };
    let kind = match m["kind"].as_str()? {
        "text" => Making::Text { lines: false },
        "lines" => Making::Text { lines: true },
        "tick" => Making::Tick,
        "one" => Making::One(m["answer"].as_str()?.into()),
        "choice" => Making::Choice(serde_json::from_value(m["options"].clone()).ok()?),
        "total" => Making::Total(m["sum"].as_array()?.iter().map(of).collect::<Option<_>>()?),
        _ => return None,
    };
    let bounds = serde_json::from_value(m["box"].clone()).ok()?;
    let letters = match &m["letters"] {
        Value::Null => None,
        l => Some(lettered(l)?),
    };
    Some(Made { page: usize::try_from(m["page"].as_u64()?).ok()?, bounds, name: m["name"].as_str()?.into(), required: m["required"] == true, kind, letters })
}

// whether there are pages among them that are not the PDF's own, each once
fn more(pages: &Value) -> bool {
    pages.as_array().is_some_and(|a| a.iter().any(|p| ["from", "copy", "blank"].iter().any(|k| !p[*k].is_null())))
}

/// A PDF of pictures (JPEG or PNG files, each with its name), a page each
pub fn of_pictures(files: impl IntoIterator<Item = Result<(String, Vec<u8>), String>>, cancel: &Cancel) -> Result<Vec<u8>, String> {
    let make = std::panic::AssertUnwindSafe(|| {
        let (mut photos, mut weight) = (vec![], 0);
        for f in files {
            let (name, file) = f?;
            let photo = Photo::read(&file, cancel).map_err(|e| format!("“{name}”: {}", match e { Refused::Cannot(why) => why.to_string(), e => Failure::from(e).to_string() }))?;
            weight += photo.weight();
            photos.push(photo);
            if weight > MOST_ALBUM {
                return Err("These pictures are more than 200 MB together. Make a PDF of fewer.".into());
            }
        }
        album(&photos, cancel).map(|d| d.data().to_vec()).map_err(|e| Failure::from(e).to_string())
    });
    std::panic::catch_unwind(make).unwrap_or_else(|_| Err(Failure::Crashed.to_string()))
}

/// The pages the window asks to save: `[{ "page": n, "turn": quarters }]`; a
/// page of another open PDF also has that one's `"from"` (`Sessions::guests`)
pub fn placed(pages: &Value) -> Option<Vec<Placed>> {
    let one = |p: &Value| Some(Placed { page: usize::try_from(p["page"].as_u64()?).ok()?, quarters: u8::try_from(p["turn"].as_u64()?).ok()? });
    pages.as_array()?.iter().map(one).collect()
}

/// Text for a box on a page, before it is there: `{ "text", "size", "x" }` to its lines and size; with `stamp`, for a stamp
fn lay(v: &Viewer, action: &Value) -> Result<Value, Failure> {
    let page = action["page"].as_u64().and_then(|n| v.pages.get(n as usize)).ok_or(Refused::OtherFile)?;
    if let (true, Some(text), Some(size)) = (action["stamp"] == true, action["text"].as_str(), action["size"].as_f64()) {
        return stamp_laid(text, size);
    }
    let (Some(text), Some(size), Some(x)) = (action["text"].as_str(), action["size"].as_f64(), action["x"].as_f64()) else { return Err(Refused::TooMuch.into()) };
    let (rows, wide) = laid(text, size, x, page.size().0)?;
    Ok(json!({ "wide": wide, "tall": tall(rows.len(), size), "rows": rowed(&rows, size) }))
}

// a stamp as the window draws it: `rows` of words, size, left, foot and width, its frame's line and what makes its letters bold
fn stamp_laid(text: &str, size: f64) -> Result<Value, Failure> {
    let s = stamped(text, size)?;
    Ok(json!({ "wide": s.wide, "tall": s.tall, "rows": s.rows, "frame": size * FRAME, "bold": BOLD }))
}

// each line with how wide it is, for the window to draw it as wide
fn rowed(rows: &[String], size: f64) -> Value {
    rows.iter().map(|r| json!([r, width(r, size)])).collect()
}

// a mark that keeps its look, as a person calls it
fn named(kind: &str) -> &'static str {
    match kind {
        "FreeText" => "Text",
        "Line" => "Line",
        "Square" => "Rectangle",
        "Circle" => "Ellipse",
        "Polygon" => "Outline",
        "PolyLine" => "Bent line",
        "Highlight" => "Highlight",
        "Underline" | "Squiggly" => "Underline",
        "StrikeOut" => "Struck out",
        "Stamp" => "Stamp",
        "Caret" => "Insertion",
        "FileAttachment" => "Attached file",
        "Sound" => "Sound",
        _ => "Place to black out",
    }
}

// a figure as the window names it
const FIGURES: [(&str, Figure); 4] = [("line", Figure::Line), ("arrow", Figure::Arrow), ("rect", Figure::Rect), ("ellipse", Figure::Ellipse)];

/// The marks the window asks to save: `{ "gone": [[page, at]], "new": [{ "page", "kind", "color", "text", ... }] }`,
/// a highlight, an underline and a strike (a line through) with their `boxes`, a note with its `spot`, a
/// drawing with its `lines` and `width`, a shape with its `figure`, the places it goes `from` and `to` and its `width`, a text box with its `spot`, `size` and how `wide` it is, a stamp with its `spot` and `size`, one that keeps its look with where it goes `from` and `to`. One in `new` with `was` is the mark at that place, changed.
/// `"answers": [[page, at, text]]` are said to the marks at those places; an answer goes by `gone`
pub fn marked(marks: &Value, photos: &[Arc<Photo>]) -> Option<Vec<(usize, Change)>> {
    let int = |v: &Value| usize::try_from(v.as_u64()?).ok();
    let gone = marks["gone"].as_array()?.iter().map(|g| Some((int(&g[0])?, Change::Off(int(&g[1])?))));
    let new = marks["new"].as_array()?.iter().map(|m| {
        let boxes = || m["boxes"].as_array()?.iter().map(bounds).collect::<Option<_>>();
        let shape = match m["kind"].as_str()? {
            "highlight" => Shape::Highlight(boxes()?),
            "underline" | "strike" => Shape::Line { boxes: boxes()?, through: m["kind"] == "strike" },
            "draw" => Shape::Draw {
                lines: serde_json::from_value(m["lines"].clone()).ok()?,
                width: m["width"].as_f64()?,
            },
            "shape" => Shape::Figure {
                figure: FIGURES.iter().find(|(n, _)| m["figure"] == *n)?.1,
                from: serde_json::from_value(m["from"].clone()).ok()?,
                to: serde_json::from_value(m["to"].clone()).ok()?,
                width: m["width"].as_f64()?,
            },
            "text" => Shape::Text {
                at: [m["spot"][0].as_f64()?, m["spot"][1].as_f64()?],
                size: m["size"].as_f64()?,
                wide: m["wide"].as_f64()?,
            },
            "stamp" => Shape::Stamp { at: [m["spot"][0].as_f64()?, m["spot"][1].as_f64()?], size: m["size"].as_f64()? },
            "picture" => Shape::Picture {
                from: serde_json::from_value(m["from"].clone()).ok()?,
                to: serde_json::from_value(m["to"].clone()).ok()?,
                // none: the one the file has, elsewhere
                photo: if m["picture"].is_null() { None } else { Some(photos.get(int(&m["picture"])?)?.clone()) },
            },
            // only one of the file's: its kind and look are not asked of the window
            "kept" => Shape::Kept(Kept {
                kind: "",
                from: serde_json::from_value(m["from"].clone()).ok()?,
                to: serde_json::from_value(m["to"].clone()).ok()?,
                lines: vec![],
                grows: false,
                worded: false,
                mixed: false,
            }),
            "note" => Shape::Note([m["spot"][0].as_f64()?, m["spot"][1].as_f64()?]),
            _ => return None,
        };
        let mark = Mark { color: color(&m["color"])?, shape, text: m["text"].as_str()?.to_string() };
        Some((int(&m["page"])?, if m["was"].is_null() { Change::On(mark) } else { Change::To(int(&m["was"])?, mark) }))
    });
    let none = vec![];
    let said = marks["answers"].as_array().unwrap_or(&none).iter().map(|a| Some((int(&a[0])?, Change::Answer(int(&a[1])?, a[2].as_str()?.to_string()))));
    gone.chain(new).chain(said).collect()
}

fn bounds(b: &Value) -> Option<Bounds> {
    let v = b.as_array()?.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()?;
    v.try_into().ok()
}

// "#rrggbb"
fn color(c: &Value) -> Option<[u8; 3]> {
    let hex = c.as_str()?.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

// a change to the links of a page: `{ page, box, to }` puts one on, `{ page, at, box?, to? }` changes the page's link
// `at`, and `{ page, at, off: true }` takes it off. `to`: `{ page, down? }` or `{ address }`, one of the web or of mail
fn linked(c: &Value) -> Option<(usize, Linked)> {
    let number = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    let page = number(&c["page"])?;
    let place = if c["box"].is_null() { None } else { Some(serde_json::from_value::<Bounds>(c["box"].clone()).ok()?) };
    let to = &c["to"];
    let goal = if to.is_null() { None } else if to["address"].is_null() { Some(Goal::Page(number(&to["page"])?, to["down"].as_f64())) } else { Some(Goal::Address(commonty_pdf::links::address(to["address"].as_str()?.as_bytes())?)) };
    let what = match (c["at"].is_null(), c["off"] == true) {
        (true, false) => Linked::On(place?, goal?),
        (false, true) => Linked::Off(number(&c["at"])?),
        (false, false) => Linked::To(number(&c["at"])?, place, goal),
        _ => return None,
    };
    Some((page, what))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_mended_copy_lacks_is_said_in_plain_words() {
        let says = |l: Lost| lost_said(&l);
        assert_eq!(says(Lost::default()), "Everything in it could be saved.");
        assert_eq!(says(Lost { pages: 1, partly: vec![3], form: true, ..Lost::default() }), "1 page could not be found. On page 4, words, pictures or links may be missing. Not all of its form could be read.");
        assert_eq!(says(Lost { pages: 2, perhaps_more: true, placed: 3, partly: (0..9).collect(), contents: true, form: true, files: true, ..Lost::default() }),
            "2 pages could not be found. It may have had more pages. On pages 1, 2, 3, 4, 5 and 4 more, words, pictures or links may be missing. Check the order of the pages: the place of 3 pages was not sure. Not all of its contents list, form and attached files could be read.");
        assert_eq!(says(Lost { perhaps_these: true, perhaps_details: true, ..Lost::default() }), "If it had a contents list, a form, attached files, a title and an author, they are lost.");
    }
}
