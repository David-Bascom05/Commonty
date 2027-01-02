//! The walk's Translate (docs/design/translator.md, The screen): the real
//! service and the stand-in engine, with a made-up phone whose microphone
//! hears silence, and model files downloaded from a server on this machine
use commonty_app_translate::models::Manifest;
use commonty_app_translate::voice::{Utterance, Voice};
use commonty_app_translate::{Host, Translate};
use commonty_translate::pack::{File, Part};
use commonty_translate::{Engine, Lang};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

// the microphone opened this many times: a thread stops once another has
static MIC: AtomicU64 = AtomicU64::new(0);
// the network the files come over: fine, gone, or cut off half way
static NET: AtomicU8 = AtomicU8::new(0);
// the talk it was opened for last
static TALK: AtomicU64 = AtomicU64::new(0);
// whether the person refuses the microphone
static REFUSED: AtomicBool = AtomicBool::new(false);
const FINE: u8 = 0;
const GONE: u8 = 1;
const HALF: u8 = 2;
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
    fn used(&self) {}
    // the folder a person picks holds the right files
    fn pick(&self, into: &Path, files: &[File]) -> Result<bool, String> {
        for f in files {
            std::fs::write(into.join(format!("{}.picked", f.name)), vec![0u8; f.size as usize]).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }
    fn mic_ask(&self) -> Result<(), String> {
        if REFUSED.load(Ordering::SeqCst) { Err("Allow the microphone to translate.".into()) } else { Ok(()) }
    }
    fn mic_settings(&self) {}
    fn mic_start(&self, _: bool, talk: u64) -> Result<(), String> {
        TALK.store(talk, Ordering::SeqCst);
        let mine = MIC.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            while MIC.load(Ordering::SeqCst) == mine {
                if let Some(t) = now() {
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
            if let Some(t) = now() {
                t.said(id);
            }
        });
    }
    fn pace(&self, _: u64, _: u32) {}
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
            let net = NET.load(Ordering::SeqCst);
            if net == GONE {
                continue;
            }
            let name = first.split(['/', ' ']).nth(2).unwrap_or_default();
            let size = FILES.iter().find(|f| f.0 == name).map_or(0, |f| f.1);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
            let sent = if net == HALF { size / 2 } else { size };
            for part in vec![0u8; sent].chunks(size / 8 + 1) {
                std::thread::sleep(Duration::from_millis(60));
                if stream.write_all(part).is_err() {
                    break;
                }
            }
        }
    });
    address
}

// a phone's release build has no scripted words, and walks no translator
#[cfg(any(not(target_os = "android"), feature = "stand-in"))]
fn scripted() -> Result<Engine, commonty_translate::Error> {
    Engine::stand_in(Default::default())
}
#[cfg(all(target_os = "android", not(feature = "stand-in")))]
fn scripted() -> Result<Engine, commonty_translate::Error> {
    Err(commonty_translate::Error::Unsupported)
}

// the translator until the walk locks; the next one finds the files there
static THE: Mutex<Option<Arc<Translate>>> = Mutex::new(None);

fn now() -> Option<Arc<Translate>> {
    THE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn translator() -> Arc<Translate> {
    static HOME: OnceLock<(PathBuf, Manifest)> = OnceLock::new();
    let (dir, manifest) = HOME.get_or_init(|| {
        // the walk's own folder, empty at the start
        #[cfg(target_os = "android")]
        let base = commonty_app_device::android::files_dir().unwrap_or_default();
        #[cfg(not(target_os = "android"))]
        let base = std::env::temp_dir();
        let dir = base.join(format!("walk-translate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sha256 = |size| Sha256::digest(vec![0u8; size]).iter().map(|b| format!("{b:02x}")).collect();
        let files = FILES.iter().map(|&(name, size)| File { name: name.into(), size: size as u64, sha256: sha256(size), part: Part::Translate, model: String::new() }).collect();
        (dir, Manifest { address: serve(), files })
    });
    let new = || Arc::new(Translate::new(dir.clone(), manifest.clone(), Box::new(|_: &Path| scripted()), Box::new(Phone)));
    THE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(new).clone()
}

pub fn translate(action: &Value) -> Result<Value, String> {
    // the walk's own: what the network does next
    if let Some(net) = action["net"].as_str() {
        NET.store(match net { "gone" => GONE, "half" => HALF, _ => FINE }, Ordering::SeqCst);
        return translator().handle(&serde_json::json!({ "do": "state" }));
    }
    // and the phone: the microphone refused, or taken by a call
    if let Some(refused) = action["refused"].as_bool() {
        REFUSED.store(refused, Ordering::SeqCst);
        return translator().handle(&serde_json::json!({ "do": "state" }));
    }
    if let Some(held) = action["held"].as_bool() {
        translator().held(TALK.load(Ordering::SeqCst), held);
        return translator().handle(&serde_json::json!({ "do": "state" }));
    }
    if action["do"] == "save" {
        return translator().save(action["when"].as_str().unwrap_or_default(), |_, _| Ok(()));
    }
    translator().handle(action)
}

/// The walk locked: its words gone, as the real one's (lib.rs, `Mine`)
pub fn locked() {
    let t = THE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(t) = t {
        t.over();
    }
    let every = EVERY.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(t) = every {
        t.over();
    }
}

// every app's Translate (app/translation), on a stand-in engine with words of
// its own, and a model file served as the translator's are

struct Every;

impl commonty_app_translation::Host for Every {
    fn metered(&self) -> bool {
        false
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::spawn(work);
        true
    }
    fn language(&self) -> String {
        crate::walk::reads()
    }
    fn free(&self) -> Option<u64> {
        None
    }
}

/// The words of a text, with the language they were asked in before them
struct Marked;

impl commonty_translate::Translator for Marked {
    fn translate(&mut self, _: Lang, _: Lang, _: &str, _: &str, _: bool, _: &mut dyn FnMut(&str) -> bool) -> Result<String, commonty_translate::Error> {
        Err(commonty_translate::Error::Unsupported)
    }
    fn write(&mut self, to: &commonty_translate::Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, commonty_translate::Error> {
        let all = format!("[{}] {source}", to.code);
        std::thread::sleep(Duration::from_millis(40));
        let half: String = all.chars().take(all.chars().count() / 2).collect();
        made(&half);
        std::thread::sleep(Duration::from_millis(40));
        Ok(all)
    }
}

static EVERY: Mutex<Option<Arc<commonty_app_translation::Translation>>> = Mutex::new(None);

pub fn translation(action: &Value) -> Result<Value, String> {
    use commonty_app_translation::{Pack, Translation};
    static HOME: OnceLock<(PathBuf, Manifest)> = OnceLock::new();
    let (dir, manifest) = HOME.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("walk-translation-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (name, size) = FILES[1];
        let sha256 = Sha256::digest(vec![0u8; size]).iter().map(|b| format!("{b:02x}")).collect();
        (dir, Manifest { address: serve(), files: vec![File { name: name.into(), size: size as u64, sha256, part: Part::Translate, model: String::new() }] })
    });
    let new = || {
        let pack = Pack { manifest: manifest.clone(), load: Box::new(|_| Ok(Engine::text(Box::new(Marked)).into())), made: None };
        Arc::new(Translation::new(dir.clone(), Some(pack), Box::new(Every), Duration::from_secs(60)))
    };
    let every = EVERY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(new).clone();
    every.handle(action)
}
