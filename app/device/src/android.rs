//! The phone's own screens and services, asked for from Rust through
//! org.commonty.app.Phone (app/android): the camera's code scanner, the save
//! and open dialogs, notifications, the installer. The window reaches none
//! of them directly; each is behind one of its narrow commands, or the app's
//! own work (updates, new mail)
use jni::objects::{JByteArray, JClass, JObject, JShortArray, JString, JValue};
use jni::sys::{jboolean, jint, jlong};
use commonty_app_network::Phone;
use jni::{JNIEnv, JavaVM};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use zeroize::Zeroize;

const PHONE: &str = "org.commonty.app.Phone";

/// Run `f` with the JVM, the app's context and the Phone class. A thread Rust
/// started sees only the system's classes: the app's come through its class loader
fn with_phone<T>(f: impl for<'a> FnOnce(&mut JNIEnv<'a>, &JClass<'a>, &JObject<'a>) -> jni::errors::Result<T>) -> Result<T, String> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };
    let out = (|| {
        let loader = env.call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let name = env.new_string(PHONE)?;
        let class = env
            .call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?
            .l()?;
        let class = JClass::from(class);
        f(&mut env, &class, &context)
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    // what a person reads; what happened is in the log
    out.map_err(|e| {
        eprintln!("the phone: {e}");
        "The phone could not do that. Restart it, then try again.".into()
    })
}

fn string(env: &mut JNIEnv, o: JObject) -> jni::errors::Result<String> {
    Ok(env.get_string(&JString::from(o))?.into())
}

/// A Phone method's JSON answer, its "error" as the error
fn answer(json: String) -> Result<Value, String> {
    let v: Value = serde_json::from_str(&json).map_err(|_| "an odd answer from the phone".to_string())?;
    match v["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(v),
    }
}

/// `Phone.<method>(Context, String): String`
fn call(method: &str, arg: &str) -> Result<Value, String> {
    let json = with_phone(|env, class, context| {
        let arg = env.new_string(arg)?;
        let out = env
            .call_static_method(
                class,
                method,
                "(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(context), JValue::Object(&arg)],
            )?
            .l()?;
        string(env, out)
    })?;
    answer(json)
}

/// The private networks' VPN interface (Vpn.kt), after the person's
/// consent: its descriptor, ours to own
pub fn vpn_start(config: &str) -> Option<i32> {
    match call("vpnStart", config) {
        Ok(v) => v["fd"].as_i64().and_then(|n| i32::try_from(n).ok()).filter(|n| *n >= 0),
        Err(e) => {
            eprintln!("network: no VPN interface: {e}");
            None
        }
    }
}

pub fn vpn_stop() {
    let _ = call("vpnStop", "");
}

fn yes(method: &str) -> bool {
    match call(method, "") {
        Ok(v) => v["ok"] == true,
        Err(e) => {
            eprintln!("network: {method}: {e}");
            false
        }
    }
}

/// What the private networks ask of the phone, in the app
pub fn phone_for_networks() -> Phone {
    let serve = |folder: &Path, socket: &Path, release: &str| {
        let how = serde_json::json!({ "folder": folder, "socket": socket, "release": release });
        call("networkStart", &how.to_string()).map(|_| ())
    };
    Phone { start: vpn_start, stop: vpn_stop, allowed: || yes("vpnAllowed"), ask: || yes("vpnAsk"), serve, service: false }
}

/// The private networks while Commonty is locked (Vpn.kt, `NetworkVpn`): this
/// library in a process of its own, where nothing else of the app runs. Until
/// the service is over; what it answers is why it could not run, or nothing
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_NetworkVpn_serve<'a>(mut env: JNIEnv<'a>, service: JObject<'a>, folder: JString<'a>, socket: JString<'a>, release: JString<'a>) -> jni::sys::jstring {
    static CONTEXT: std::sync::Once = std::sync::Once::new();
    // nothing may unwind into the phone's own code
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), String> {
        let mut text = |s: &JString| env.get_string(s).map(String::from).map_err(|e| e.to_string());
        let args = [text(&folder)?, text(&socket)?, "sealed".into(), text(&release)?];
        let (vm, here) = (env.get_java_vm().map_err(|e| e.to_string())?, env.new_global_ref(&service).map_err(|e| e.to_string())?);
        CONTEXT.call_once(|| {
            // SAFETY: the machine's own, and a reference that is never let go
            unsafe { ndk_context::initialize_android_context(vm.get_java_vm_pointer().cast(), here.as_obj().as_raw().cast()) };
            std::mem::forget(here);
        });
        let start = |config: &str| call("networkVpn", config).ok()?["fd"].as_i64().and_then(|n| i32::try_from(n).ok()).filter(|n| *n >= 0);
        let never = |_: &Path, _: &Path, _: &str| Err("a service starts no service".to_string());
        commonty_app_network::set_phone(Phone { start, stop: || {}, allowed: || yes("vpnAllowed"), ask: || false, serve: never, service: true });
        commonty_app_network::drive::carrying::started(&args)
    }));
    let why = match ran {
        Ok(Ok(())) => String::new(),
        Ok(Err(e)) => e,
        Err(_) => "it broke off".into(),
    };
    env.new_string(why).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// The text of a QR code read with the camera
