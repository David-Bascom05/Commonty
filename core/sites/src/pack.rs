//! What a build made, as a deployment's files. The build ran code nobody
//! checked, so its names and bytes are taken as a stranger's. Files are given
//! one by one from the job's archive, so nothing is written to the device's
//! disk and no link is followed.

use crate::record::{MOST_FILES, MOST_SERVER};
use crate::rules::{name_ok, Rules, HEADERS, REDIRECTS};
use crate::way::Way;
use commonty_buckets::public::{Chunk, File};
use flate2::{write::GzEncoder, Compression};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};

pub const CHUNK: usize = 4 << 20;
pub const MOST_BYTES: u64 = 1 << 30;

const MOST_RULES: u64 = 256 << 10;

/// Smaller than this a file fits one packet as it is.
const WORTH: usize = 1_400;

const VIDEO: [&str; 9] = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "mpg", "mpeg", "ts"];

/// Puts a chunk's bytes in storage and answers with what opens it there.
pub type Store<'a> = dyn FnMut(&[u8]) -> Result<String, String> + 'a;

#[derive(Debug)]
pub struct Pack {
    way: Way,
    pub files: BTreeMap<String, File>,
    pub gzip: BTreeMap<String, File>,
    /// Every file's size, uncompressed.
    pub bytes: u64,
    /// Of those, pictures, audio and other files that are not a page's text.
    pub media: u64,
    /// What `_redirects` and `_headers` in the built folder say.
    pub rules: Rules,
    /// Names left out: hidden files, which a site made of a whole repository
    /// would otherwise publish (`.env`, `.git`).
    pub left_out: Vec<String>,
    /// The archive of what runs, if the build left one.
    pub server: Option<File>,
}

fn hidden(name: &str) -> bool {
    name.split('/').any(|p| p.starts_with('.')) && !name.starts_with(".well-known/")
}

/// A film's first bytes: MP4 and QuickTime (AVIF and HEIC pictures begin the
/// same but name their own kind), Matroska and WebM.
fn film(b: &[u8]) -> bool {
    let brand = b.get(4..8).filter(|t| *t == b"ftyp").and(b.get(8..12));
    brand.is_some_and(|k| ![&b"avif"[..], b"avis", b"heic", b"heix", b"mif1", b"M4A "].contains(&k)) || b.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
}

pub fn kind(name: &str) -> &'static str {
    let ext = name.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map_or("", |(_, e)| e).to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" | "md" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

/// Text, by its kind: what a page is made of, and what compresses.
fn text(kind: &str) -> bool {
    kind.starts_with("text/") || ["application/json", "application/manifest+json", "application/xml", "image/svg+xml", "application/wasm", "font/ttf", "font/otf"].contains(&kind)
}

fn cut(bytes: &[u8], kind: &str, now: u64, store: &mut Store) -> Result<File, String> {
    let mut chunks = Vec::new();
    for part in bytes.chunks(CHUNK) {
        let key = store(part)?;
        chunks.push(Chunk { hash: hex::encode(Sha256::digest(part)), len: part.len() as u64, key });
    }
    let etag = hex::encode(Sha256::digest(bytes));
    Ok(File { size: bytes.len() as u64, etag, modified: now, kind: kind.into(), chunks })
}

/// The bytes compressed, when that saves a tenth or more.
fn smaller(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut z = GzEncoder::new(Vec::new(), Compression::best());
    z.write_all(bytes).ok()?;
    z.finish().ok().filter(|z| z.len() < bytes.len() / 10 * 9)
}

const MIB: u64 = 1 << 20;

impl Pack {
    /// For visitors who come by `way`, which says what it carries.
    pub fn new(way: Way) -> Pack {
        Pack { way, files: BTreeMap::new(), gzip: BTreeMap::new(), bytes: 0, media: 0, rules: Rules::default(), left_out: Vec::new(), server: None }
    }

    /// Takes the archive of what runs, as it is: nothing on this device looks
    /// into what a build nobody checked packed.
    pub fn add_server(&mut self, from: &mut dyn Read, now: u64, store: &mut Store) -> Result<(), String> {
        if self.server.is_some() {
            return Err("the build left two servers".into());
        }
        let (mut chunks, mut whole, mut size) = (Vec::new(), Sha256::new(), 0u64);
        loop {
            let mut part = Vec::new();
            from.take(CHUNK as u64).read_to_end(&mut part).map_err(|e| format!("the server: {e}"))?;
            if part.is_empty() {
                break;
            }
            size += part.len() as u64;
            if size > MOST_SERVER {
                return Err(format!("the server and its packages are over {} MiB, the most one can be", MOST_SERVER / MIB));
            }
            whole.update(&part);
            chunks.push(Chunk { hash: hex::encode(Sha256::digest(&part)), len: part.len() as u64, key: store(&part)? });
        }
        self.server = Some(File { size, etag: hex::encode(whole.finalize()), modified: now, kind: "application/gzip".into(), chunks });
        Ok(())
    }

    /// Takes one file. An error ends the deployment: what is live stays.
    pub fn add(&mut self, name: &str, from: &mut dyn Read, now: u64, store: &mut Store) -> Result<(), String> {
        let name = name.strip_prefix("./").unwrap_or(name);
        if !name_ok(name) {
            return Err(format!("{name:?} is not a file name a site can have"));
        }
        if hidden(name) {
            self.left_out.push(name.into());
            return Ok(());
        }
        if name == REDIRECTS || name == HEADERS {
            let mut text = String::new();
            from.take(MOST_RULES + 1).read_to_string(&mut text).map_err(|e| format!("{name}: {e}"))?;
            if text.len() as u64 > MOST_RULES {
                return Err(format!("{name} is over {} KiB", MOST_RULES >> 10));
            }
            return if name == REDIRECTS { self.rules.read_redirects(&text) } else { self.rules.read_headers(&text) };
        }
        if self.files.contains_key(name) {
            return Err(format!("{name} is there twice"));
        }
        if self.files.len() >= MOST_FILES {
            return Err(format!("a site has at most {MOST_FILES} files"));
        }
        let mut bytes = Vec::new();
        let most = self.way.file;
        from.take(most + 1).read_to_end(&mut bytes).map_err(|e| format!("{name}: {e}"))?;
        if bytes.len() as u64 > most {
            return Err(format!("{name} is over {} MiB, the most one file of a site can be. {}", most / MIB, self.way.instead));
        }
        let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
        // a .ts file is TypeScript more often than a film
        if !self.way.video && (film(&bytes) || (VIDEO.contains(&ext.as_str()) && (ext != "ts" || bytes.first() == Some(&0x47)))) {
            return Err(format!("{name} is a video, which a site cannot serve. {}", self.way.instead));
        }
        self.bytes += bytes.len() as u64;
        if self.bytes > MOST_BYTES {
            return Err("a site holds at most 1 GiB".into());
        }
        let kind = kind(name);
        if !text(kind) {
            self.media += bytes.len() as u64;
            if self.media > self.way.media {
                return Err(format!("{name} takes the site's pictures, audio and downloads over {} MiB together. {}", self.way.media / MIB, self.way.instead));
            }
        }
        let file = cut(&bytes, kind, now, store)?;
        if let Some(z) = Some(&bytes).filter(|b| b.len() > WORTH && text(kind)).and_then(|b| smaller(b)) {
            self.gzip.insert(name.into(), cut(&z, kind, now, store)?);
        }
        self.files.insert(name.into(), file);
        Ok(())
    }
}
