//! The walk's Translate (docs/design/translator.md, The screen): the real
//! service and the stand-in engine, with a made-up phone whose microphone
//! hears silence, and model files downloaded from a server on this machine
use commonty_app_translate::models::{Manifest, OPTIONS};
use commonty_app_translate::voice::{Utterance, Voice};
use commonty_app_translate::{Host, Translate};
use commonty_translate::pack::{File, Part};
use commonty_translate::standin::Plan;
use commonty_translate::{Engine, Lang};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

// the microphone opened this many times: a thread stops once another has
static MIC: AtomicU64 = AtomicU64::new(0);
// a quarter of a second of sound, every 60 ms: faster than speech
const SOUND: usize = 3840;

struct Phone;

impl Host for Phone {
    fn memory(&self) -> Option<u64> {
        Some(12_000_000_000)
    }
    fn metered(&self) -> bool {
        false
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::spawn(work);
        true
    }
    fn sitting(&self) -> u64 {
        0
    }
    fn mic_start(&self, _: bool) -> Result<(), String> {
        let mine = MIC.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            while MIC.load(Ordering::SeqCst) == mine {
                if let Some(t) = THE.get() {
                    t.hear(&[0; SOUND]);
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        });
        Ok(())
    }
    fn mic_stop(&self) {
        MIC.fetch_add(1, Ordering::SeqCst);
    }
    fn voice(&self) -> &dyn Voice {
        self
    }
}

// a phone with an English voice and no Mandarin one, and no earbuds
impl Voice for Phone {
    fn can(&self) -> bool {
        true
    }
    fn missing(&self, lang: Lang) -> bool {
        lang == Lang::Zh
    }
    fn earbuds(&self) -> bool {
        false
    }
    fn say(&self, u: &Utterance) {
        let id = u.id;
        std::thread::spawn(move || {
            if let Some(t) = THE.get() {
                t.said(id);
            }
        });
    }
    fn hush(&self) {}
    fn settings(&self) {}
}

const FILES: [(&str, usize); 2] = [("listen.bin", 1_200_000), ("translate.gguf", 2_300_000)];

// the files, served on this machine, slowly enough to be seen arriving
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port on this machine");
    let address = format!("http://{}/", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let Ok(read) = stream.try_clone() else { continue };
            let mut lines = BufReader::new(read).lines();
            let Some(Ok(first)) = lines.next() else { continue };
            while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
            let name = first.split(['/', ' ']).nth(2).unwrap_or_default();
            let size = FILES.iter().find(|f| f.0 == name).map_or(0, |f| f.1);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
            for part in vec![0u8; size].chunks(size / 8 + 1) {
                std::thread::sleep(Duration::from_millis(60));
                if stream.write_all(part).is_err() {
                    break;
                }
            }
        }
    });
    address
}

static THE: OnceLock<Arc<Translate>> = OnceLock::new();

fn translator() -> &'static Arc<Translate> {
    THE.get_or_init(|| {
        // the walk's own folder, empty at the start
        #[cfg(target_os = "android")]
        let base = commonty_app_device::android::files_dir().unwrap_or_default();
        #[cfg(not(target_os = "android"))]
        let base = std::env::temp_dir();
        let dir = base.join(format!("walk-translate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sha256 = |size| Sha256::digest(vec![0u8; size]).iter().map(|b| format!("{b:02x}")).collect();
        let files = FILES.iter().map(|&(name, size)| File { name: name.into(), size: size as u64, sha256: sha256(size), part: Part::Translate, model: String::new() }).collect();
        let manifest = Manifest { address: serve(), files };
        let load = Box::new(|_: &Path| Engine::stand_in(OPTIONS, Plan::default()));
        Arc::new(Translate::new(dir, manifest, load, Box::new(Phone)))
    })
}

pub fn translate(action: &Value) -> Result<Value, String> {
    if action["do"] == "save" {
        return translator().save(action["when"].as_str().unwrap_or_default(), |_, _| Ok(()));
    }
    translator().handle(action)
}

/// The walk locked: as the device tells the real one (hooks.rs)
pub fn locked() {
    if let Some(t) = THE.get() {
        t.forget();
    }
}
