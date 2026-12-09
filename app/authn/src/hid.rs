// Linux and Mac: the security key over USB HID, CTAP2 with hmac-secret
// (ctap-hid-fido2). The salt sent is PRF's, so the output is the same one
// webauthn.dll or a browser's PRF gives for this key.

use crate::{challenge, prf_salt, require_uv, Authenticator, Unlocked, RP_ID, SET_A_PIN};
use ctap_hid_fido2::fidokey::{
    AssertionExtension, CredentialExtension, GetAssertionArgsBuilder, MakeCredentialArgsBuilder,
};
use ctap_hid_fido2::public_key_credential_user_entity::PublicKeyCredentialUserEntity;
use ctap_hid_fido2::{FidoKeyHid, FidoKeyHidFactory, LibCfg};
use zeroize::Zeroizing;

pub struct Hid;

fn cfg() -> LibCfg {
    let mut c = LibCfg::init();
    // the app says "touch your key" itself; nothing printed
    c.enable_keep_alive_msg = false;
    c.keep_alive_msg = String::new();
    c
}

fn device() -> Result<FidoKeyHid, String> {
    let mut devices = ctap_hid_fido2::get_fidokey_devices();
    match devices.len() {
        0 => Err("no security key: plug one in".into()),
        1 => FidoKeyHidFactory::create(&cfg()).map_err(|e| format!("the security key: {e}")),
        _ => {
            // several: the first one; the person unplugs the others to choose
            let d = devices.remove(0).param;
            FidoKeyHidFactory::create_by_params(&[d], &cfg())
                .map_err(|e| format!("the security key: {e}"))
        }
    }
}

fn evaluate(
    dev: &FidoKeyHid,
    rp: &str,
    credential: Option<&[u8]>,
    salt: &[u8; 32],
    pin: Option<&str>,
) -> Result<Unlocked, String> {
    let c = challenge()?;
    let ext = [AssertionExtension::HmacSecret(Some(prf_salt(salt)))];
    let mut b = GetAssertionArgsBuilder::new(rp, &c).extensions(&ext);
    if let Some(id) = credential {
        b = b.credential_id(id);
    }
    // with a PIN, or the key's own verification (uv); never neither
    if let Some(p) = pin {
        b = b.pin(p);
    }
    let found = dev.get_assertion_with_args(&b.build()).map_err(|e| refusal(&e, pin))?;
    let a = found
        .into_iter()
        .next()
        .ok_or("this key holds no Commonty sign-in")?;
    let out = a
        .extensions
        .iter()
        .find_map(|e| match e {
            AssertionExtension::HmacSecret(Some(o)) => Some(*o),
            _ => None,
        })
        .ok_or("this security key does not support hmac-secret")?;
    require_uv(
        &a.auth_data,
        Unlocked {
            credential: a.credential_id,
            secret: Zeroizing::new(out),
        },
    )
}

// a key without built-in verification refuses uv: it needs its PIN, or one set
fn refusal(e: &impl std::fmt::Display, pin: Option<&str>) -> String {
    let text = e.to_string();
    let lower = text.to_lowercase();
    if pin.is_none() && (lower.contains("option") || lower.contains("uv") || lower.contains("pin")) {
        return format!("type the key's PIN. {SET_A_PIN}");
    }
    format!("the security key did not answer: {text}")
}

impl Authenticator for Hid {
    fn way(&self) -> &'static str {
        "securityKey"
    }

    fn available(&self) -> bool {
        !ctap_hid_fido2::get_fidokey_devices().is_empty()
    }

    fn enroll(
        &self,
        user: &[u8],
        name: &str,
        salt: &[u8; 32],
        pin: Option<&str>,
    ) -> Result<Unlocked, String> {
        let dev = device()?;
        let c = challenge()?;
        let entity = PublicKeyCredentialUserEntity::new(Some(user), Some(name), Some(name));
        let ext = [CredentialExtension::HmacSecret(Some(true))];
        let mut b = MakeCredentialArgsBuilder::new(RP_ID, &c)
            .extensions(&ext)
            .user_entity(&entity)
            .resident_key();
        if let Some(p) = pin {
            b = b.pin(p);
        }
        let made = dev.make_credential_with_args(&b.build()).map_err(|e| refusal(&e, pin))?;
        if !made.flags.user_verified_result {
            return Err("the key did not check its PIN or fingerprint: refused".into());
        }
        let id = made.credential_descriptor.id;
        // a second touch: the output for this credential
        evaluate(&dev, RP_ID, Some(&id), salt, pin)
    }

    fn unlock_at(&self, rp: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        evaluate(&device()?, rp, None, salt, pin)
    }
}
