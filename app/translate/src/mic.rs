//! The phone's side (org.commonty.app.Phone, TranslateService and
//! TranslateVoice): its memory and network, the microphone service and the
//! sound it hands in, and Android's voice
use crate::models::Manifest;
use crate::voice::{Out, Utterance, Voice};
use crate::{Host, Load, Translate, LIVE};
use commonty_app_device::android;
use commonty_app_device::device::Device;
use commonty_translate::pack::{File, Part};
use commonty_translate::standin::Plan;
use commonty_translate::{Engine, Lang};
use jni::objects::{JObject, JShortArray};
use jni::sys::{jboolean, jint, jlong};
use jni::JNIEnv;
use std::path::{Path, PathBuf};
use zeroize::Zeroize;

/// Work begun for a sitting: the device's `behind`
type Behind = Box<dyn Fn(Box<dyn FnOnce() + Send>) -> bool + Send + Sync>;

struct Phone {
    /// the emulator test's: it has less memory than the real models need
    test: bool,
    behind: Behind,
    sitting: Box<dyn Fn() -> u64 + Send + Sync>,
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
    fn mic_start(&self, echo: bool) -> Result<(), String> {
        android::translate_mic(if echo { "echo" } else { "on" }).map_err(plain)
    }
    fn mic_stop(&self) {
        if let Err(e) = android::translate_mic("off") {
            eprintln!("translate: the microphone: {e}");
        }
    }
    fn voice(&self) -> &dyn Voice {
        self
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        (self.behind)(work)
    }
    fn sitting(&self) -> u64 {
        (self.sitting)()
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
        let said = android::voice_say(&serde_json::json!({ "id": u.id, "text": u.text, "lang": code(u.lang), "out": out }));
        if let Err(e) = said {
            eprintln!("translate: the voice: {e}");
        }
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

pub fn translator(dir: PathBuf, device: Device) -> Translate {
    let d = device.clone();
    with(dir, Box::new(move |work| d.behind("translate", |_| work())), Box::new(move || device.sitting().unwrap_or(0)))
}

/// The translator with the phone's microphone and voice, its work begun by
/// `behind`
pub(crate) fn with(dir: PathBuf, behind: Behind, sitting: Box<dyn Fn() -> u64 + Send + Sync>) -> Translate {
    // the emulator test's: the engine with scripted words and a made-up file,
    // only in a debuggable build with `translate-test` in the app's folder
    let test = android::debuggable() && android::files_dir().is_some_and(|d| d.join("translate-test").exists());
    let (manifest, load): (Manifest, Load) = if test {
        let _ = std::fs::create_dir_all(dir.join("models"));
        let _ = std::fs::write(dir.join("models/stand-in"), b"stand-in");
        let file = File { name: "stand-in".into(), size: 8, sha256: String::new(), part: Part::Translate, model: String::new() };
        let load = |_: &Path| Engine::stand_in(crate::models::OPTIONS, Plan::default());
        (Manifest { address: "https://files.invalid/".into(), files: vec![file] }, Box::new(load))
    } else {
        (crate::models::shipped(), Box::new(|folder: &Path| Engine::load(folder, crate::models::OPTIONS)))
    };
    Translate::new(dir, manifest, load, Box::new(Phone { test, behind, sitting }))
}

/// TranslateService.heard: the next of the microphone's sound
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateService_heard<'a>(env: JNIEnv<'a>, _service: JObject<'a>, sound: JShortArray<'a>, length: jint) {
    let Some(translate) = LIVE.get() else { return };
    let mut copy = vec![0i16; usize::try_from(length).unwrap_or(0).min(16_000)];
    if env.get_short_array_region(&sound, 0, &mut copy).is_ok() {
        translate.hear(&copy);
    }
    copy.zeroize();
}

/// TranslateService.ended: Stop in the notification, or the microphone lost.
/// Told on the screen's thread, so the stopping is another's
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateService_ended<'a>(_env: JNIEnv<'a>, _service: JObject<'a>) {
    if let Some(translate) = LIVE.get() {
        translate.aside(|t| t.stop());
    }
}

/// TranslateVoice.playing
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateVoice_playing<'a>(_env: JNIEnv<'a>, _voice: JObject<'a>, speaker: jboolean, on: jboolean) {
    if let Some(translate) = LIVE.get() {
        translate.playing(if speaker != 0 { Out::Speaker } else { Out::Earbuds }, on != 0);
    }
}

/// TranslateVoice.said: what waits next is handed over on another thread,
/// for this one may be the voice's own
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateVoice_said<'a>(_env: JNIEnv<'a>, _voice: JObject<'a>, id: jlong) {
    if let Some(translate) = LIVE.get() {
        translate.aside(move |t| t.said(u64::try_from(id).unwrap_or(0)));
    }
}

/// TranslateVoice.earbudsGone
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateVoice_earbudsGone<'a>(_env: JNIEnv<'a>, _voice: JObject<'a>) {
    if let Some(translate) = LIVE.get() {
        translate.earbuds_gone();
    }
}
