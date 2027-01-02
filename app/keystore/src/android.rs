//! Android: each secret encrypted with an AES key the Android Keystore holds
//! (in the phone's secure hardware where it has some), through JNI. The key
//! works only for a while after the person proved it is them (fingerprint,
//! face or the phone's PIN), the same 30 minutes the app stays unlocked
//! when idle; past that, opening it asks the system to confirm first
use crate::{check_name, read_if_there, write_private, Error, KeyStore, Result, Secret};
use jni::objects::{JByteArray, JObject, JValue};
use jni::{JNIEnv, JavaVM};
use std::path::PathBuf;
use zeroize::Zeroizing;

// a key's rules cannot change once made: the key that needs the person has
// its own name (the one before it, "commonty-app-device", did not)
const ALIAS: &str = "commonty-app-device-auth";
// a TV's (`for_tv`): it works with no person there, as a TV has no screen lock
const TV_ALIAS: &str = "commonty-app-tv";
// what a phone needs to send its photos while Commonty is locked (`for_photos`)
const PHOTOS_ALIAS: &str = "commonty-photos-locked";
const PROVIDER: &str = "AndroidKeyStore";
const TRANSFORM: &str = "AES/GCM/NoPadding";
// Cipher.ENCRYPT_MODE, Cipher.DECRYPT_MODE; KeyProperties.PURPOSE_ENCRYPT | PURPOSE_DECRYPT
const ENCRYPT: i32 = 1;
const DECRYPT: i32 = 2;
const PURPOSES: i32 = 1 | 2;
use crate::AUTH_WINDOW_SECS as VALIDITY;
// KeyProperties.AUTH_BIOMETRIC_STRONG | AUTH_DEVICE_CREDENTIAL, Android 11+
const AUTH_BIOMETRIC_OR_CREDENTIAL: i32 = 1 | 2;
const ANDROID_11: i32 = 30;
const NOT_AUTHENTICATED: &str = "android/security/keystore/UserNotAuthenticatedException";
const BAD_TAG: &str = "javax/crypto/AEADBadTagException";
const INVALIDATED: &str = "android/security/keystore/KeyPermanentlyInvalidatedException";
const ENDED: &str =
    "the phone's lock screen was turned off, which ends the device key: join this phone again";

pub struct AndroidStore {
    dir: PathBuf,
    alias: &'static str,
}

// whether the key works only after the person proved it is them
fn needs_person(alias: &str) -> bool {
    alias == ALIAS
}

// what a person reads; what happened goes to the log (`thrown_as`)
fn failed(e: jni::errors::Error) -> Error {
    eprintln!("keystore: {e}");
    Error::Failed("The phone's secure key store failed. Restart the phone, then try again.".into())
}

/// The pending exception's class and message, cleared: for the log alone
fn thrown_as(env: &mut JNIEnv, e: &JObject) -> String {
    let said = env
        .call_method(e, "toString", "()Ljava/lang/String;", &[])
        .and_then(|s| s.l())
        .and_then(|s| Ok(env.get_string(&s.into())?.into()));
    let _ = env.exception_clear();
    said.unwrap_or_else(|_| "an exception that does not name itself".into())
}

fn with_env<T>(f: impl FnOnce(&mut JNIEnv) -> jni::errors::Result<T>) -> Result<T> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(failed)?;
    let mut env = vm.attach_current_thread().map_err(failed)?;
    let out = f(&mut env);
    let mut thrown = None;
    if env.exception_check().unwrap_or(false) {
        let e = env.exception_occurred().ok();
        let _ = env.exception_clear();
        thrown = e.map(|e| {
            let said = thrown_as(&mut env, &e);
            eprintln!("keystore: {said}");
            let is = |env: &mut JNIEnv, class: &str| env.is_instance_of(&e, class).unwrap_or(false);
            if is(&mut env, NOT_AUTHENTICATED) {
                Thrown::NotAuthenticated
            } else if is(&mut env, INVALIDATED) {
                Thrown::Invalidated
            } else if is(&mut env, BAD_TAG) {
                Thrown::BadTag
            } else {
                Thrown::Other
            }
        });
    }
    match (out, thrown) {
        (Ok(v), _) => Ok(v),
        (Err(_), Some(Thrown::NotAuthenticated)) => {
            // the system's own prompt; the person unlocks again after it
            let _ = confirm(&mut env);
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            Err(Error::Confirm)
        }
        (Err(_), Some(Thrown::Invalidated)) => Err(Error::Failed(ENDED.into())),
        (Err(_), Some(Thrown::BadTag)) => Err(Error::Gone),
        (Err(e), _) => Err(failed(e)),
    }
}

