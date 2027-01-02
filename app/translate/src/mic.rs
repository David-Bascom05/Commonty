//! The phone's side (org.commonty.app.Phone, TranslateService and
//! TranslateVoice): its memory and network, the microphone service and the
//! sound it hands in, and Android's voice
use crate::models::Manifest;
use crate::voice::{Out, Utterance, Voice};
use crate::{Host, Load, Translate};
use commonty_app_device::android::{self, Told};
use commonty_app_device::device::Device;
use commonty_translate::pack::File;
#[cfg(feature = "stand-in")]
use commonty_translate::pack::Part;
use commonty_translate::{Engine, Lang};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Work begun for a sitting: the device's `behind`
type Behind = Box<dyn Fn(Box<dyn FnOnce() + Send>) -> bool + Send + Sync>;

/// The engine and the download every app's text has too
pub(crate) type Shared = (Arc<commonty_app_translation::one::One>, Arc<crate::models::Download>);

struct Phone {
    /// the emulator test's: it has less memory than the real models need
    test: bool,
    behind: Behind,
    used: Box<dyn Fn() + Send + Sync>,
}

fn code(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::Zh => "zh",
    }
}

fn plain(e: String) -> String {
    e.trim_start_matches("the phone: ").to_string()
}

impl Host for Phone {
    fn memory(&self) -> Option<u64> {
        if self.test {
            Some(crate::MEMORY)
        } else {
            android::memory()
        }
    }
    fn metered(&self) -> bool {
        android::metered()
    }
    fn pick(&self, into: &Path, files: &[File]) -> Result<bool, String> {
        let wanted: Vec<_> = files.iter().map(|f| serde_json::json!({ "name": f.name, "size": f.size })).collect();
        android::translate_folder(&serde_json::json!({ "into": into, "files": wanted })).map_err(plain)
    }
    fn mic_ask(&self) -> Result<(), String> {
        android::translate_ask().map_err(plain)
    }
    fn mic_settings(&self) {
        if let Err(e) = android::app_settings() {
            eprintln!("translate: the app's settings: {e}");
        }
    }
    fn mic_start(&self, echo: bool, talk: u64) -> Result<(), String> {
        android::translate_mic(Some((echo, talk))).map_err(plain)
    }
    fn mic_stop(&self) {
        if let Err(e) = android::translate_mic(None) {
            eprintln!("translate: the microphone: {e}");
        }
    }
    fn voice(&self) -> &dyn Voice {
        self
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        (self.behind)(work)
    }
    fn used(&self) {
        (self.used)()
    }
}

impl Voice for Phone {
    fn can(&self) -> bool {
        true
    }
    fn missing(&self, lang: Lang) -> bool {
        android::voice_state().is_ok_and(|v| v["missing"].as_array().is_some_and(|m| m.iter().any(|l| l == code(lang))))
    }
    fn earbuds(&self) -> bool {
        android::voice_state().is_ok_and(|v| v["earbuds"] == true)
    }
    fn say(&self, u: &Utterance) {
        let out = match u.out {
            Out::Earbuds => "earbuds",
            Out::Speaker => "speaker",
        };
        let said = android::voice_say(&serde_json::json!({ "id": u.id, "text": u.text, "lang": code(u.lang), "out": out, "speed": u.speed }));
        if let Err(e) = said {
            eprintln!("translate: the voice: {e}");
        }
    }
    fn pace(&self, id: u64, speed: u32) {
        android::voice_pace(id, speed);
    }
    fn hush(&self) {
        android::voice_hush();
    }
    fn settings(&self) {
        if let Err(e) = android::voice_settings() {
            eprintln!("translate: the voice settings: {e}");
        }
    }
}

pub fn translator(dir: PathBuf, device: Device, shared: Shared) -> Arc<Translate> {
    let d = device.clone();
    with(dir, Box::new(move |work| d.behind("translate", |_| work())), Box::new(move || device.activity()), Some(shared))
}

/// The translator with the phone's microphone and voice, its work begun by
/// `behind`, and told what they have to say. `shared`: with every app's text
pub(crate) fn with(dir: PathBuf, behind: Behind, used: Box<dyn Fn() + Send + Sync>, shared: Option<Shared>) -> Arc<Translate> {
    let (test, manifest, load) = scripted(&dir).unwrap_or_else(|| (false, crate::models::shipped(), Box::new(Engine::load) as Load));
    let it = Translate::new(dir, manifest, load, Box::new(Phone { test, behind, used }));
    let it = Arc::new(match shared {
        Some(s) => it.sharing(s),
        None => it,
    });
    let told: Arc<dyn Told> = it.clone();
    android::translate_tell(&told);
    it
}

/// The emulator test's: the engine with scripted words and a made-up file,
/// only in its build, debuggable, with `translate-test` in the app's folder
#[cfg(feature = "stand-in")]
fn scripted(dir: &Path) -> Option<(bool, Manifest, Load)> {
    if !(android::debuggable() && android::files_dir().is_some_and(|d| d.join("translate-test").exists())) {
        return None;
    }
    let _ = std::fs::create_dir_all(dir.join("models"));
    let _ = std::fs::write(dir.join("models/stand-in"), b"stand-in");
    let file = File { name: "stand-in".into(), size: 8, sha256: String::new(), part: Part::Translate, model: String::new() };
    let load = |_: &Path| Engine::stand_in(commonty_translate::standin::Plan::default());
    Some((true, Manifest { address: String::new(), files: vec![file] }, Box::new(load)))
}

#[cfg(not(feature = "stand-in"))]
fn scripted(_: &Path) -> Option<(bool, Manifest, Load)> {
    None
}

/// What the phone tells: TranslateService's sound, and how the voice goes
impl Told for Translate {
    fn heard(&self, sound: &[i16]) {
        self.hear(sound);
    }
    fn ended(self: Arc<Self>) {
        self.closed();
    }
    fn lost(self: Arc<Self>, of: u64) {
        self.mic_lost(of);
    }
    fn held(self: Arc<Self>, of: u64, on: bool) {
        Translate::held(&self, of, on);
    }
    fn playing(&self, speaker: bool, on: bool) {
        Translate::playing(self, if speaker { Out::Speaker } else { Out::Earbuds }, on);
    }
    // what waits next is handed over on another thread, for this one may be
    // the voice's own
    fn said(self: Arc<Self>, id: u64) {
        self.aside(move |t| Translate::said(t, id));
    }
    fn earbuds_gone(&self) {
        Translate::earbuds_gone(self);
    }
}