pub fn scan(prompt: &str) -> Result<String, String> {
    call("scan", prompt)?["text"].as_str().map(str::to_string).ok_or_else(|| "nothing was scanned".into())
}

/// Android's screen for setting a screen lock
pub fn lock_settings() -> Result<(), String> {
    call("lockSettings", "").map(|_| ())
}

/// Whether this is a TV, as the system says (Android TV, Google TV)
pub fn is_tv() -> bool {
    with_phone(|env, _, context| {
        let packages = env.call_method(context, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let leanback = env.new_string("android.software.leanback")?;
        env.call_method(&packages, "hasSystemFeature", "(Ljava/lang/String;)Z", &[JValue::Object(&leanback)])?.z()
    })
    .unwrap_or(false)
}

/// What the phone calls itself ("Pixel 9")
pub fn model() -> Result<String, String> {
    call("model", "")?["text"].as_str().map(str::to_string).ok_or_else(|| "no model name".into())
}

/// The code of a `commonty.org/add` link the app was opened with, once
pub fn opened_link() -> Option<String> {
    call("openedLink", "").ok()?["text"].as_str().map(str::to_string)
}

/// Bytes saved where the person picks in the system's dialog (no path: the
/// dialog gives the app a place to write to, once)
pub fn save(name: &str, mime: &str, bytes: &[u8]) -> Result<(), String> {
    let json = with_phone(|env, class, context| {
        let name = env.new_string(name)?;
        let mime = env.new_string(mime)?;
        let bytes = env.byte_array_from_slice(bytes)?;
        let out = env
            .call_static_method(
                class,
                "save",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;[B)Ljava/lang/String;",
                &[JValue::Object(context), JValue::Object(&name), JValue::Object(&mime), JValue::Object(&bytes)],
            )?
            .l()?;
        string(env, out)
    })?;
    answer(json).map(|_| ())
}

/// The file `save` wrote last, in the app the person opens such files with
pub fn open_saved() -> Result<(), String> { call("openSaved", "").map(|_| ()) }

/// Files the person picks in the system's dialog, read only while all of
/// them together stay within `most` bytes: (name, bytes)
pub fn pick_files(most: usize) -> Result<Vec<(String, Vec<u8>)>, String> {
    let picked = call("pickFiles", "")?;
    let list = picked["files"].as_array().cloned().unwrap_or_default();
    // too large together, by the sizes the providers give: nothing is read
    let said = list.iter().filter_map(|f| f["size"].as_u64()).fold(0u64, u64::saturating_add);
    if said > most as u64 {
        return Err("too large: a message is at most 25 MB, files included, once encoded".into());
    }
    let mut files = Vec::new();
    let mut left = most;
    for f in &list {
        let (Some(name), Some(index)) = (f["name"].as_str(), f["index"].as_u64()) else {
            continue;
        };
        let bytes = with_phone(|env, class, context| {
            let out: JByteArray = env
                .call_static_method(class, "read", "(Landroid/content/Context;IJ)[B", &[JValue::Object(context), JValue::Int(index as i32), JValue::Long(left as i64)])?
                .l()?
                .into();
            if out.is_null() {
                return Ok(None);
            }
            env.convert_byte_array(out).map(Some)
        })?
        .ok_or("too large: a message is at most 25 MB, files included, once encoded")?;
        left = left.saturating_sub(bytes.len());
        files.push((name.to_string(), bytes));
    }
    Ok(files)
}

/// The app's activity is on the screen
/// The app's activity is on the screen; not, when the phone cannot say
pub fn in_front() -> bool {
    let answer = call("inFront", "");
    commonty_app_core::lock::in_front(answer.as_ref().map_err(String::as_str))
}

/// The person, now: the phone's own check (fingerprint, face or PIN), bound
/// to a keystore key that works for one use after it (Presence.kt)
pub fn confirm_presence(reason: &str) -> Result<(), String> {
    call("confirmPresence", reason).map(|_| ())
}

/// The phone is locked or its screen is off; locked, when the phone cannot say
pub fn phone_locked() -> bool {
    let answer = call("phoneLocked", "");
    commonty_app_core::lock::phone_locked(answer.as_ref().map_err(String::as_str))
}

/// The network now is one that counts what is used (mobile data, or a
/// hotspot set so); yes, when the phone cannot say
pub fn on_mobile_data() -> bool {
    let answer = call("metered", "");
    answer.ok().and_then(|a| a["metered"].as_bool()).unwrap_or(true)
}

/// Whether the app is unlocked, told to the phone when it changes: while it
/// is, a foreground service ("Commonty is unlocked") keeps the app running
/// off the screen, so syncs and new mail go on until the idle lock
pub fn unlocked(now: bool) {
    use std::sync::atomic::{AtomicU8, Ordering};
    // 0 not told yet, 1 locked, 2 unlocked
    static TOLD: AtomicU8 = AtomicU8::new(0);
    let v = if now { 2 } else { 1 };
    if TOLD.load(Ordering::SeqCst) != v {
        // told again next time if the phone refused it
        match call("setUnlocked", if now { "true" } else { "false" }) {
            Ok(_) => TOLD.store(v, Ordering::SeqCst),
            Err(e) => eprintln!("unlocked off the screen: {e}"),
        }
    }
}

/// What a mail's notice was pressed for (Notify.kt): the message, and to open
/// it, archive it or answer it. Once
pub fn opened_note() -> Option<commonty_app_core::commands::Noted> {
    commonty_app_core::commands::noted(&call("openedNote", "").ok()?)
}

/// The message whose notice said Archive while the app was unlocked, once
pub fn archive_noted() -> Option<String> {
    commonty_app_core::commands::noted(&call("archiveNoted", "").ok()?).map(|n| n.id)
}

/// Mail taken in after a sync (`take_in`, how many), said in a notification
/// when the app is not in front: one alone by who wrote and its subject,
/// where `one` gives it, so that it can be archived or answered from there
pub fn new_mail(take_in: impl FnOnce() -> Result<usize, String>, one: impl FnOnce() -> Option<Value>) {
    match take_in() {
        Ok(0) => {}
        Ok(n) if !in_front() => {
            let one = if n == 1 { one() } else { None };
            notify_mail(one.unwrap_or_else(|| serde_json::json!({ "count": n })));
        }
        Ok(_) => {}
        Err(e) => eprintln!("mail, not taken in: {e}"),
    }
}

/// Asks the phone's push distributor for an address (UnifiedPush), once a
/// run, while unlocked; and the address it gave, if any:
/// {endpoint, p256dh, auth}
pub fn push_address(vapid: Option<&str>) -> Option<Value> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ASKED: AtomicBool = AtomicBool::new(false);
    if !ASKED.swap(true, Ordering::SeqCst) {
        if let Err(e) = call("pushRegister", vapid.unwrap_or("")) {
            eprintln!("push: no distributor: {e}");
        }
    }
    let v = call("pushAddress", "").ok()?;
    v["endpoint"].is_string().then_some(v)
}