enum Thrown {
    NotAuthenticated,
    Invalidated,
    /// what was to be opened was not sealed with this key
    BadTag,
    Other,
}

/// The phone's own check (fingerprint, face or PIN), shown over the app:
/// KeyguardManager's confirm screen, which renews the key's window
fn confirm(env: &mut JNIEnv) -> jni::errors::Result<()> {
    let ctx = ndk_context::android_context();
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
    let service = env.new_string("keyguard")?;
    let keyguard = env
        .call_method(
            &activity,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(&service)],
        )?
        .l()?;
    let title = env.new_string("Unlock Commonty")?;
    let intent = env
        .call_method(
            &keyguard,
            "createConfirmDeviceCredentialIntent",
            "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/Intent;",
            &[JValue::Object(&title), JValue::Object(&JObject::null())],
        )?
        .l()?;
    if intent.is_null() {
        // no lock screen: the key could not have been made
        return Ok(());
    }
    // started from the app's context, not an activity: Intent.FLAG_ACTIVITY_NEW_TASK
    env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)])?;
    env.call_method(
        &activity,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(&intent)],
    )?;
    Ok(())
}

fn sdk(env: &mut JNIEnv) -> jni::errors::Result<i32> {
    env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
        .i()
}

fn strings<'a>(env: &mut JNIEnv<'a>, items: &[&str]) -> jni::errors::Result<JObject<'a>> {
    let array = env.new_object_array(items.len() as i32, "java/lang/String", JObject::null())?;
    for (i, s) in items.iter().enumerate() {
        let s = env.new_string(s)?;
        env.set_object_array_element(&array, i as i32, s)?;
    }
    Ok(array.into())
}

/// An AES key of the app's, made the first time
fn key<'a>(env: &mut JNIEnv<'a>, alias: &str) -> jni::errors::Result<JObject<'a>> {
    let person = needs_person(alias);
    let provider = env.new_string(PROVIDER)?;
    let store = env
        .call_static_method(
            "java/security/KeyStore",
            "getInstance",
            "(Ljava/lang/String;)Ljava/security/KeyStore;",
            &[JValue::Object(&provider)],
        )?
        .l()?;
    env.call_method(
        &store,
        "load",
        "(Ljava/security/KeyStore$LoadStoreParameter;)V",
        &[JValue::Object(&JObject::null())],
    )?;
    let alias = env.new_string(alias)?;
    let found = env
        .call_method(
            &store,
            "getKey",
            "(Ljava/lang/String;[C)Ljava/security/Key;",
            &[JValue::Object(&alias), JValue::Object(&JObject::null())],
        )?
        .l()?;
    if !found.is_null() {
        return Ok(found);
    }
    let builder = env.new_object(
        "android/security/keystore/KeyGenParameterSpec$Builder",
        "(Ljava/lang/String;I)V",
        &[JValue::Object(&alias), JValue::Int(PURPOSES)],
    )?;
    let builder_type = "Landroid/security/keystore/KeyGenParameterSpec$Builder;";
    let gcm = strings(env, &["GCM"])?;
    env.call_method(
        &builder,
        "setBlockModes",
        format!("([Ljava/lang/String;){builder_type}"),
        &[JValue::Object(&gcm)],
    )?;
    let none = strings(env, &["NoPadding"])?;
    env.call_method(
        &builder,
        "setEncryptionPaddings",
        format!("([Ljava/lang/String;){builder_type}"),
        &[JValue::Object(&none)],
    )?;
    env.call_method(&builder, "setKeySize", format!("(I){builder_type}"), &[JValue::Int(256)])?;
    // only after the person proved it is them, for the idle lock's while
    if person {
        env.call_method(
            &builder,
            "setUserAuthenticationRequired",
            format!("(Z){builder_type}"),
            &[JValue::Bool(1)],
        )?;
    }
    if !person {
        // nothing to ask for
    } else if sdk(env)? >= ANDROID_11 {
        env.call_method(
            &builder,
            "setUserAuthenticationParameters",
            format!("(II){builder_type}"),
            &[JValue::Int(VALIDITY), JValue::Int(AUTH_BIOMETRIC_OR_CREDENTIAL)],
        )?;
    } else {
        env.call_method(
            &builder,
            "setUserAuthenticationValidityDurationSeconds",
            format!("(I){builder_type}"),
            &[JValue::Int(VALIDITY)],
        )?;
    }
    // in the phone's StrongBox (its own secure chip) where it has one, else
    // the keystore's trusted environment
    let strongbox = has_strongbox(env)?;
    if strongbox {
        env.call_method(&builder, "setIsStrongBoxBacked", format!("(Z){builder_type}"), &[JValue::Bool(1)])?;
    }
    match generate(env, &builder, &provider) {
        Ok(key) => {
            eprintln!("keystore: the device key's key made in {}", if strongbox { "StrongBox" } else { "the keystore, without StrongBox" });
            Ok(key)
        }
        Err(e) if strongbox => {
            // StrongBoxUnavailableException: a chip that cannot hold this key
            if env.exception_check().unwrap_or(false) {
                let x = env.exception_occurred()?;
                let _ = env.exception_clear();
                eprintln!("keystore: {}", thrown_as(env, &x));
            }
            eprintln!("keystore: StrongBox refused the key ({e}); made in the keystore without it");
            env.call_method(&builder, "setIsStrongBoxBacked", format!("(Z){builder_type}"), &[JValue::Bool(0)])?;
            generate(env, &builder, &provider)
        }
        Err(e) => Err(e),
    }
}

