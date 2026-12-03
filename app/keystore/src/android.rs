//! Android: each secret encrypted with an AES key the Android Keystore holds
//! (in the phone's secure hardware where it has some), through JNI
use crate::{check_name, read_if_there, write_private, Error, KeyStore, Result, Secret};
use jni::objects::{JByteArray, JObject, JValue};
use jni::{JNIEnv, JavaVM};
use std::path::PathBuf;
use zeroize::Zeroizing;

const ALIAS: &str = "commonty-app-device";
const PROVIDER: &str = "AndroidKeyStore";
const TRANSFORM: &str = "AES/GCM/NoPadding";
// Cipher.ENCRYPT_MODE, Cipher.DECRYPT_MODE; KeyProperties.PURPOSE_ENCRYPT | PURPOSE_DECRYPT
const ENCRYPT: i32 = 1;
const DECRYPT: i32 = 2;
const PURPOSES: i32 = 1 | 2;

pub struct AndroidStore {
    dir: PathBuf,
}

fn failed(e: jni::errors::Error) -> Error {
    Error::Failed(format!("Android keystore: {e}"))
}

fn with_env<T>(f: impl FnOnce(&mut JNIEnv) -> jni::errors::Result<T>) -> Result<T> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(failed)?;
    let mut env = vm.attach_current_thread().map_err(failed)?;
    let out = f(&mut env);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    out.map_err(failed)
}

fn strings<'a>(env: &mut JNIEnv<'a>, items: &[&str]) -> jni::errors::Result<JObject<'a>> {
    let array = env.new_object_array(items.len() as i32, "java/lang/String", JObject::null())?;
    for (i, s) in items.iter().enumerate() {
        let s = env.new_string(s)?;
        env.set_object_array_element(&array, i as i32, s)?;
    }
    Ok(array.into())
}

/// The app's AES key, made the first time
fn key<'a>(env: &mut JNIEnv<'a>) -> jni::errors::Result<JObject<'a>> {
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
    let alias = env.new_string(ALIAS)?;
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
    let spec = env
        .call_method(
            &builder,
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
            &[JValue::Object(&aes), JValue::Object(&provider)],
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

impl AndroidStore {
    pub fn new(dir: PathBuf) -> AndroidStore {
        AndroidStore { dir }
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
    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        let (iv, sealed) = with_env(|env| {
            let key = key(env)?;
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
        let open = with_env(|env| {
            let key = key(env)?;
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
        .map_err(|_| Error::Refused)?;
        Ok(Some(Zeroizing::new(open)))
    }
}
