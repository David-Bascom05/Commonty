//! What the shared file viewer (app/web/shared/file/) reads of an open file, by
//! address in the window's `photo:` scheme (files_open.rs): "/<token>/fv/..." a
//! part of its bytes, a page's file too, and "/<token>/fs/..." what the app
//! makes of a 3D file or a DWG (core/shapes), whole. "mv" is a movie's, so a
//! mail's attachment has "ev" and "es", named "<message> <which>".
use commonty_app_device::{device::Device, played::Played, sitting::OfSitting};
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

pub fn part(device: &Device, path: &str, start: u64, len: u64) -> Result<Played, String> {
    let (kind, name) = device.files_address(path)?;
    if kind == "ev" {
        let (id, index) = attached(&name)?;
        return device.attachment_part(id, index, start, len);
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
    fn an_attachment_is_named_by_its_message_and_place() {
        assert_eq!(attached("m-1 a 12"), Ok(("m-1 a", 12)));
        for bad in ["m1", "m1 ", "m1 -1", "m1 x", ""] { assert!(attached(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn nothing_is_read_or_drawn_without_this_sittings_address() {
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::again(tmp.path());
        for path in ["/walk/fv/1-2/61", "/x/fs/1-2/61", "/x/ev/mail/612030", "/x/es/mail/612030", "/", ""] {
            assert!(part(&d, path, 0, 10).is_err() && shapes(&d, path).is_err(), "{path}");
        }
    }
}