/// PackageManager.FEATURE_STRONGBOX_KEYSTORE
fn has_strongbox(env: &mut JNIEnv) -> jni::errors::Result<bool> {
    let ctx = ndk_context::android_context();
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };
    let pm = env
        .call_method(&context, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?
        .l()?;
    let feature = env.new_string("android.hardware.strongbox_keystore")?;
    env.call_method(&pm, "hasSystemFeature", "(Ljava/lang/String;)Z", &[JValue::Object(&feature)])?
        .z()
}

fn generate<'a>(env: &mut JNIEnv<'a>, builder: &JObject, provider: &JObject) -> jni::errors::Result<JObject<'a>> {
    let spec = env
        .call_method(
            builder,
            "build",
            "()Landroid/security/keystore/KeyGenParameterSpec;",
            &[],
        )?
        .l()?;
    let aes = env.new_string("AES")?;
    let generator = env
        .call_static_method(
            "javax/crypto/KeyGenerator",
            "getInstance",
            "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",
            &[JValue::Object(&aes), JValue::Object(provider)],
        )?
        .l()?;
    env.call_method(
        &generator,
        "init",
        "(Ljava/security/spec/AlgorithmParameterSpec;)V",
        &[JValue::Object(&spec)],
    )?;
    env.call_method(&generator, "generateKey", "()Ljavax/crypto/SecretKey;", &[])?
        .l()
}

fn cipher<'a>(env: &mut JNIEnv<'a>) -> jni::errors::Result<JObject<'a>> {
    let t = env.new_string(TRANSFORM)?;
    env.call_static_method(
        "javax/crypto/Cipher",
        "getInstance",
        "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
        &[JValue::Object(&t)],
    )?
    .l()
}

fn final_bytes(env: &mut JNIEnv, cipher: &JObject, input: &[u8]) -> jni::errors::Result<Vec<u8>> {
    let input = env.byte_array_from_slice(input)?;
    let out: JByteArray = env
        .call_method(cipher, "doFinal", "([B)[B", &[JValue::Object(&input)])?
        .l()?
        .into();
    env.convert_byte_array(out)
}

/// Where the app's key is kept, as the keystore reports it: StrongBox, the
/// trusted environment, or software (for the log and the phone test)
pub fn kept_in() -> Result<String> {
    with_env(|env| {
        let key = key(env, ALIAS)?;
        let algorithm = env.call_method(&key, "getAlgorithm", "()Ljava/lang/String;", &[])?.l()?;
        let provider = env.new_string(PROVIDER)?;
        let factory = env
            .call_static_method(
                "javax/crypto/SecretKeyFactory",
                "getInstance",
                "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/SecretKeyFactory;",
                &[JValue::Object(&algorithm), JValue::Object(&provider)],
            )?
            .l()?;
        let class = env.find_class("android/security/keystore/KeyInfo")?;
        let info = env
            .call_method(
                &factory,
                "getKeySpec",
                "(Ljavax/crypto/SecretKey;Ljava/lang/Class;)Ljava/security/spec/KeySpec;",
                &[JValue::Object(&key), JValue::Object(&class)],
            )?
            .l()?;
        if sdk(env)? >= 31 {
            // KeyProperties.SECURITY_LEVEL_*
            let level = env.call_method(&info, "getSecurityLevel", "()I", &[])?.i()?;
            return Ok(match level {
                2 => "StrongBox",
                1 => "the trusted environment",
                0 => "software",
                _ => "an unknown place",
            }
            .to_string());
        }
        let hw = env.call_method(&info, "isInsideSecureHardware", "()Z", &[])?.z()?;
        Ok(if hw { "secure hardware" } else { "software" }.to_string())
    })
}

