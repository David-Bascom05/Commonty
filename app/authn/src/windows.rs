// Windows: webauthn.dll for security keys (cross-platform attachment) and
// passkeys (Windows Hello, a phone). Direct USB HID to a key needs admin on
// Windows, so even security keys go through the system. PRF needs the
// webauthn API version 4 or later (Windows 11).

use crate::{challenge, require_uv, Authenticator, Unlocked, RP_ID, RP_NAME};
use windows::core::{BOOL, HSTRING, PCWSTR};
use windows::Win32::Networking::WindowsWebServices::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use zeroize::Zeroizing;

const MIN_API: u32 = WEBAUTHN_API_VERSION_4;
const TIMEOUT_MS: u32 = 120_000;

pub struct WebAuthn {
    attachment: u32,
    way: &'static str,
}

impl WebAuthn {
    pub fn security_key() -> WebAuthn {
        WebAuthn {
            attachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM,
            way: "securityKey",
        }
    }

    pub fn passkey() -> WebAuthn {
        WebAuthn {
            attachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_ANY,
            way: "nativePasskey",
        }
    }
}

fn api() -> u32 {
    unsafe { WebAuthNGetApiVersionNumber() }
}

fn b64url(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in b.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, x| (n << 8) | *x as u32) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

// the client data the system hashes and the authenticator signs; nothing
// here checks the signature, only the PRF output is used
fn client_data(kind: &str, rp: &str) -> Result<Vec<u8>, String> {
    Ok(format!(
        "{{\"type\":\"{kind}\",\"challenge\":\"{}\",\"origin\":\"https://{rp}\",\"crossOrigin\":false}}",
        b64url(&challenge()?)
    )
    .into_bytes())
}

fn failed(e: windows::core::Error) -> String {
    format!("Windows did not finish the sign-in: {}", e.message())
}

impl WebAuthn {
    fn assert(&self, rp: &str, credential: Option<&[u8]>, salt: &[u8; 32]) -> Result<Unlocked, String> {
        if api() < MIN_API {
            return Err("this Windows is too old for security key sign-in (needs Windows 11)".into());
        }
        let mut cd = client_data("webauthn.get", rp)?;
        let client = WEBAUTHN_CLIENT_DATA {
            dwVersion: WEBAUTHN_CLIENT_DATA_CURRENT_VERSION,
            cbClientDataJSON: cd.len() as u32,
            pbClientDataJSON: cd.as_mut_ptr(),
            pwszHashAlgId: WEBAUTHN_HASH_ALGORITHM_SHA_256,
        };
        let mut first = *salt;
        let mut global = WEBAUTHN_HMAC_SECRET_SALT {
            cbFirst: 32,
            pbFirst: first.as_mut_ptr(),
            cbSecond: 0,
            pbSecond: std::ptr::null_mut(),
        };
        let mut values = WEBAUTHN_HMAC_SECRET_SALT_VALUES {
            pGlobalHmacSalt: &mut global,
            cCredWithHmacSecretSaltList: 0,
            pCredWithHmacSecretSaltList: std::ptr::null_mut(),
        };
        let mut id = credential.map(|c| c.to_vec()).unwrap_or_default();
        let mut allowed = WEBAUTHN_CREDENTIAL {
            dwVersion: WEBAUTHN_CREDENTIAL_CURRENT_VERSION,
            cbId: id.len() as u32,
            pbId: id.as_mut_ptr(),
            pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
        };
        let options = WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS {
            dwVersion: WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_6,
            dwTimeoutMilliseconds: TIMEOUT_MS,
            CredentialList: WEBAUTHN_CREDENTIALS {
                cCredentials: credential.is_some() as u32,
                pCredentials: if credential.is_some() {
                    &mut allowed
                } else {
                    std::ptr::null_mut()
                },
            },
            dwAuthenticatorAttachment: self.attachment,
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            // no HMAC_SECRET_VALUES_FLAG: the salt is PRF's input, hashed by the system
            pHmacSecretSaltValues: &mut values,
            ..Default::default()
        };
        let rp = HSTRING::from(rp);
        unsafe {
            let a = WebAuthNAuthenticatorGetAssertion(
                GetForegroundWindow(),
                PCWSTR(rp.as_ptr()),
                &client,
                Some(&options),
            )
            .map_err(failed)?;
            let out = (|| {
                let r = &*a;
                if r.pHmacSecret.is_null() {
                    return Err("this key or passkey does not support PRF".to_string());
                }
                let s = &*r.pHmacSecret;
                if s.cbFirst != 32 || s.pbFirst.is_null() {
                    return Err("an odd PRF output".to_string());
                }
                let mut secret = Zeroizing::new([0u8; 32]);
                secret.copy_from_slice(std::slice::from_raw_parts(s.pbFirst, 32));
                let credential =
                    std::slice::from_raw_parts(r.Credential.pbId, r.Credential.cbId as usize).to_vec();
                let data = std::slice::from_raw_parts(r.pbAuthenticatorData, r.cbAuthenticatorData as usize);
                require_uv(data, Unlocked { credential, secret })
            })();
            WebAuthNFreeAssertion(a);
            out
        }
    }
}

