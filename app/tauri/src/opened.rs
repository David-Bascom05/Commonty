//! What the shared file viewer (app/web/shared/file/) reads of an open file, by
//! address in the window's `photo:` scheme (files_open.rs): "/<token>/fv/..." a
//! part of its bytes, a page's file too, and "/<token>/fs/..." what the app
//! makes of a 3D file or a DWG (core/shapes), whole. "mv" is a movie's, so a
//! mail's attachment has "ev" and "es", named "<message> <which>". A file of one of
//! the member's repositories has "gv" and "gx", named by the repository, the
//! commit and the path: another version never answers at the same address.
use commonty_app_device::{device::Device, played::Played, sitting::OfSitting};
use commonty_app_git::git::GitExt;
use commonty_app_mail::mail::MailExt;
use commonty_app_pages::attach::{is_page_file, PageFilesExt, DROP_MOST};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The most given at once, as for the person's own files
const PART: usize = 4 << 20;

/// The page's file read last, while more of it is asked for
#[derive(Default)]
struct Read(Option<(String, Arc<Vec<u8>>)>);
impl OfSitting for Read {
    const APP: &'static str = "files";
}

/// Takes no more than it may: a large file ends the read, and never fills the memory
struct UpTo { bytes: Vec<u8>, most: usize }
impl Write for UpTo {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len() + b.len() > self.most { return Err(std::io::Error::other("too large to show")); }
        self.bytes.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

fn of_page(device: &Device, name: &str, most: usize) -> Result<Vec<u8>, String> {
    let mut to = UpTo { bytes: Vec::new(), most };
    device.page_file_to(name, &mut to)?;
    Ok(to.bytes)
}

/// Which attachment of which message an address names
fn attached(name: &str) -> Result<(&str, usize), String> {
    name.rsplit_once(' ').and_then(|(id, n)| Some((id, n.parse().ok()?))).ok_or_else(|| "no such attachment".into())
}

type Ask<'a> = &'a dyn Fn(serde_json::Value) -> Result<serde_json::Value, String>;

/// A piece of a repository's file, or of its shapes, as Git hands it over
/// (`Action::Bytes`, checked by Git): from `from` on, how large all of it is,
/// and which bytes these are
fn git_piece(ask: Ask, (repo, at, path): (&str, &str, &str), shapes: bool, from: u64) -> Result<(Vec<u8>, u64, String), String> {
    let v = ask(serde_json::json!({ "do": "bytes", "repo": repo, "ref": at, "path": path, "from": from, "shapes": shapes }))?;
    let bytes = v["data"].as_str().and_then(commonty_projects::zip::unb64).ok_or("this file can't be read")?;
    Ok((bytes, v["size"].as_u64().ok_or("this file can't be read")?, v["id"].as_str().unwrap_or_default().into()))
}

/// The file an address names: "<repository>\0<commit>\0<path>"
pub fn git_part(ask: Ask, name: &str, shapes: bool, start: u64, len: u64) -> Result<Played, String> {
    let mut of = name.splitn(3, '\0');
    let (Some(repo), Some(at), Some(path)) = (of.next(), of.next(), of.next()) else { return Err("no such file".into()) };
    let (mut bytes, total, _) = git_piece(ask, (repo, at, path), shapes, start)?;
    bytes.truncate(usize::try_from(len).unwrap_or(usize::MAX));
    if bytes.is_empty() { return Err("past the file's end".into()); }
    Ok(Played { bytes, start, total })
}

/// All of a repository's file, of one version
pub fn git_whole(ask: Ask, repo: &str, at: &str, path: &str, to: &mut dyn Write) -> Result<(), String> {
    let (mut had, mut which) = (0, None);
    loop {
        let (bytes, total, id) = git_piece(ask, (repo, at, path), false, had)?;
        if *which.get_or_insert(id.clone()) != id { return Err("the file changed while it was read".into()); }
        had += bytes.len() as u64;
        to.write_all(&bytes).map_err(|e| commonty_app_core::files::plain(&e))?;
        if had >= total { return Ok(()); }
        if bytes.is_empty() { return Err("this file can't be read".into()); }
    }
}

pub fn part(device: &Device, path: &str, start: u64, len: u64) -> Result<Played, String> {
    let (kind, name) = device.files_address(path)?;
    if kind == "ev" {
        let (id, index) = attached(&name)?;
        return device.attachment_part(id, index, start, len);
    }
    if kind == "gv" || kind == "gx" {
        let sitting = device.this_sitting().ok_or("locked")?;
        let p = git_part(&|a| device.git(commonty_app_git::git::action(a)?), &name, kind == "gx", start, len)?;
        return if sitting.now() { Ok(p) } else { Err("locked".into()) };
    }
    if !is_page_file(&name) { return device.file_part(&name, start, len); }
    let sitting = device.this_sitting().ok_or("locked")?;
    let had = sitting.memory(|r: &mut Read| r.0.take()).ok_or("locked")?.filter(|(n, _)| *n == name);
    let all = match had {
        Some((_, all)) => all,
        None => Arc::new(of_page(device, &name, DROP_MOST)?),
    };
    let total = all.len();
    let at = usize::try_from(start).ok().filter(|at| *at < total).ok_or("past the file's end")?;
    let end = total.min(at + PART.min(usize::try_from(len).unwrap_or(PART)));
    let bytes = all[at..end].to_vec();
    // its last part given, it is let go
    if end < total { sitting.memory(|r: &mut Read| r.0 = Some((name, all))).ok_or("locked")?; }
    Ok(Played { bytes, start, total: total as u64 })
}

/// The file whose shapes were asked for last: going on to another ends the one
/// before, so stepping through a folder never leaves a row of them running
static LAST: AtomicU64 = AtomicU64::new(0);

pub fn shapes(device: &Device, path: &str) -> Result<Played, String> {
    let (kind, name) = device.files_address(path)?;
    let sitting = device.this_sitting().ok_or("locked")?;
    let mine = LAST.fetch_add(1, Ordering::SeqCst) + 1;
    let still = || sitting.now() && LAST.load(Ordering::SeqCst) == mine;
    let mail = kind == "es";
    let alone = mail || is_page_file(&name);
    // (a whole message is smaller than MOST)
    let (name, file) = if mail { let (id, index) = attached(&name)?; device.attachment(id, index)? }
        else if alone { let file = of_page(device, &name, commonty_shapes::MOST)?; (name, file) }
        else { let file = device.file_whole(&name, commonty_shapes::MOST as u64)?; (name, file) };
    // what a .fg names: the person's own files, and a folder's by name. A page's
    // file and a mail's have none beside them: another's file never names the person's
    let mut beside = |at: &str| if alone { Ok(None) } else { device.file_beside(at, commonty_shapes::MOST as u64) };
    let bytes = commonty_shapes::shapes(&name, file, &mut beside, still)?;
    if !sitting.now() { return Err("locked".into()); }
    Ok(Played { start: 0, total: bytes.len() as u64, bytes })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_pages_file_too_large_ends_the_read() {
        let mut to = UpTo { bytes: Vec::new(), most: 10 };
        assert!(std::io::copy(&mut &[1u8; 10][..], &mut to).is_ok());
        assert!(to.write(&[1]).is_err() && to.bytes.len() == 10);
    }

    #[test]
    fn a_repositorys_file_comes_in_parts_and_whole_of_one_version() {
        use base64::Engine;
        let all: Vec<u8> = (0..100).collect();
        let answer = |v: &serde_json::Value, id: String| {
            assert_eq!((v["repo"].as_str(), v["ref"].as_str(), v["path"].as_str()), (Some("r"), Some("c1"), Some("a/b.pdf")));
            let from = (v["from"].as_u64().unwrap() as usize).min(100);
            Ok(serde_json::json!({ "size": 100, "id": id, "data": base64::engine::general_purpose::STANDARD.encode(&all[from..(from + 30).min(100)]) }))
        };
        let same = |v: serde_json::Value| answer(&v, "x".into());
        let p = git_part(&same, "r\0c1\0a/b.pdf", false, 90, 4).unwrap();
        assert_eq!((p.bytes.as_slice(), p.start, p.total), (&all[90..94], 90, 100));
        assert!(git_part(&same, "r\0c1\0a/b.pdf", false, 100, 4).is_err() && git_part(&same, "r\0c1", false, 0, 4).is_err());
        let mut to = Vec::new();
        git_whole(&same, "r", "c1", "a/b.pdf", &mut to).unwrap();
        assert_eq!(to, all);
        // moved between two pieces: never the two put together
        assert!(git_whole(&|v| answer(&v, v["from"].to_string()), "r", "c1", "a/b.pdf", &mut Vec::new()).is_err());
    }

    #[test]
    fn an_attachment_is_named_by_its_message_and_place() {
        assert_eq!(attached("m-1 a 12"), Ok(("m-1 a", 12)));
        for bad in ["m1", "m1 ", "m1 -1", "m1 x", ""] { assert!(attached(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn nothing_is_read_or_drawn_without_this_sittings_address() {
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::again(tmp.path());
        for path in ["/walk/fv/1-2/61", "/x/fs/1-2/61", "/x/ev/mail/612030", "/x/es/mail/612030", "/x/gv/at/610062", "/", ""] {
            assert!(part(&d, path, 0, 10).is_err() && shapes(&d, path).is_err(), "{path}");
        }
    }
}
