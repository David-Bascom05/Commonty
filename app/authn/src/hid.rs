// Linux and Mac: the security key over USB HID, CTAP2 with hmac-secret
// (ctap-hid-fido2). The salt sent is PRF's, so the output is the same one
// webauthn.dll or a browser's PRF gives for this key.

use crate::{challenge, prf_salt, Authenticator, Unlocked, RP_ID};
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
    credential: Option<&[u8]>,
    salt: &[u8; 32],
    pin: Option<&str>,
) -> Result<Unlocked, String> {
    let c = challenge()?;
    let ext = [AssertionExtension::HmacSecret(Some(prf_salt(salt)))];
    let mut b = GetAssertionArgsBuilder::new(RP_ID, &c).extensions(&ext);
    if let Some(id) = credential {
        b = b.credential_id(id);
    }
    b = match pin {
        Some(p) => b.pin(p),
        None => b.without_pin_and_uv(),
    };
    let found = dev
        .get_assertion_with_args(&b.build())
        .map_err(|e| format!("the security key did not answer: {e}"))?;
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
    Ok(Unlocked {
        credential: a.credential_id,
        secret: Zeroizing::new(out),
    })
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
        b = match pin {
            Some(p) => b.pin(p),
            None => b.without_pin_and_uv(),
        };
        let made = dev
            .make_credential_with_args(&b.build())
            .map_err(|e| format!("the security key did not make a sign-in: {e}"))?;
        let id = made.credential_descriptor.id;
        // a second touch: the output for this credential
        evaluate(&dev, Some(&id), salt, pin)
    }

    fn unlock(&self, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        evaluate(&device()?, None, salt, pin)
    }
}
