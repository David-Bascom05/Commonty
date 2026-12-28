//! Android's side of sending while locked (photos_locked.rs): the phone's own
//! key, and what its job calls (app/android, PhotosJob.kt). That job runs in a
//! process of its own, which never holds anything of the unlocked app.
use commonty_storage::crypto;

const WHAT: &[u8] = b"commonty photos while locked v1";

// Each file under a key of its own, which alone goes to the phone's keystore:
// that one is slow with much. The sealed key's length, the sealed key, the file
fn seal(plain: &[u8], keystore: impl Fn(&[u8]) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let key: [u8; 32] = crypto::random_bytes().map_err(|e| e.to_string())?;
    let kept = keystore(&key)?;
    let mut out = u16::try_from(kept.len()).map_err(|_| "an odd answer from the phone")?.to_le_bytes().to_vec();
    out.extend(&kept);
    out.extend(crypto::seal(&key, WHAT, plain).map_err(|e| e.to_string())?);
    Ok(out)
}

fn open(sealed: &[u8], keystore: impl Fn(&[u8]) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let short = "a file of photos sent while locked is cut short";
    let (len, rest) = sealed.split_first_chunk::<2>().ok_or(short)?;
    let (kept, body) = rest.split_at_checked(u16::from_le_bytes(*len) as usize).ok_or(short)?;
    let key: [u8; 32] = keystore(kept)?.try_into().map_err(|_| "an odd answer from the phone")?;
    crypto::open(&key, WHAT, body).map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub(crate) struct PhoneKey;
#[cfg(target_os = "android")]
impl crate::photos_locked::Keys for PhoneKey {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> { seal(plain, commonty_app_device::android::photos_seal) }
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> { open(sealed, commonty_app_device::android::photos_open) }
}

#[cfg(target_os = "android")]
mod called {
    use crate::photos_locked::{send, After};
    use crate::photos_phone::ThisPhone;
    use commonty_app_device::android::{self, jni};
    use jni::objects::{JObject, JString, JValue};
    use jni::sys::jint;
    use jni::JNIEnv;

    #[no_mangle]
    pub extern "system" fn Java_org_commonty_app_PhotosJob_begin(env: JNIEnv, _: JObject, app: JObject) {
        if let Err(e) = android::begin(&env, &app) { eprintln!("photos while locked: {e}"); }
    }

    /// 0 all sent, 1 some left, 2 nothing is set up (PhotosJob.kt)
    #[no_mangle]
    pub extern "system" fn Java_org_commonty_app_PhotosJob_send(mut env: JNIEnv, job: JObject, dir: JString, run: jint) -> jint {
        let left = 1;
        let Ok(dir) = env.get_string(&dir).map(|d| std::path::PathBuf::from(String::from(d))) else { return left };
        let (Ok(vm), Ok(job)) = (env.get_java_vm(), env.new_global_ref(job)) else { return left };
        let going = || vm.attach_current_thread().and_then(|mut env| env.call_method(&job, "going", "(I)Z", &[JValue::Int(run)])?.z()).unwrap_or(false);
        // on a thread of Rust's own: what each call to the phone makes there
        // is let go with the call, however long the run
        let after = std::thread::scope(|s| s.spawn(|| send(&dir, &crate::photos_job::PhoneKey, &ThisPhone, commonty_app_device::device::now(), &going)).join());
        match after {
            Ok(Ok(After::Done)) => 0,
            Ok(Ok(After::Left)) => left,
            Ok(Ok(After::Nothing)) => 2,
            Ok(Err(e)) => { eprintln!("photos while locked: {e}"); left }
            Err(_) => left,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_opens_with_the_phones_key_alone_and_only_whole() {
        let flip = |b: &[u8]| Ok(b.iter().map(|b| b ^ 7).collect::<Vec<u8>>());
        let sealed = seal(b"what is sent", flip).unwrap();
        assert_eq!(open(&sealed, flip).unwrap(), b"what is sent");
        assert_ne!(sealed, seal(b"what is sent", flip).unwrap());
        assert!(open(&sealed, |b| Ok(b.to_vec())).is_err(), "another phone's key");
        assert!(open(&sealed, |_| Err("gone".into())).is_err());
        for n in 0..sealed.len() { assert!(open(&sealed[..n], flip).is_err(), "cut at {n}"); }
    }
}
