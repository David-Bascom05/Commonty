//! The drive on Android (files-drive.md): a DocumentsProvider in the app's
//! own process (DriveProvider.kt, which only the system may call), its
//! calls carried here through JNI to the provider's answers (provider.rs)
//! over the drive the worker keeps (worker.rs). Android may start the
//! process for the provider alone: until the app runs and is unlocked, the
//! drive holds nothing, the root says "Unlock Commonty" and lists nothing.
//! What changed after a sync is told back with notifyChange.
use super::fs::{Fs, Key, Snap};
use super::provider;
use super::worker::{self, Surface};
use crate::device::Device;
use commonty_drive::diff::{diff, Change};
use commonty_drive::tree::{Node, Tree};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong, jstring};
use jni::{JNIEnv, JavaVM};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::Duration;
use tauri::AppHandle;

#[path = "android_check.rs"]
mod check;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// the JVM and org.commonty.app.Drive, kept by its first call (a thread Rust
// started sees only the system's classes)
static JVM: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();
// the emulator test's drive, in place of the worker's (android_check.rs)
static CHECKED: RwLock<Option<Arc<Fs>>> = RwLock::new(None);
// the emulator test standing in for a process started for the provider alone
static ENDED: AtomicBool = AtomicBool::new(false);
// each calling app's packages, as the system resolves its uid
static CALLERS: OnceLock<Mutex<HashMap<u32, String>>> = OnceLock::new();

fn callers_map() -> MutexGuard<'static, HashMap<u32, String>> {
    lock(CALLERS.get_or_init(Default::default))
}

/// The drive the provider answers from: none while the app has not run in
/// this process
fn drive() -> Option<Arc<Fs>> {
    if ENDED.load(Ordering::SeqCst) {
        return None;
    }
    if let Some(fs) = CHECKED.read().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(fs);
    }
    worker::running().map(|w| w.fs.clone())
}

/// A caller as the mass-change guard counts it (provider::caller)
pub(crate) fn caller_name(uid: u32) -> String {
    provider::caller(uid, callers_map().get(&uid).map(String::as_str))
}

/// The drive's answers made for the provider: callers by uid, and an open
/// while locked refused at once (the Files app shows its Unlock button)
pub(crate) fn callers(mut fs: Fs) -> Fs {
    fs.locked_wait = Duration::ZERO;
    fs.callers(caller_name)
}

/// What the provider shows: the root while the switch is on, and the
/// folders to tell the system about
#[derive(Default)]
struct Provider {
    shown: AtomicBool,
    roots: AtomicBool,
    folders: Mutex<BTreeSet<String>>,
}

/// The folders whose listings differ between two trees: each changed
/// node's folder, then and now
fn folders(old: &Tree, new: &Tree) -> BTreeSet<String> {
    let parent_of = |t: &Tree, n: &Node| n.parent.as_ref().and_then(|p| t.get(p)).map(|p| provider::doc_id(&super::fs::key_of(p)));
    let mut out = BTreeSet::new();
    for c in diff(old, new) {
        match c {
            Change::Delete(id) => out.extend(old.get(&id).and_then(|n| parent_of(old, n))),
            Change::Create(n) => out.extend(parent_of(new, &n)),
            Change::Update(n) => {
                out.extend(parent_of(new, &n));
                out.extend(old.get(&n.id).and_then(|o| parent_of(old, o)));
            }
        }
    }
    out
}

impl Surface for Provider {
    fn shown(&self) -> bool {
        self.shown.load(Ordering::SeqCst)
    }

    fn show(&self, _: &Arc<Fs>, on: bool) {
        self.shown.store(on, Ordering::SeqCst);
        self.roots.store(true, Ordering::SeqCst);
    }

    fn changed(&self, _: &Fs, old: &Snap, new: &Snap) {
        let had = old.tree.get(&commonty_drive::tree::Id::root()).is_some();
        let has = new.tree.get(&commonty_drive::tree::Id::root()).is_some();
        if old.unlocked != new.unlocked || had != has {
            self.roots.store(true, Ordering::SeqCst);
        }
        lock(&self.folders).extend(folders(&old.tree, &new.tree));
    }

    fn flush(&self) {
        let roots = self.roots.swap(false, Ordering::SeqCst);
        let folders: Vec<String> = std::mem::take(&mut *lock(&self.folders)).into_iter().collect();
        if roots || !folders.is_empty() {
            tell(roots, &folders);
        }
    }

    fn status(&self, on: bool) -> Value {
        json!({ "on": on, "mounted": self.shown() })
    }
}

// notifyChange for the roots and each folder, through Drive.changed
fn tell(roots: bool, folders: &[String]) {
    let Some((vm, class)) = JVM.get() else { return };
    let said = json!({ "roots": roots, "folders": folders }).to_string();
    let r = vm.attach_current_thread().and_then(|mut env| {
        let s = env.new_string(said)?;
        let class: &JClass = class.as_obj().into();
        env.call_static_method(class, "changed", "(Ljava/lang/String;)V", &[JValue::Object(&s)]).map(|_| ())
    });
    if let Err(e) = r {
        eprintln!("drive: the system not told: {e}");
    }
}

/// The drive started with the app: the provider answers from it, and the
/// emulator test runs when it was asked for
pub(crate) fn start(app: &AppHandle) {
    check::maybe_run();
    worker::start(app, Box::<Provider>::default());
}