/// This phone's FCM token (Fcm.kt), `config` fleet.json's `fcm`; None
/// without a Firebase project or Google Play services
pub fn fcm_token(config: &str) -> Option<String> {
    let v = call("fcmToken", config).ok()?;
    v["token"].as_str().map(str::to_string)
}

/// The notify-only key's store as Notify.kt keeps it ({} for none)
pub fn notify_read() -> Value {
    call("notifyRead", "").unwrap_or_default()
}

/// The store kept anew; an empty text forgets it
pub fn notify_keep(json: &str) -> Result<(), String> {
    call("notifyKeep", json).map(|_| ())
}

/// An FCM wake came while unlocked, not yet taken (taken by asking)
pub fn push_woken() -> bool {
    call("pushWoken", "").ok().and_then(|v| v["woken"].as_bool()).unwrap_or(false)
}

/// One of the shared notifications (notes.rs), its words behind the phone's lock
pub fn note(note: &Value) {
    if let Err(e) = call("note", &note.to_string()) {
        eprintln!("notifications: not shown: {e}");
    }
}

/// Those named by the keys in the list, taken away
pub fn notes_taken(keys: &Value) {
    if let Err(e) = call("notesTaken", &keys.to_string()) {
        eprintln!("notifications: not taken away: {e}");
    }
}