impl AndroidStore {
    pub fn new(dir: PathBuf) -> AndroidStore {
        AndroidStore { dir, alias: ALIAS }
    }

    /// A TV's store (docs/design/tv.md, On the TV), and never a phone's: its
    /// key stays in the TV's keystore, and works with no person there
    pub fn for_tv(dir: PathBuf) -> AndroidStore {
        AndroidStore { dir, alias: TV_ALIAS }
    }

    /// For Photos on a locked phone (docs/design/add-key.md, On Android), and
    /// for nothing else: it works with no person there, once the phone was
    /// unlocked after a restart, since what it seals lies in the app's own
    /// folder, which Android opens only then. `Gone` when the Keystore no
    /// longer has the key that sealed it
    pub fn for_photos(dir: PathBuf) -> AndroidStore {
        AndroidStore { dir, alias: PHOTOS_ALIAS }
    }

    /// The Keystore's key for Photos goes: what it sealed is `Gone`
    pub fn forget_photos() -> Result<()> {
        with_env(|env| {
            let provider = env.new_string(PROVIDER)?;
            let store = env
                .call_static_method("java/security/KeyStore", "getInstance", "(Ljava/lang/String;)Ljava/security/KeyStore;", &[JValue::Object(&provider)])?
                .l()?;
            env.call_method(&store, "load", "(Ljava/security/KeyStore$LoadStoreParameter;)V", &[JValue::Object(&JObject::null())])?;
            let alias = env.new_string(PHOTOS_ALIAS)?;
            env.call_method(&store, "deleteEntry", "(Ljava/lang/String;)V", &[JValue::Object(&alias)])?;
            Ok(())
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.aks"))
    }
}

impl KeyStore for AndroidStore {
    fn id(&self) -> &'static str {
        "android"
    }
    fn kind(&self) -> &'static str {
        "the Android keystore"
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn ready(&self) -> Result<()> {
        if !needs_person(self.alias) {
            return Ok(());
        }
        let secure = with_env(|env| {
            let ctx = ndk_context::android_context();
            let context = unsafe { JObject::from_raw(ctx.context().cast()) };
            let service = env.new_string("keyguard")?;
            let keyguard = env
                .call_method(&context, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)])?
                .l()?;
            env.call_method(&keyguard, "isDeviceSecure", "()Z", &[])?.z()
        })?;
        if secure { Ok(()) } else { Err(Error::NoLock) }
    }
    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        // the key needs the person: without a lock Android refuses to make it
        self.ready()?;
        let alias = self.alias;
        let (iv, sealed) = with_env(|env| {
            let key = key(env, alias)?;
            let c = cipher(env)?;
            env.call_method(&c, "init", "(ILjava/security/Key;)V", &[JValue::Int(ENCRYPT), JValue::Object(&key)])?;
            let iv: JByteArray = env.call_method(&c, "getIV", "()[B", &[])?.l()?.into();
            let iv = env.convert_byte_array(iv)?;
            Ok((iv, final_bytes(env, &c, secret)?))
        })?;
        let mut out = vec![iv.len() as u8];
        out.extend_from_slice(&iv);
        out.extend_from_slice(&sealed);
        write_private(&self.path(name), &out)
    }
    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(bytes) = read_if_there(&self.path(name))? else {
            return Ok(None);
        };
        let n = *bytes.first().ok_or(Error::Refused)? as usize;
        if bytes.len() < 1 + n + 16 {
            return Err(Error::Failed(format!("{name}: not a sealed key file")));
        }
        let (iv, sealed) = bytes[1..].split_at(n);
        let alias = self.alias;
        let open = with_env(|env| {
            let key = key(env, alias)?;
            let c = cipher(env)?;
            let iv = env.byte_array_from_slice(iv)?;
            let spec = env.new_object("javax/crypto/spec/GCMParameterSpec", "(I[B)V", &[JValue::Int(128), JValue::Object(&iv)])?;
            env.call_method(
                &c,
                "init",
                "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V",
                &[JValue::Int(DECRYPT), JValue::Object(&key), JValue::Object(&spec)],
            )?;
            final_bytes(env, &c, sealed)
        })
        .map_err(|e| match e {
            Error::Confirm => Error::Confirm,
            Error::Failed(why) if why == ENDED => Error::Failed(why),
            e if alias == PHOTOS_ALIAS => e,
            _ => Error::Refused,
        })?;
        Ok(Some(Zeroizing::new(open)))
    }
}
