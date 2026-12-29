//! Linux: each secret sealed by the TPM, under a primary key the TPM makes
//! again each time from its own seed. The sealed blob is useless off this
//! TPM, and opening it takes the device PIN, whose wrong guesses the TPM
//! counts and locks out (dictionary-attack protection)
use crate::{check_name, long, read_if_there, write_private, Error, KeyStore, Result, Secret};
use std::path::PathBuf;
use std::str::FromStr;
use tss_esapi::attributes::ObjectAttributesBuilder;
use tss_esapi::constants::response_code::Tss2ResponseCodeKind;
use tss_esapi::handles::{KeyHandle, ObjectHandle};
use tss_esapi::interface_types::algorithm::{HashingAlgorithm, PublicAlgorithm};
use tss_esapi::interface_types::ecc::EccCurve;
use tss_esapi::interface_types::resource_handles::Hierarchy;
use tss_esapi::interface_types::session_handles::AuthSession;
use tss_esapi::structures::{
    Auth, Digest, EccPoint, KeyedHashScheme, Private, Public, PublicBuilder,
    PublicEccParametersBuilder, PublicKeyedHashParameters, SensitiveData,
    SymmetricDefinitionObject,
};
use tss_esapi::tcti_ldr::{DeviceConfig, TctiNameConf};
use tss_esapi::traits::{Marshall, UnMarshall};
use tss_esapi::Context;
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"CKT1";
const DEVICE: &str = "/dev/tpmrm0";

pub struct TpmStore {
    dir: PathBuf,
    tcti: TctiNameConf,
}

fn failed(e: tss_esapi::Error) -> Error {
    Error::Failed(format!("TPM: {e}"))
}

fn is_auth_failure(e: &tss_esapi::Error) -> bool {
    matches!(
        e,
        tss_esapi::Error::Tss2Error(rc) if matches!(
            rc.kind(),
            Some(Tss2ResponseCodeKind::AuthFail | Tss2ResponseCodeKind::BadAuth)
        )
    )
}

fn is_other_seed(e: &tss_esapi::Error) -> bool {
    matches!(
        e,
        tss_esapi::Error::Tss2Error(rc) if matches!(rc.kind(), Some(Tss2ResponseCodeKind::Integrity))
    )
}

fn primary_template() -> tss_esapi::Result<Public> {
    let attributes = ObjectAttributesBuilder::new()
        .with_fixed_tpm(true)
        .with_fixed_parent(true)
        .with_sensitive_data_origin(true)
        .with_user_with_auth(true)
        .with_decrypt(true)
        .with_restricted(true)
        .build()?;
    PublicBuilder::new()
        .with_public_algorithm(PublicAlgorithm::Ecc)
        .with_name_hashing_algorithm(HashingAlgorithm::Sha256)
        .with_object_attributes(attributes)
        .with_ecc_parameters(
            PublicEccParametersBuilder::new_restricted_decryption_key(
                SymmetricDefinitionObject::AES_128_CFB,
                EccCurve::NistP256,
            )
            .build()?,
        )
        .with_ecc_unique_identifier(EccPoint::default())
        .build()
}

fn sealed_template() -> tss_esapi::Result<Public> {
    // data the TPM keeps sealed: no sign, no decrypt, not duplicable
    let attributes = ObjectAttributesBuilder::new()
        .with_fixed_tpm(true)
        .with_fixed_parent(true)
        .with_user_with_auth(true)
        .build()?;
    PublicBuilder::new()
        .with_public_algorithm(PublicAlgorithm::KeyedHash)
        .with_name_hashing_algorithm(HashingAlgorithm::Sha256)
        .with_object_attributes(attributes)
        .with_keyed_hash_parameters(PublicKeyedHashParameters::new(KeyedHashScheme::Null))
        .with_keyed_hash_unique_identifier(Digest::default())
        .build()
}

