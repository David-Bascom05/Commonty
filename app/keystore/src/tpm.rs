//! Linux: each secret sealed by the TPM, under a primary key the TPM makes
//! again each time from its own seed. The sealed blob is useless off this
//! TPM, and opening it takes the device PIN, whose wrong guesses the TPM
//! counts and locks out (dictionary-attack protection)
use crate::{check_name, long, read_if_there, write_private, Error, KeyStore, Result, Secret};
use std::path::PathBuf;
use std::str::FromStr;
use tss_esapi::attributes::{ObjectAttributesBuilder, SessionAttributesBuilder};
use tss_esapi::constants::response_code::Tss2ResponseCodeKind;
use tss_esapi::constants::SessionType;
use tss_esapi::handles::{KeyHandle, ObjectHandle};
use tss_esapi::interface_types::algorithm::{HashingAlgorithm, PublicAlgorithm};
use tss_esapi::interface_types::ecc::EccCurve;
use tss_esapi::interface_types::resource_handles::Hierarchy;
use tss_esapi::interface_types::session_handles::{AuthSession, PolicySession};
use tss_esapi::structures::{
    Auth, Digest, EccPoint, KeyedHashScheme, PcrSelectionList, PcrSlot, Private, Public,
    PublicBuilder, PublicEccParametersBuilder, PublicKeyedHashParameters, SensitiveData,
    SymmetricDefinition, SymmetricDefinitionObject,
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

// opened with the PIN, or by `policy` alone
fn sealed_template(policy: Option<Digest>) -> tss_esapi::Result<Public> {
    // data the TPM keeps sealed: no sign, no decrypt, not duplicable
    let attributes = ObjectAttributesBuilder::new()
        .with_fixed_tpm(true)
        .with_fixed_parent(true)
        .with_user_with_auth(policy.is_none())
        .build()?;
    PublicBuilder::new()
        .with_public_algorithm(PublicAlgorithm::KeyedHash)
        .with_name_hashing_algorithm(HashingAlgorithm::Sha256)
        .with_object_attributes(attributes)
        .with_keyed_hash_parameters(PublicKeyedHashParameters::new(KeyedHashScheme::Null))
        .with_keyed_hash_unique_identifier(Digest::default())
        .with_auth_policy(policy.unwrap_or_default())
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
                c.create(primary, sealed_template(None)?, Some(auth), Some(data), None, None)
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

/// Keys sealed without a PIN, to this TPM and to the state of secure boot as
/// it is now (PCR 7): they open while the computer runs a system started the
/// same way, with nobody there
pub struct AloneInTpm(TpmStore);

const ALONE: &[u8; 4] = b"CKA1";

fn secure_boot() -> tss_esapi::Result<PcrSelectionList> {
    PcrSelectionList::builder().with_selection(HashingAlgorithm::Sha256, &[PcrSlot::Slot7]).build()
}

impl AloneInTpm {
    pub fn open(dir: PathBuf) -> Option<AloneInTpm> {
        TpmStore::open(dir).map(AloneInTpm)
    }

    #[cfg(test)]
    fn with_tcti(dir: PathBuf, tcti: &str) -> Result<AloneInTpm> {
        TpmStore::with_tcti(dir, tcti).map(AloneInTpm)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.dir.join(format!("{name}.alone"))
    }

    // a session whose traffic with the TPM is encrypted to its primary key:
    // the key does not cross the board in the clear
    fn session(ctx: &mut Context, primary: KeyHandle, kind: SessionType) -> tss_esapi::Result<AuthSession> {
        let s = ctx
            .execute_without_session(|c| c.start_auth_session(Some(primary), None, None, kind, SymmetricDefinition::AES_128_CFB, HashingAlgorithm::Sha256))?
            .ok_or(tss_esapi::Error::WrapperError(tss_esapi::WrapperErrorKind::WrongValueFromTpm))?;
        let (attributes, mask) = SessionAttributesBuilder::new().with_continue_session(true).with_decrypt(true).with_encrypt(true).build();
        ctx.tr_sess_set_attributes(s, attributes, mask)?;
        Ok(s)
    }

    fn end(ctx: &mut Context, s: AuthSession) {
        let _ = ctx.flush_context(tss_esapi::handles::SessionHandle::from(s).into());
    }

    // what the TPM asks for: secure boot's state as it is this moment
    fn policy(ctx: &mut Context) -> tss_esapi::Result<Digest> {
        let s = ctx
            .execute_without_session(|c| c.start_auth_session(None, None, None, SessionType::Trial, SymmetricDefinition::AES_128_CFB, HashingAlgorithm::Sha256))?
            .ok_or(tss_esapi::Error::WrapperError(tss_esapi::WrapperErrorKind::WrongValueFromTpm))?;
        let out = PolicySession::try_from(s).and_then(|p| {
            ctx.policy_pcr(p, Digest::default(), secure_boot()?)?;
            ctx.policy_get_digest(p)
        });
        Self::end(ctx, s);
        out
    }
}

impl crate::Alone for AloneInTpm {
    fn put(&self, name: &str, secret: &[u8]) -> Result<()> {
        check_name(name)?;
        if secret.is_empty() || secret.len() > crate::LONGEST {
            return Err(Error::Failed(format!("{name}: not a key's length")));
        }
        let data = SensitiveData::try_from(secret.to_vec()).map_err(failed)?;
        let made = self.0.with_primary(|ctx, primary| {
            let policy = Self::policy(ctx).map_err(failed)?;
            let s = Self::session(ctx, primary, SessionType::Hmac).map_err(failed)?;
            let made = ctx.execute_with_session(Some(s), |c| c.create(primary, sealed_template(Some(policy))?, None, Some(data), None, None));
            Self::end(ctx, s);
            made.map_err(failed)
        })?;
        let mut bytes = frame(&made.out_public.marshall().map_err(failed)?, made.out_private.value());
        bytes[..MAGIC.len()].copy_from_slice(ALONE);
        write_private(&self.path(name), &bytes)
    }

    fn get(&self, name: &str) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(mut bytes) = read_if_there(&self.path(name))? else {
            return Ok(None);
        };
        // one this cannot read opens nowhere: a new key is made
        if !bytes.starts_with(ALONE) {
            return Err(Error::Gone);
        }
        bytes[..MAGIC.len()].copy_from_slice(MAGIC);
        let (public, private) = unframe(&bytes).ok_or(Error::Gone)?;
        let public = Public::unmarshall(public).map_err(|_| Error::Gone)?;
        let private = Private::try_from(private.to_vec()).map_err(|_| Error::Gone)?;
        self.0.with_primary(|ctx, primary| {
            let sealed = ctx
                .execute_with_nullauth_session(|c| c.load(primary, private, public))
                .map_err(|e| if is_other_seed(&e) { Error::Gone } else { failed(e) })?;
            let opened = Self::session(ctx, primary, SessionType::Policy).and_then(|s| {
                let out = PolicySession::try_from(s)
                    .and_then(|p| ctx.policy_pcr(p, Digest::default(), secure_boot()?))
                    .and_then(|()| ctx.execute_with_session(Some(s), |c| c.unseal(sealed.into())));
                Self::end(ctx, s);
                out
            });
            let _ = ctx.flush_context(ObjectHandle::from(sealed));
            match opened {
                Ok(data) => Ok(Some(Zeroizing::new(data.value().to_vec()))),
                // secure boot is not as it was when the key was sealed
                Err(tss_esapi::Error::Tss2Error(rc)) if rc.kind() == Some(Tss2ResponseCodeKind::PolicyFail) => Err(Error::Gone),
                Err(e) => Err(failed(e)),
            }
        })
    }

    fn forget(&self, name: &str) -> Result<()> {
        check_name(name)?;
        crate::alone::delete(&self.path(name))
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

    // a software TPM of this test's own: what is sealed here is not moved by
    // another test's, and its state may be changed
    struct Swtpm(std::process::Child, #[allow(dead_code)] tempfile::TempDir, String);

    impl Drop for Swtpm {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn swtpm() -> Option<Swtpm> {
        std::env::var("COMMONTY_TEST_TCTI").ok()?;
        let dir = tempfile::tempdir().unwrap();
        // the library takes the control port to be the next one
        for _ in 0..50 {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            drop(l);
            let mut child = std::process::Command::new("swtpm")
                .args(["socket", "--tpm2", "--flags", "not-need-init,startup-clear", "--tpmstate"])
                .arg(format!("dir={}", dir.path().display()))
                .args(["--server", &format!("type=tcp,port={port}"), "--ctrl", &format!("type=tcp,port={}", port + 1)])
                .spawn()
                .unwrap();
            for _ in 0..100 {
                if child.try_wait().unwrap().is_some() {
                    break;
                }
                if std::net::TcpStream::connect(("127.0.0.1", port + 1)).is_ok() {
                    return Some(Swtpm(child, dir, format!("swtpm:host=127.0.0.1,port={port}")));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        panic!("no software TPM started");
    }

    #[test]
    fn a_key_kept_alone_opens_on_this_tpm_and_while_secure_boot_is_as_it_was() {
        use crate::Alone;
        let (Some(this), Some(other)) = (swtpm(), swtpm()) else {
            eprintln!("no COMMONTY_TEST_TCTI: the software TPM test is run by nix's app check");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let on = |t: &Swtpm| AloneInTpm::with_tcti(dir.path().to_path_buf(), &t.2).unwrap();
        let s = on(&this);
        assert_eq!(s.get("network-key").unwrap(), None);
        s.put("network-key", &[7u8; 32]).unwrap();
        // with nobody there, as often as it is asked
        for _ in 0..5 {
            assert_eq!(s.get("network-key").unwrap().unwrap().as_slice(), &[7u8; 32]);
        }
        let file = dir.path().join("network-key.alone");
        let kept = std::fs::read(&file).unwrap();
        assert!(!kept.windows(32).any(|w| w == [7u8; 32]));
        // the same file beside another computer's TPM
        assert_eq!(on(&other).get("network-key").unwrap_err(), Error::Gone);
        // damaged, or not such a file
        for bad in [&kept[..kept.len() - 1], b"", b"CKT1"] {
            std::fs::write(&file, bad).unwrap();
            assert_eq!(s.get("network-key").unwrap_err(), Error::Gone);
        }
        std::fs::write(&file, &kept).unwrap();
        // the PIN's way in does not open it, whatever PIN is said
        let pin = TpmStore::with_tcti(dir.path().to_path_buf(), &this.2).unwrap();
        let mut renamed = kept.clone();
        renamed[..4].copy_from_slice(MAGIC);
        assert!(pin.unseal("network-key", &renamed, Some("1234")).is_err());
        // started with secure boot off, or with other keys
        let mut ctx = Context::new(TctiNameConf::from_str(&this.2).unwrap()).unwrap();
        let mut v = tss_esapi::structures::DigestValues::new();
        v.set(HashingAlgorithm::Sha256, Digest::try_from(vec![1u8; 32]).unwrap());
        ctx.execute_with_nullauth_session(|c| c.pcr_extend(tss_esapi::handles::PcrHandle::Pcr7, v)).unwrap();
        drop(ctx);
        assert_eq!(s.get("network-key").unwrap_err(), Error::Gone);
        // a new one is made, and opens
        s.put("network-key", &[8u8; 32]).unwrap();
        assert_eq!(s.get("network-key").unwrap().unwrap().as_slice(), &[8u8; 32]);
        s.forget("network-key").unwrap();
        s.forget("network-key").unwrap();
        assert_eq!(s.get("network-key").unwrap(), None);
        assert!(s.put("network-key", &[0u8; crate::LONGEST + 1]).is_err() && s.put("../x", &[1]).is_err());
    }
}