/// The switch moved, or the page asks how the folder is
pub(crate) fn status(device: &Device) -> Value {
    worker::status(device, |on| json!({ "on": on, "mounted": false }))
}

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn answer(env: &mut JNIEnv, v: Value) -> jstring {
    env.new_string(v.to_string()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Drive.nativeInit(): the JVM and the class kept, for notifyChange
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeInit(env: JNIEnv, class: JClass) {
    if JVM.get().is_some() {
        return;
    }
    if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(&class)) {
        let _ = JVM.set((vm, class));
    }
}

/// Drive.nativeCall(op, args, uid, packages): one provider call, its
/// answer as JSON. `packages` are the system's for the calling uid
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeCall<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, op: JString<'l>, args: JString<'l>, uid: jint, packages: JString<'l>) -> jstring {
    let (op, args, packages) = (text(&mut env, &op), text(&mut env, &args), text(&mut env, &packages));
    let uid = uid as u32;
    // a uid's packages, as the system gave them; none given names no one
    if !packages.is_empty() {
        callers_map().insert(uid, packages);
    }
    let a: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
    let fs = drive();
    let mut v = provider::call(fs.as_deref(), &op, &a, uid);
    if op == "root" {
        // the switch: off, no root; the process started for the provider alone shows it
        let alone = worker::running().is_none() || ENDED.load(Ordering::SeqCst);
        v["shown"] = json!(alone || worker::running().is_some_and(|w| w.surface.shown()) || CHECKED.read().is_ok_and(|c| c.is_some()));
    }
    answer(&mut env, v)
}

/// Drive.nativeRead(fh, offset, size, into): bytes read, or -errno
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeRead<'l>(env: JNIEnv<'l>, _: JClass<'l>, fh: jlong, offset: jlong, size: jint, into: JByteArray<'l>) -> jint {
    match provider::read(drive().as_deref(), fh as u64, offset as u64, size.max(0) as u32) {
        Ok(b) => {
            let signed: &[i8] = as_i8(&b);
            match env.set_byte_array_region(&into, 0, signed) {
                Ok(()) => b.len() as jint,
                Err(_) => -5,
            }
        }
        Err(code) => -code,
    }
}

fn as_i8(b: &[u8]) -> &[i8] {
    // u8 and i8 share size and alignment
    unsafe { std::slice::from_raw_parts(b.as_ptr().cast(), b.len()) }
}

/// Drive.nativeWrite(fh, offset, size, from): bytes written, or -errno
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeWrite<'l>(env: JNIEnv<'l>, _: JClass<'l>, fh: jlong, offset: jlong, size: jint, from: JByteArray<'l>) -> jint {
    let Ok(mut b) = env.convert_byte_array(&from) else { return -5 };
    b.truncate(size.max(0) as usize);
    match provider::write(drive().as_deref(), fh as u64, offset as u64, &b) {
        Ok(n) => n as jint,
        Err(code) => -code,
    }
}

/// Drive.nativeSize(fh): the open file's size, or -errno
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeSize(_: JNIEnv, _: JClass, fh: jlong) -> jlong {
    match provider::size(drive().as_deref(), fh as u64) {
        Ok(n) => n as jlong,
        Err(code) => -(code as jlong),
    }
}

/// Drive.nativeFsync(fh): 0, or -errno
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeFsync(_: JNIEnv, _: JClass, fh: jlong) -> jint {
    match provider::fsync(drive().as_deref(), fh as u64) {
        Ok(()) => 0,
        Err(code) => -code,
    }
}

/// Drive.nativeRelease(fh)
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeRelease(_: JNIEnv, _: JClass, fh: jlong) {
    provider::release(drive().as_deref(), fh as u64);
}

/// Drive.nativeCheck(json): the emulator test's own calls, in a
/// debuggable build only and once the test's drive is in place
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_Drive_nativeCheck<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, args: JString<'l>) -> jstring {
    let a: Value = serde_json::from_str(&text(&mut env, &args)).unwrap_or(Value::Null);
    let v = check::call(&a).unwrap_or_else(|e| json!({ "error": e }));
    answer(&mut env, v)
}

/// The test's drive in place of the worker's
fn set_checked(fs: Option<Arc<Fs>>) {
    *CHECKED.write().unwrap_or_else(|e| e.into_inner()) = fs;
}

/// The test's process as one the system started for the provider alone:
/// no drive held, the worker's either
fn set_ended(ended: bool) {
    ENDED.store(ended, Ordering::SeqCst);
}

// the root and every folder told, as after an unlock
fn tell_all(t: &Tree) {
    let mut f: Vec<String> = t.nodes().filter(|n| n.kind == commonty_drive::tree::Kind::Folder).map(|n| provider::doc_id(&super::fs::key_of(n))).collect();
    f.retain(|id| provider::key_of(id) != Some(Key::Photos));
    tell(true, &f);
}

/// Drive.check: the emulator test's walk through the provider
fn run_check() -> Result<String, String> {
    let (vm, class) = JVM.get().ok_or("the provider was not created")?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let class: &JClass = class.as_obj().into();
    let out = env.call_static_method(class, "check", "()Ljava/lang/String;", &[]).and_then(|v| v.l());
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    let out: JObject = out.map_err(|e| e.to_string())?;
    let s = JString::from(out);
    let got: String = env.get_string(&s).map_err(|e| e.to_string())?.into();
    Ok(got)
}