fn pin_auth(pin: Option<&str>) -> Result<Auth> {
    let pin = pin.filter(|p| !p.is_empty()).ok_or(Error::NeedsPin)?;
    // the TPM takes at most a digest's worth: longer PINs are hashed first
    let bytes = pin.as_bytes();
    let auth = if bytes.len() <= 32 {
        Auth::try_from(bytes.to_vec())
    } else {
        let mut h = Zeroizing::new([0u8; 32]);
        argon2::Argon2::default()
            .hash_password_into(bytes, b"commonty tpm pin", h.as_mut())
            .map_err(|e| Error::Failed(format!("{e}")))?;
        Auth::try_from(h.to_vec())
    };
    auth.map_err(failed)
}

fn frame(public: &[u8], private: &[u8]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for part in [public, private] {
        out.extend_from_slice(&(part.len() as u32).to_le_bytes());
        out.extend_from_slice(part);
    }
    out
}

fn take(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let body = b.get(4..4usize.checked_add(n)?)?;
    Some((body, &b[4 + n..]))
}

fn unframe(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let (public, rest) = take(rest)?;
    let (private, rest) = take(rest)?;
    rest.is_empty().then_some((public, private))
}

impl TpmStore {
    /// The TPM named by TCTI (or TPM2TOOLS_TCTI), else the kernel's resource
    /// manager; None when there is no TPM this user can use
    pub fn open(dir: PathBuf) -> Option<TpmStore> {
        let tcti = TctiNameConf::from_environment_variable().ok().or_else(|| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(DEVICE)
                .ok()?;
            Some(TctiNameConf::Device(DeviceConfig::from_str(DEVICE).ok()?))
        })?;
        let store = TpmStore { dir, tcti };
        // a TPM that answers and can make the primary key
        store
            .with_primary(|_, _| Ok(()))
            .ok()
            .map(|()| store)
    }

    pub fn with_tcti(dir: PathBuf, tcti: &str) -> Result<TpmStore> {
        let tcti = TctiNameConf::from_str(tcti).map_err(failed)?;
        Ok(TpmStore { dir, tcti })
    }

    fn with_primary<T>(&self, f: impl FnOnce(&mut Context, KeyHandle) -> Result<T>) -> Result<T> {
        let mut ctx = Context::new(self.tcti.clone()).map_err(failed)?;
        let primary = ctx
            .execute_with_nullauth_session(|c| {
                c.create_primary(Hierarchy::Owner, primary_template()?, None, None, None, None)
            })
            .map_err(failed)?
            .key_handle;
        let out = f(&mut ctx, primary);
        let _ = ctx.flush_context(ObjectHandle::from(primary));
        out
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.tpm"))
    }

    // at most long::MOST bytes, sealed by the TPM under the PIN
    fn seal(&self, secret: &[u8], auth: Auth) -> Result<Vec<u8>> {
        let data = SensitiveData::try_from(secret.to_vec()).map_err(failed)?;
        let made = self.with_primary(|ctx, primary| {
            ctx.execute_with_nullauth_session(|c| {
                c.create(primary, sealed_template()?, Some(auth), Some(data), None, None)
            })
            .map_err(failed)
        })?;
        let public = made.out_public.marshall().map_err(failed)?;
        Ok(frame(&public, made.out_private.value()))
    }

    fn unseal(&self, name: &str, bytes: &[u8], pin: Option<&str>) -> Result<Secret> {
        let (public, private) =
            unframe(bytes).ok_or_else(|| Error::Failed(format!("{name}: not a TPM key file")))?;
        let public = Public::unmarshall(public).map_err(failed)?;
        let private = Private::try_from(private.to_vec()).map_err(failed)?;
        let auth = pin_auth(pin)?;
        self.with_primary(|ctx, primary| {
            // a blob made under another seed (the TPM cleared since) does
            // not load: the key is gone, not refused
            let sealed = ctx
                .execute_with_nullauth_session(|c| c.load(primary, private, public))
                .map_err(|e| if is_other_seed(&e) { Error::Gone } else { failed(e) })?;
            let opened = ctx
                .tr_set_auth(sealed.into(), auth)
                .and_then(|()| {
                    ctx.execute_with_session(Some(AuthSession::Password), |c| {
                        c.unseal(sealed.into())
                    })
                });
            let _ = ctx.flush_context(ObjectHandle::from(sealed));
            match opened {
                Ok(data) => Ok(Zeroizing::new(data.value().to_vec())),
                Err(e) if is_auth_failure(&e) => Err(Error::Refused),
                Err(e) => Err(failed(e)),
            }
        })
    }
}