impl Authenticator for WebAuthn {
    fn way(&self) -> &'static str {
        self.way
    }

    fn available(&self) -> bool {
        if api() < MIN_API {
            return false;
        }
        if self.attachment == WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM {
            // a key can be plugged in when Windows asks for it
            return true;
        }
        unsafe { WebAuthNIsUserVerifyingPlatformAuthenticatorAvailable() }
            .map(|b| b.as_bool())
            .unwrap_or(false)
    }

    fn enroll(
        &self,
        user: &[u8],
        name: &str,
        salt: &[u8; 32],
        _pin: Option<&str>,
    ) -> Result<Unlocked, String> {
        // Windows asks for a security key's PIN itself
        if api() < MIN_API {
            return Err("this Windows is too old for security key sign-in (needs Windows 11)".into());
        }
        let rp_id = HSTRING::from(RP_ID);
        let rp_name = HSTRING::from(RP_NAME);
        let rp = WEBAUTHN_RP_ENTITY_INFORMATION {
            dwVersion: WEBAUTHN_RP_ENTITY_INFORMATION_CURRENT_VERSION,
            pwszId: PCWSTR(rp_id.as_ptr()),
            pwszName: PCWSTR(rp_name.as_ptr()),
            pwszIcon: PCWSTR::null(),
        };
        let mut id = user.to_vec();
        let uname = HSTRING::from(name);
        let person = WEBAUTHN_USER_ENTITY_INFORMATION {
            dwVersion: WEBAUTHN_USER_ENTITY_INFORMATION_CURRENT_VERSION,
            cbId: id.len() as u32,
            pbId: id.as_mut_ptr(),
            pwszName: PCWSTR(uname.as_ptr()),
            pwszIcon: PCWSTR::null(),
            pwszDisplayName: PCWSTR(uname.as_ptr()),
        };
        let mut param = WEBAUTHN_COSE_CREDENTIAL_PARAMETER {
            dwVersion: WEBAUTHN_COSE_CREDENTIAL_PARAMETER_CURRENT_VERSION,
            pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
            lAlg: WEBAUTHN_COSE_ALGORITHM_ECDSA_P256_WITH_SHA256,
        };
        let params = WEBAUTHN_COSE_CREDENTIAL_PARAMETERS {
            cCredentialParameters: 1,
            pCredentialParameters: &mut param,
        };
        let mut cd = client_data("webauthn.create", RP_ID)?;
        let client = WEBAUTHN_CLIENT_DATA {
            dwVersion: WEBAUTHN_CLIENT_DATA_CURRENT_VERSION,
            cbClientDataJSON: cd.len() as u32,
            pbClientDataJSON: cd.as_mut_ptr(),
            pwszHashAlgId: WEBAUTHN_HASH_ALGORITHM_SHA_256,
        };
        let options = WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS {
            dwVersion: WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS_VERSION_6,
            dwTimeoutMilliseconds: TIMEOUT_MS,
            dwAuthenticatorAttachment: self.attachment,
            bRequireResidentKey: BOOL(1),
            bPreferResidentKey: BOOL(1),
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            dwAttestationConveyancePreference: WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,
            bEnablePrf: BOOL(1),
            ..Default::default()
        };
        let credential = unsafe {
            let made = WebAuthNAuthenticatorMakeCredential(
                GetForegroundWindow(),
                &rp,
                &person,
                &params,
                &client,
                Some(&options),
            )
            .map_err(failed)?;
            let r = &*made;
            let prf = r.bPrfEnabled.as_bool();
            let id = std::slice::from_raw_parts(r.pbCredentialId, r.cbCredentialId as usize).to_vec();
            WebAuthNFreeCredentialAttestation(Some(made));
            if !prf {
                return Err("this key or passkey does not support PRF: it cannot unlock an account".into());
            }
            id
        };
        self.assert(RP_ID, Some(&credential), salt)
    }

    fn unlock_at(&self, rp: &str, salt: &[u8; 32], _pin: Option<&str>) -> Result<Unlocked, String> {
        self.assert(rp, None, salt)
    }
}
