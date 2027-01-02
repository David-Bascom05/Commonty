//! What the phone's own job asks of the app's library (PhotosJob.kt), in a
//! process of its own with no device, no window and no key of the account's:
//! one run of photos_locked.rs, as long as the phone lets it go on.
use crate::photos_locked::{self, Ran, Run};
use crate::photos_phone::ThisPhone;
use commonty_app_device::android::{jni, without_a_window};
use jni::objects::{JClass, JObject, JString};
use jni::sys::{jint, jlong, jstring};
use jni::JNIEnv;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Job { stop: AtomicBool, left: AtomicI32 }
// by the job's number; a run begins with a new one
static JOBS: Mutex<BTreeMap<jint, Arc<Job>>> = Mutex::new(BTreeMap::new());
fn jobs<T>(f: impl FnOnce(&mut BTreeMap<jint, Arc<Job>>) -> T) -> T { f(&mut JOBS.lock().unwrap_or_else(|e| e.into_inner())) }

/// A job starts: what stopped it the last time no longer counts
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_PhotosJob_begin<'a>(_env: JNIEnv<'a>, _class: JClass<'a>, job: jint) {
    jobs(|all| all.insert(job, Arc::default()));
}

/// The phone wants it to end: it does, at its next part
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_PhotosJob_stop<'a>(_env: JNIEnv<'a>, _class: JClass<'a>, job: jint) {
    jobs(|all| if let Some(j) = all.get(&job) { j.stop.store(true, Ordering::SeqCst); });
}

/// How many files it has still to send
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_PhotosJob_left<'a>(_env: JNIEnv<'a>, _class: JClass<'a>, job: jint) -> jint {
    jobs(|all| all.get(&job).map_or(0, |j| j.left.load(Ordering::SeqCst)))
}

/// One run, on a thread of the job's; `before` in seconds, 0 for none. How
/// it ended, in a word PhotosJob.kt knows, or "error: .."
#[no_mangle]
pub extern "system" fn Java_org_commonty_app_PhotosJob_send<'a>(mut env: JNIEnv<'a>, _class: JClass<'a>, context: JObject<'a>, dir: JString<'a>, job: jint, before: jlong) -> jstring {
    let dir: Result<String, String> = env.get_string(&dir).map(Into::into).map_err(|e| e.to_string());
    let ran = dir.and_then(|dir| {
        without_a_window(&env, &context)?;
        one(Path::new(&dir), job, before)
    });
    let said = match ran {
        Ok(Ran::All) => "all".into(),
        Ok(Ran::Later) => "later".into(),
        Ok(Ran::Off) => "off".into(),
        Ok(Ran::Ended) => "ended".into(),
        Ok(Ran::Busy) => "busy".into(),
        Ok(Ran::Waits) => "waits".into(),
        Ok(Ran::NoBox) => "no box".into(),
        Ok(Ran::Stopped) => "stopped".into(),
        Err(e) => format!("error: {e}"),
    };
    env.new_string(said).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

fn one(dir: &Path, job: jint, before: jlong) -> Result<Ran, String> {
    let Some(mine) = jobs(|all| all.get(&job).cloned()) else { return Ok(Ran::Stopped) };
    let phone = ThisPhone::locked(dir);
    use crate::photos_phone::Phone;
    let Some(keys) = phone.keys()? else { return Ok(Ran::Off) };
    let how = Run {
        now: commonty_app_device::device::now(),
        before: (before > 0).then_some(before),
        going: &|| !mine.stop.load(Ordering::SeqCst),
        left: &|n| mine.left.store(i32::try_from(n).unwrap_or(i32::MAX), Ordering::SeqCst),
    };
    photos_locked::send(dir, keys, &phone, &how)
}
