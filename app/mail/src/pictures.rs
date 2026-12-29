//! The pictures of a message that are on other servers (docs/design/email.md,
//! Pictures from other servers). Asked for only by the person's press, for
//! one message, and never in Spam: who has them there sees that it was opened,
//! when and from which address. The app fetches them, public https addresses
//! only (`commonty_web`); the frame gets them as data and loads nothing itself.
//! The last message's stay in memory until the lock, for its print alone: the
//! sender hears of no second look. The message opened again has none.
use crate::lists;
use crate::mail::{entry_in, last_list, raw_of};
use commonty_app_core::message;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_web::{Fetch, Web};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// one picture, and all of a message's
const ONE: usize = 5 << 20;
const ALL: usize = 15 << 20;
/// for all of them together
const WAIT: Duration = Duration::from_secs(20);
const AT_ONCE: usize = 6;
const ACCEPT: &str = "image/webp,image/png,image/jpeg,image/gif";

pub(crate) type Came = Arc<HashMap<String, String>>;

/// What was fetched last, and of which message
#[derive(Default)]
struct Shown(Option<(String, Came)>);
impl OfSitting for Shown {
    const APP: &'static str = "mail";
}

pub(crate) fn keep(s: &Sitting, id: &str, came: Came) {
    s.memory(|had: &mut Shown| had.0 = Some((id.into(), came)));
}

/// The pictures the person had shown in message `id`; none are fetched here
pub(crate) fn shown(d: &Device, id: &str) -> Came {
    let had = d.this_sitting().and_then(|s| s.memory(|had: &mut Shown| had.0.clone())).flatten();
    had.filter(|(of, _)| of == id).map(|(_, came)| came).unwrap_or_default()
}

pub(crate) fn of(d: &Device, id: &str) -> Result<Value, String> {
    let sitting = d.this_sitting();
    let account = d.account_key()?;
    let index = lists::here(d, &last_list(d, &account))?.0;
    let e = entry_in(d, &index.all(), id)?;
    if e.spam == Some(true) {
        return Err("Pictures are not loaded in Spam".into());
    }
    let raw = raw_of(d, &e)?;
    let came = Arc::new(fetch(&Web::within(WAIT).saying("Accept", ACCEPT), &message::show(&raw).remote));
    if let Some(s) = sitting {
        keep(&s, id, came.clone());
    }
    let shown = message::show_with(&raw, &came);
    Ok(json!({ "html": shown.html, "blocked": shown.blocked, "came": came.len() }))
}

// each by its address, those that came in time and are pictures
fn fetch(web: &dyn Fetch, urls: &[String]) -> HashMap<String, String> {
    let (next, size, came) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(HashMap::new()));
    std::thread::scope(|s| {
        for _ in 0..AT_ONCE.min(urls.len()) {
            s.spawn(|| {
                while let Some(url) = urls.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some((bytes, _)) = commonty_web::get(web, url, ONE) else { continue };
                    if size.fetch_add(bytes.len(), Ordering::Relaxed) + bytes.len() > ALL {
                        return;
                    }
                    if let Some(data) = message::picture(&bytes) {
                        came.lock().unwrap_or_else(|e| e.into_inner()).insert(url.clone(), data);
                    }
                }
            });
        }
    });
    came.into_inner().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_web::Fetched;

    const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00rest";

    // answers by what it is given; what was asked for is written down
    struct Fake<F>(F, Mutex<Vec<String>>);
    impl<F: Fn(&str) -> (u16, Option<&'static str>, Vec<u8>) + Send + Sync> Fetch for Fake<F> {
        fn get(&self, url: &str, _: usize) -> Result<Fetched, String> {
            self.1.lock().unwrap().push(url.to_string());
            let (status, to, body) = (self.0)(url);
            Ok(Fetched { status, location: to.map(str::to_string), body })
        }
    }

    #[test]
    fn only_pictures_come_and_only_from_https() {
        let web = Fake(
            |url: &str| match url {
                "https://a.example/dot.gif" | "https://b.example/dot.gif" => (200, None, GIF.to_vec()),
                "https://a.example/moved" => (302, Some("//b.example/dot.gif"), vec![]),
                "https://a.example/plain" => (302, Some("http://a.example/dot.gif"), vec![]),
                "https://a.example/home" => (302, Some("https://192.168.1.1/dot.gif"), vec![]),
                "https://a.example/svg" => (200, None, b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec()),
                "https://a.example/page" => (200, None, b"<html>".to_vec()),
                "https://a.example/big" => (200, None, [GIF, &vec![0; ONE][..]].concat()),
                _ => (404, None, GIF.to_vec()),
            },
            Mutex::default(),
        );
        let all = ["dot.gif", "moved", "plain", "home", "svg", "page", "big", "gone"].map(|p| format!("https://a.example/{p}"));
        let never = ["https://a.example:8443/x", "https://u:p@a.example/x", "http://a.example/x", "https://127.0.0.1/x", "https://printer.local/x"].map(String::from);
        let came = fetch(&web, &[&all[..], &never].concat());
        let mut names: Vec<_> = came.keys().map(String::as_str).collect();
        names.sort();
        assert_eq!(names, ["https://a.example/dot.gif", "https://a.example/moved"]);
        assert!(came.values().all(|d| d.starts_with("data:image/gif;base64,")));
        let asked = web.1.into_inner().unwrap();
        assert_eq!(asked.len(), all.len() + 1, "{asked:?}");
        assert!(!asked.iter().any(|u| never.contains(u) || u.contains("192.168")), "{asked:?}");
    }

    #[test]
    fn all_together_have_an_end() {
        let big = [GIF, &vec![0; 4 << 20][..]].concat();
        let all: Vec<String> = (0..30).map(|i| format!("https://a.example/{i}")).collect();
        let web = Fake(|_: &str| (200, None, big.clone()), Mutex::default());
        assert_eq!(fetch(&web, &all).len(), ALL / big.len());
        assert!(web.1.into_inner().unwrap().len() <= ALL / big.len() + AT_ONCE, "asked for after the room was used up");
    }
}