/// The key of the one pressed last (taken by asking)
pub fn note_pressed() -> Option<String> {
    call("notePressed", "").ok()?["key"].as_str().map(str::to_string)
}

/// `count`: "N new messages", nothing more, which the lock screen may show;
/// or one message, {id, who, subject}, whose words it shows as the person
/// asked the phone to
pub fn notify_mail(said: Value) {
    if let Err(e) = call("notifyMail", &said.to_string()) {
        eprintln!("new mail: not shown: {e}");
    }
}

/// The app closes itself for good: its window leaves the recent apps, then
/// the process ends as when the system ends one, with no word of a crash
pub fn leave() {
    let _ = call("leave", "");
}

/// An update checked against the release key: the system's installer asks
/// the person to confirm it when the app is in front
pub fn offer_update(apk: &std::path::Path) -> Result<(), String> {
    call("offerUpdate", &apk.to_string_lossy()).map(|_| ())
}

/// The translator's microphone service: "off", "on", or "echo" (on, taking
/// the phone's own voice out of what it hears). Turning it on asks for the
/// permission the first time, and only with the app in front
pub fn translate_mic(mode: &str) -> Result<(), String> {
    call("translateMic", mode).map(|_| ())
}

/// Told what the translator's microphone service and voice say. The words
/// and the sound stay the app's: the device keeps only where to say it
pub trait Told: Send + Sync {
    /// the next of the microphone's sound, 16 kHz, one channel; wiped after
    fn heard(&self, sound: &[i16]);
    /// Stop in the notification, or the microphone lost
    fn ended(self: Arc<Self>);
    /// the voice starts or stops being heard, on the speaker or the earbuds
    fn playing(&self, speaker: bool, on: bool);
    /// utterance `id` is over, said or not
    fn said(self: Arc<Self>, id: u64);
    fn earbuds_gone(&self);
}

// nobody once the translator is gone, with its sitting
static TELL: Mutex<Option<Weak<dyn Told>>> = Mutex::new(None);

/// From now on `to` is told, and nobody before it
pub fn translate_tell(to: &Arc<dyn Told>) {
    *TELL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(to));
}

fn told() -> Option<Arc<dyn Told>> {
    TELL.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.upgrade()
}

#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateService_heard<'a>(env: JNIEnv<'a>, _service: JObject<'a>, sound: JShortArray<'a>, length: jint) {
    let Some(to) = told() else { return };
    let mut copy = vec![0i16; usize::try_from(length).unwrap_or(0).min(16_000)];
    if env.get_short_array_region(&sound, 0, &mut copy).is_ok() {
        to.heard(&copy);
    }
    copy.zeroize();
}

#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateService_ended<'a>(_env: JNIEnv<'a>, _service: JObject<'a>) {
    if let Some(to) = told() {
        to.ended();
    }
}

#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateVoice_playing<'a>(_env: JNIEnv<'a>, _voice: JObject<'a>, speaker: jboolean, on: jboolean) {
    if let Some(to) = told() {
        to.playing(speaker != 0, on != 0);
    }
}

#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateVoice_said<'a>(_env: JNIEnv<'a>, _voice: JObject<'a>, id: jlong) {
    if let Some(to) = told() {
        to.said(u64::try_from(id).unwrap_or(0));
    }
}

#[no_mangle]
pub extern "system" fn Java_org_commonty_app_TranslateVoice_earbudsGone<'a>(_env: JNIEnv<'a>, _voice: JObject<'a>) {
    if let Some(to) = told() {
        to.earbuds_gone();
    }
}

/// The person picks a folder; the files named in {"into", "files"} that it
/// holds are copied into `into` as `<name>.picked`. False: nothing was picked
pub fn translate_folder(wanted: &Value) -> Result<bool, String> {
    Ok(call("translateFolder", &wanted.to_string())?["picked"] == true)
}

/// The translator's voice: {"earbuds", "missing": languages with no voice
/// that works without the network}
pub fn voice_state() -> Result<Value, String> {
    call("voiceState", "")
}

/// {"id", "text", "lang", "out"}: said on the earbuds or the speaker
pub fn voice_say(utterance: &Value) -> Result<(), String> {
    call("voiceSay", &utterance.to_string()).map(|_| ())
}

pub fn voice_hush() {
    let _ = call("voiceHush", "");
}

/// The system's text-to-speech settings, to install a voice
pub fn voice_settings() -> Result<(), String> {
    call("voiceSettings", "").map(|_| ())
}