impl KeyStore for TpmStore {
    fn id(&self) -> &'static str {
        "tpm"
    }

    fn kind(&self) -> &'static str {
        "the TPM"
    }

    fn needs_pin(&self) -> bool {
        true
    }

    fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        let auth = pin_auth(pin)?;
        write_private(&self.path(name), &long::seal(name, secret, |s| self.seal(s, auth))?)
    }

    fn get(&self, name: &str, pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(bytes) = read_if_there(&self.path(name))? else {
            return Ok(None);
        };
        long::open(name, &bytes, |b| self.unseal(name, b, pin)).map(Some)
    }

    fn delete_key(&self, name: &str) -> Result<()> {
        check_name(name)?;
        crate::remove_private(&self.path(name))
    }

    fn tidy(&self) -> Result<()> {
        crate::tidy_private(&self.dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run against a software TPM only (COMMONTY_TEST_TCTI, e.g.
    // swtpm:host=127.0.0.1,port=2321): wrong PINs count towards the real
    // TPM's lockout, which guards its other keys too
    fn store(dir: &tempfile::TempDir) -> Option<TpmStore> {
        let tcti = std::env::var("COMMONTY_TEST_TCTI").ok()?;
        Some(TpmStore::with_tcti(dir.path().join("keys"), &tcti).unwrap())
    }

    #[test]
    fn frames_round_trip_and_refuse_damage() {
        let f = frame(b"pub", b"private");
        assert_eq!(unframe(&f), Some((&b"pub"[..], &b"private"[..])));
        assert_eq!(unframe(&f[..f.len() - 1]), None);
        let mut longer = f.clone();
        longer.push(0);
        assert_eq!(unframe(&longer), None);
        assert_eq!(unframe(b"CKT0"), None);
    }

    #[test]
    fn sealed_by_the_tpm_and_opened_with_the_pin_only() {
        let dir = tempfile::tempdir().unwrap();
        let Some(s) = store(&dir) else {
            eprintln!("no COMMONTY_TEST_TCTI: the software TPM test is run by nix's app check");
            return;
        };
        assert_eq!(s.get("device-key", Some("1234")).unwrap(), None);
        s.put("device-key", &[7u8; 32], Some("1234")).unwrap();
        assert_eq!(s.get("device-key", Some("1234")).unwrap().unwrap().as_slice(), &[7u8; 32]);
        assert_eq!(s.get("device-key", Some("9999")).unwrap_err(), Error::Refused);
        assert_eq!(s.get("device-key", None).unwrap_err(), Error::NeedsPin);
        let long = "a long passphrase that is well over thirty-two bytes";
        s.put("other", b"x", Some(long)).unwrap();
        assert_eq!(s.get("other", Some(long)).unwrap().unwrap().as_slice(), b"x");
        // longer than the TPM seals: Passwords' keys are some 1,500 bytes
        for n in [128, 129, 1500] {
            s.put("passwords", &vec![9u8; n], Some("1234")).unwrap();
            assert_eq!(s.get("passwords", Some("1234")).unwrap().unwrap().as_slice(), vec![9u8; n], "{n} bytes");
        }
        assert_eq!(s.get("passwords", Some("9999")).unwrap_err(), Error::Refused);
        let file = std::fs::read(dir.path().join("keys/device-key.tpm")).unwrap();
        assert!(!file.windows(32).any(|w| w == [7u8; 32]));
    }
}
