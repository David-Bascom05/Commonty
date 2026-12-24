// Android: passkeys through Credential Manager (Google Password Manager and
// other providers) with the PRF extension. Rust cannot implement Java's
// callbacks, so the calls go through org.commonty.app.Passkeys
// (android/org/commonty/app/Passkeys.kt), which blocks until the system
// answers and returns the WebAuthn JSON.

use crate::{challenge, require_uv, Authenticator, Unlocked, RP_ID, RP_NAME};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::JavaVM;
use serde_json::{json, Value};
use zeroize::Zeroizing;

pub struct CredentialManager;

const HELPER: &str = "org.commonty.app.Passkeys";

// one call to the helper: `method(Context, String) -> String`
// what a person reads of a failed call into Java; the log has what happened
fn jni_failed(e: jni::errors::Error) -> String {
    eprintln!("passkeys: {e}");
    "The phone could not do that. Restart it, then try again.".into()
}

fn call(method: &str, request: &str) -> Result<String, String> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(jni_failed)?;
    let mut env = vm.attach_current_thread().map_err(jni_failed)?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };
    // a thread Rust started sees only the system's classes: the app's own
    // come through the app's class loader
    let loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .and_then(|v| v.l())
        .map_err(jni_failed)?;
    let name = env.new_string(HELPER).map_err(jni_failed)?;
    let class = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )
        .and_then(|v| v.l())
        .map_err(jni_failed)?;
    let class = JClass::from(class);
    let req = env.new_string(request).map_err(jni_failed)?;
    let out = env
        .call_static_method(
            &class,
            method,
            "(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&context), JValue::Object(&req)],
        )
        .and_then(|v| v.l());
    let out = match out {
        Ok(o) => o,
        Err(_) => {
            let _ = env.exception_clear();
            return Err("the passkey was not used".into());
        }
    };
    let s: String = env
        .get_string(&JString::from(out))
        .map_err(jni_failed)?
        .into();
    Ok(s)
}

fn prf_output(answer: &str) -> Result<Unlocked, String> {
    let v: Value = serde_json::from_str(answer).map_err(|_| "an odd answer from the passkey")?;
    if let Some(e) = v["error"].as_str() {
        return Err(e.to_string());
    }
    let first = v["clientExtensionResults"]["prf"]["results"]["first"]
        .as_str()
        .ok_or("this passkey does not support PRF: it cannot unlock an account")?;
    let out = B64.decode(first).map_err(|_| "an odd PRF output")?;
    if out.len() != 32 {
        return Err("an odd PRF output".into());
    }
    let mut secret = Zeroizing::new([0u8; 32]);
    secret.copy_from_slice(&out);
    let credential = B64
        .decode(v["rawId"].as_str().unwrap_or_default())
        .map_err(|_| "an odd credential id")?;
    let data = B64
        .decode(v["response"]["authenticatorData"].as_str().unwrap_or_default())
        .map_err(|_| "odd authenticator data")?;
    require_uv(&data, Unlocked { credential, secret })
}

// `method` "get" may offer another device; "getNow" answers at once, with
// NONE_YET when the phone has no such passkey yet
fn get(method: &str, rp: &str, salt: &[u8; 32], allow: Option<&[u8]>) -> Result<Unlocked, String> {
    let allow: Vec<Value> = allow
        .map(|id| vec![json!({ "type": "public-key", "id": B64.encode(id) })])
        .unwrap_or_default();
    let request = json!({
        "challenge": B64.encode(challenge()?),
        "rpId": rp,
        "allowCredentials": allow,
        "userVerification": "required",
        "timeout": 120000,
        "extensions": { "prf": { "eval": { "first": B64.encode(salt) } } },
    });
    prf_output(&call(method, &request.to_string())?)
}

const NONE_YET: &str = "no passkey for this request on the phone";

impl Authenticator for CredentialManager {
    fn way(&self) -> &'static str {
        "nativePasskey"
    }

    fn available(&self) -> bool {
        // Credential Manager is in the app (androidx.credentials) from Android 9
        true
    }

    fn enroll(
        &self,
        user: &[u8],
        name: &str,
        salt: &[u8; 32],
        _pin: Option<&str>,
    ) -> Result<Unlocked, String> {
        let request = json!({
            "challenge": B64.encode(challenge()?),
            "rp": { "id": RP_ID, "name": RP_NAME },
            "user": { "id": B64.encode(user), "name": name, "displayName": name },
            "pubKeyCredParams": [{ "type": "public-key", "alg": -7 }],
            "authenticatorSelection": {
                "residentKey": "required",
                "requireResidentKey": true,
                "userVerification": "required"
            },
            "timeout": 120000,
            "attestation": "none",
            "extensions": { "prf": { "eval": { "first": B64.encode(salt) } } },
        });
        let made: Value = serde_json::from_str(&call("create", &request.to_string())?)
            .map_err(|_| "an odd answer from the passkey")?;
        if let Some(e) = made["error"].as_str() {
            return Err(e.to_string());
        }
        if made["clientExtensionResults"]["prf"]["enabled"].as_bool() == Some(false) {
            return Err("this passkey does not support PRF: it cannot unlock an account".into());
        }
        // a provider that evaluates PRF when it makes the passkey needs no second prompt
        if made["clientExtensionResults"]["prf"]["results"]["first"].is_string()
            && made["response"]["authenticatorData"].is_string()
        {
            return prf_output(&made.to_string());
        }
        let id = B64
            .decode(made["rawId"].as_str().unwrap_or_default())
            .map_err(|_| "an odd credential id")?;
        // Google Password Manager lists a new passkey a moment after it says it
        // made it: ask without offering another device, and wait a little between
        for wait in [0u64, 500, 1000, 2000, 4000] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            match get("getNow", RP_ID, salt, Some(&id)) {
                Err(e) if e == NONE_YET => continue,
                r => return r,
            }
        }
        get("get", RP_ID, salt, Some(&id))
    }

    fn unlock_at(&self, rp: &str, salt: &[u8; 32], _pin: Option<&str>) -> Result<Unlocked, String> {
        get("get", rp, salt, None)
    }
}
