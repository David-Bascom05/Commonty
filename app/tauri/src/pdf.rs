//! The PDF viewer in the window (docs/design/pdf.md, The viewer's door): what
//! `commonty-shared-pdf` holds of the PDFs open is held here in the device's
//! memory of the sitting, so that a lock drops every one, and each picture
//! is drawn on a thread of the sitting, off the window's thread.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_shared_pdf::{Failure, Sessions};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The PDFs open in this sitting
#[derive(Default)]
struct Open(Sessions);

impl OfSitting for Open {
    const APP: &'static str = "pdf";
}

fn sessions<R>(device: &Device, f: impl FnOnce(&Sessions) -> R) -> Result<R, String> {
    let s = device.this_sitting().ok_or("locked")?;
    s.memory(|o: &mut Open| f(&o.0)).ok_or_else(|| "locked".to_string())
}

/// What the window asks of a PDF an app opened with `open`
pub fn handle(device: &Device, action: &Value) -> Result<Value, String> {
    sessions(device, |s| s.handle(action))?
}

/// What an app's own command does to show a PDF: the bytes it read its own
/// way, the session id for the window code (`mountPdf`), or why it cannot be
/// shown (the app then shows its file card)
pub fn open(device: &Device, bytes: Vec<u8>) -> Result<u64, String> {
    sessions(device, |s| s.open(bytes, &commonty_pdf::Cancel::new()).map_err(|e: Failure| e.to_string()))?
}

// pages being drawn at once: the rest wait their turn, so that scrolling a long
// PDF does not draw a screenful of pages together
static DRAWING: AtomicUsize = AtomicUsize::new(0);
const AT_ONCE: usize = 3;
const WAIT_MS: u64 = 10_000;

/// The `pdf:` scheme: "/<session>/<page>/<scale>" answers with that page as a
/// PNG, drawn on a thread of this sitting, stoppable and bounded in time
pub fn scheme(device: Device, path: String, responder: tauri::UriSchemeResponder) {
    let responder = Arc::new(std::sync::Mutex::new(Some(responder)));
    let answer = {
        let responder = responder.clone();
        move |status: u16, body: Vec<u8>| {
            let taken = responder.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(r) = taken {
                let mut b = tauri::http::Response::builder().status(status);
                if status == 200 {
                    b = b.header("content-type", "image/png").header("cache-control", "no-store");
                }
                if let Ok(resp) = b.body(body) {
                    r.respond(resp);
                }
            }
        }
    };
    let started = {
        let answer = answer.clone();
        device.behind("pdf", move |sitting| {
            let mut it = path.trim_start_matches('/').split('/');
            let asked = (|| Some((it.next()?.parse::<u64>().ok()?, it.next()?.parse::<usize>().ok()?, it.next()?.parse::<f64>().ok()?)))();
            let Some((id, page, scale)) = asked else { return answer(404, b"bad address".to_vec()) };
            // the viewer is taken out of the sitting's memory, and drawn outside it
            let Some(Some(viewer)) = sitting.memory(|o: &mut Open| o.0.get(id)) else { return answer(404, b"not open".to_vec()) };
            let waited = std::time::Instant::now();
            while DRAWING.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
                DRAWING.fetch_sub(1, Ordering::SeqCst);
                if !sitting.now() || waited.elapsed().as_millis() as u64 > WAIT_MS {
                    return answer(503, b"busy".to_vec());
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let stop = commonty_pdf::Cancel::new();
            let out = viewer.tile(page, scale, &stop);
            DRAWING.fetch_sub(1, Ordering::SeqCst);
            match out {
                Ok(png) if sitting.now() => answer(200, png),
                Ok(_) => answer(404, b"locked".to_vec()),
                Err(e) => answer(404, e.to_string().into_bytes()),
            }
        })
    };
    if !started {
        answer(404, b"locked".to_vec());
    }
}
