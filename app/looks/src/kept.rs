//! What an app's pictures show, for one that has files and no storage of
//! its own for it (Files, Mail): on this device alone, in the sealed file the
//! search's texts are kept in (commonty_app_device::shelf), one for each app.
//! Photos shares its numbers among the person's devices and keeps them itself.
use crate::{files, here, words, Blind, Eyes};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use commonty_app_device::device::Device;
use commonty_app_device::shelf::{self, Kept, Shelf, Shelved};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_looks::vectors::{Many, Small};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// So alike at least are a picture and words that mean it (photos-search.md, Accuracy)
pub const ALIKE: f32 = 0.06;
const THREADS: usize = 4;
/// Nothing is looked at below this much of the battery
const LOW: u8 = 30;

/// Whether its name says that the model can look at it
pub fn is_picture(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| ["jpg", "jpeg", "png", "webp", "gif"].iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// What a picture's numbers are kept under: what is in its file, and the model. Another model's are never met
pub fn id_of(content: &str) -> Arc<str> {
    format!("{content} {}", hex(&files().model().id)).into()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

// one that shows nothing that can be read is kept too, and not looked at again
fn written(v: Option<&Small>) -> String {
    v.map_or_else(String::new, |v| STANDARD.encode(v.by.to_le_bytes().into_iter().chain(v.of.iter().map(|n| n.to_le_bytes()[0])).collect::<Vec<_>>()))
}
fn read(text: &str) -> Option<Small> {
    let b = STANDARD.decode(text).ok()?;
    let (by, of) = b.split_first_chunk::<4>()?;
    Some(Small { by: f32::from_le_bytes(*by), of: of.iter().map(|n| i8::from_le_bytes([*n])).collect() })
}

/// The pictures as they were last read
struct Read<A>(Option<Arc<Near>>, PhantomData<A>);
impl<A> Default for Read<A> {
    fn default() -> Read<A> {
        Read(None, PhantomData)
    }
}
impl<A: Shelved> OfSitting for Read<A> {
    const APP: &'static str = A::APP;
}
#[derive(Clone)]
struct Near {
    /// of which state of the file, and how many of its parts: what comes in is a part more
    of: (u64, usize),
    many: Many,
    who: Vec<Arc<str>>,
}

fn all<A: Shelved>(s: &Sitting, shelf: &Shelf) -> Option<Arc<Near>> {
    let now = (shelf.turn(), shelf.parts());
    let last = s.memory(|r: &mut Read<A>| r.0.clone().filter(|n| n.of.0 == now.0 && n.of.1 <= now.1))?;
    if let Some(n) = last.as_ref().filter(|n| n.of == now) {
        return Some(n.clone());
    }
    let model = hex(&files().model().id);
    let mut n = last.map_or_else(|| Near { of: (now.0, 0), many: Many::new(files().wide as usize), who: Vec::new() }, |n| (*n).clone());
    for part in n.of.1..now.1 {
        // (a damaged part is left out, and its pictures with it)
        shelf.each(part, &mut |id, text| {
            if id.ends_with(&model) && read(text).is_some_and(|v| n.many.push(&v)) {
                n.who.push(id.clone());
            }
        });
    }
    n.of = now;
    let n = Arc::new(n);
    s.memory(|r: &mut Read<A>| r.0 = Some(n.clone()))?;
    Some(n)
}

/// The pictures that look like these words, by their ids, the nearest first. Nothing for one or two Latin letters,
/// which mean nothing yet
pub fn like<A: Shelved>(s: &Sitting, line: &str) -> Vec<Arc<str>> {
    if line.is_ascii() && line.trim().len() < 3 {
        return Vec::new();
    }
    let Some(shelf) = shelf::of::<A>(s.device()).filter(|s| s.parts() > 0) else { return Vec::new() };
    let v = match words(s, line) {
        Ok(Some(v)) => v,
        Ok(None) => return Vec::new(),
        Err(e) => {
            if s.now() {
                eprintln!("{}: nothing found by its looks: {e}", A::APP);
            }
            return Vec::new();
        }
    };
    let Some(all) = all::<A>(s, &shelf) else { return Vec::new() };
    let mut near: Vec<(f32, &Arc<str>)> = all.many.near(&v, THREADS).into_iter().zip(&all.who).filter(|(n, _)| *n >= ALIKE).collect();
    near.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    near.into_iter().map(|(_, id)| id.clone()).collect()
}

/// One picture looked at, for `shelf::add`. An error: nothing looks any more
pub fn look(eyes: &Eyes, id: Arc<str>, file: &[u8]) -> Result<Kept, String> {
    let v = match eyes.look(file) {
        Ok(v) => Some(v),
        Err(Blind::This(_)) => None,
        Err(Blind::Gone(e)) => return Err(e),
    };
    Ok(Kept { id, text: written(v.as_ref()), whole: true })
}

/// Something with no picture in it that can be looked at, so that it is not opened for one again
pub fn nothing(id: Arc<str>) -> Kept {
    Kept { id, text: String::new(), whole: true }
}

/// Pictures that are `gone` go; all of them where there is no model, as after the person switched it off
pub fn tidy<A: Shelved>(d: &Device, gone: &dyn Fn(&str) -> bool) {
    let none = !here(d);
    shelf::tidy::<A>(d, &|id| none || gone(id));
}

/// How long to rest after so much work behind the window. None: the battery is low
pub fn rests(worked: Duration) -> Option<Duration> {
    Some(match commonty_power::on_battery(Path::new("/sys/class/power_supply")) {
        Some(b) if b.percent.is_some_and(|p| p < LOW) => return None,
        Some(_) => worked * 3,
        None => worked / 2,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_and_anything_else_is_nothing() {
        let v = Small { by: 0.0123, of: (-64..64).collect() };
        assert_eq!(read(&written(Some(&v))), Some(v));
        for bad in [written(None).as_str(), "AAA=", "no numbers", "é"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