/// All the phone's memory, in bytes
pub fn memory() -> Option<u64> {
    call("memory", "").ok()?["total"].as_u64()
}

/// On a network that counts what it carries
pub fn metered() -> bool {
    call("metered", "").ok().and_then(|v| v["metered"].as_bool()).unwrap_or(true)
}

/// This build is debuggable (the emulator test's, never a release)
pub fn debuggable() -> bool {
    with_phone(|env, _, context| {
        let info = env.call_method(context, "getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;", &[])?.l()?;
        // ApplicationInfo.FLAG_DEBUGGABLE
        Ok(env.get_field(&info, "flags", "I")?.i()? & 2 != 0)
    })
    .unwrap_or(false)
}

/// The emulator test's run: a debuggable build with its file `test-run`
/// (tests/android/walk.sh), there for every start of the app under test
pub fn test_run() -> bool {
    files_dir().is_some_and(|d| d.join("test-run").exists()) && debuggable()
}

/// The app's private files folder
pub fn files_dir() -> Option<std::path::PathBuf> {
    with_phone(|env, _, context| {
        let dir = env.call_method(context, "getFilesDir", "()Ljava/io/File;", &[])?.l()?;
        let path = env.call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])?.l()?;
        string(env, path)
    })
    .ok()
    .map(std::path::PathBuf::from)
}

/// A debuggable build only (the emulator test's): `test-fleet.json` in the
/// app's folder, put there by `adb shell run-as`, names the services the app
/// uses in place of those it was built with: a made-up fleet on the test's
/// machine, to sign in for real. A release is not debuggable and reads no
/// such file
pub fn test_fleet() -> Option<String> {
    if !debuggable() {
        return None;
    }
    let text = commonty_storage::kept::read(&files_dir()?.join("test-fleet.json")).ok()??;
    let text = String::from_utf8(text).ok()?;
    eprintln!("test fleet: the services this file names are used");
    Some(text)
}

/// A debuggable build only (the test phone's): with a file named
/// `keystore-test` in the app's folder (put there by `adb shell run-as`),
/// a secret is kept and read back with the phone's keystore, and where the
/// key lives is logged. The person must have unlocked the phone in the last
/// 30 minutes, or the phone asks them to confirm
pub fn keystore_test() {
    let Some(dir) = files_dir() else { return };
    // the push address the phone's distributor gives, for the test's mail
    // service to wake (the app itself leaves it with the mail service signed)
    let push = dir.join("push-test");
    if push.exists() {
        let _ = std::fs::remove_file(&push);
        if debuggable() {
            std::thread::spawn(|| {
                for _ in 0..120 {
                    if let Some(a) = push_address(None) {
                        eprintln!("push test: address {a}");
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
                eprintln!("push test: no address");
            });
        }
    }
    // the notify-only key's store as an unlocked app keeps it (notify.rs),
    // for a made-up device that follows one album, and a preview of that
    // album as a member's app seals it: the test's Worker seals it again to
    // the key, and the locked app opens it (docs/design/feed.md, Notify-only key)
    let nt = dir.join("notify-test");
    if nt.exists() {
        let _ = std::fs::remove_file(&nt);
        if debuggable() {
            use commonty_feed::notify;
            let album = format!("s/{}/photos/{}/", "ab".repeat(32), "cd".repeat(32));
            let seed = zeroize::Zeroizing::new([0x42u8; 32]);
            let shared = [(album.clone(), seed.clone())].into();
            // Ann's note key as the album's signed entries name it; a stranger's not
            let (ann, stranger) = (notify::author_secret(&[0x33; 64]), notify::author_secret(&[0x34; 64]));
            let ann_public = notify::public(&ann).map(hex::encode).unwrap_or_default();
            crate::notify::set_names(album.clone(), crate::notify::Names { name: "Family".into(), authors: [(ann_public, "Ann".to_string())].into() });
            let key = crate::notify::refresh(&[0x5a; 32], &|_| true, &shared);
            let preview = notify::public(&notify::preview_secret(&seed, &album));
            let seal = |by: &[u8; 32]| preview.and_then(|p| notify::seal_note(&p, by, &notify::Note::photos_added(3)));
            match (key, seal(&ann), seal(&stranger)) {
                (Some(key), Some(note), Some(other)) => {
                    eprintln!("notify test: key {key}");
                    eprintln!("notify test: note {}", hex::encode(note));
                    eprintln!("notify test: stranger {}", hex::encode(other));
                }
                _ => eprintln!("notify test: no store"),
            }
        }
    }
    // an FCM wake as Google's would come (Fcm.kt), with the app locked: the
    // preview the file holds (the data's `n`), or with none "Something new"
    // (docs/design/feed.md, Waking up)
    let fcm = dir.join("fcm-test");
    if fcm.exists() {
        let preview = std::fs::read_to_string(&fcm).unwrap_or_default();
        let _ = std::fs::remove_file(&fcm);
        if debuggable() {
            eprintln!("fcm test: {:?}", call("pushTestWake", preview.trim()));
        }
    }
    // the private network's service (Vpn.kt), with a key sealed here and nothing
    // else given: in its process it opens the key and says what is missing
    let network = dir.join("network-test");
    if network.exists() {
        let _ = std::fs::remove_file(&network);
        if debuggable() {
            let started = (|| {
                use commonty_app_network::{door, given, own::Own};
                let app = dir.join("network-tried");
                std::fs::create_dir_all(&app).map_err(|e| e.to_string())?;
                let own = Own::make(&app).map_err(|e| e.to_string())?;
                commonty_app_keystore::alone(own.path()).ok_or("no keystore")?.put(given::KEY, &[7; 32]).map_err(|e| e.to_string())?;
                (phone_for_networks().serve)(own.path(), &door::address(&app), "test")
            })();
            eprintln!("network test: {started:?}");
        }
    }
    // the person checked by the phone, as before revoking: confirmed or not
    let presence = dir.join("presence-test");
    if presence.exists() {
        let _ = std::fs::remove_file(&presence);
        if debuggable() {
            std::thread::spawn(|| eprintln!("presence test: {:?}", confirm_presence("Confirm it is you")));
        }
    }
    // the same for the camera's code scanner: what it read, or that nothing was
    let scan = dir.join("scan-test");
    if scan.exists() {
        let _ = std::fs::remove_file(&scan);
        if debuggable() {
            std::thread::spawn(|| eprintln!("scan test: {:?}", self::scan("The code on the new device")));
        }
    }
    let flag = dir.join("keystore-test");
    if !flag.exists() {
        return;
    }
    let _ = std::fs::remove_file(&flag);
    if !debuggable() {
        return;
    }
    std::thread::spawn(move || {
        use commonty_app_keystore::KeyStore;
        let place = dir.join("keystore-test-dir");
        let _ = std::fs::create_dir_all(&place);
        let store = commonty_app_keystore::AndroidStore::new(place);
        let secret = b"the phone keeps this";
        let result = store
            .put("keystore-test", secret, None)
            .and_then(|_| store.get("keystore-test", None))
            .map(|got| got.map(|g| g.as_slice() == secret));
        let kept = commonty_app_keystore::kept_in().map_err(|e| format!("{e:?}"));
        eprintln!("keystore test: {result:?}, kept in {kept:?}");
    });
}

/// A debuggable build only, with `background-test` in the app's folder: the
/// off-screen path with a lock of one minute's idle window standing in for
/// the device's (whose unlock needs an account): unlocked, the foreground
/// service starts and the window is kept out of recents; away from the
/// screen, two new messages are said; the phone locking, or the idle lock,
/// locks it and the service stops. tests/android/walk.sh watches each
static TESTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The background test holds the phone's side: the device's own lock state
/// is not told meanwhile
pub fn testing() -> bool {
    TESTING.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn background_test() {
    let Some(dir) = files_dir() else { return };
    let flag = dir.join("background-test");
    if !flag.exists() {
        return;
    }
    let _ = std::fs::remove_file(&flag);
    if !debuggable() {
        return;
    }
    TESTING.store(true, std::sync::atomic::Ordering::SeqCst);
    std::thread::spawn(|| {
        use commonty_app_core::lock::Lock;
        let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut lock = Lock::new(1);
        let ticket = lock.begin_unlock();
        lock.finish_unlock(ticket, now());
        eprintln!("background test: unlocked");
        let mut said = false;
        let mut off = commonty_app_core::lock::OffScreen::default();
        loop {
            unlocked(lock.is_unlocked());
            let front = in_front();
            if !said && !front {
                new_mail(|| Ok(2), || None);
                said = true;
                eprintln!("background test: away, mail said");
            }
            // as lib.rs does for the device's own lock
            let why = off.check(front, phone_locked(), now()).and_then(|w| lock.lock(w)).or_else(|| lock.tick(now()));
            if let Some(why) = why {
                unlocked(false);
                eprintln!("background test: locked ({why:?})");
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}
