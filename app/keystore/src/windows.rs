//! Windows: each secret encrypted to an RSA key the TPM holds (CNG's
//! Microsoft Platform Crypto Provider), the key never leaving it. Where that
//! provider is missing or refuses, DPAPI, which ties a secret to the user's
//! Windows login
use crate::{check_name, random, read_if_there, write_private, Error, KeyStore, Result, Secret};
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, NCryptCreatePersistedKey, NCryptDecrypt, NCryptEncrypt,
    NCryptFinalizeKey, NCryptFreeObject, NCryptOpenKey, NCryptOpenStorageProvider,
    NCryptSetProperty, BCRYPT_OAEP_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_SHA256_ALGORITHM,
    CERT_KEY_SPEC, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB, MS_PLATFORM_CRYPTO_PROVIDER,
    NCRYPT_FLAGS, NCRYPT_HANDLE, NCRYPT_KEY_HANDLE, NCRYPT_LENGTH_PROPERTY, NCRYPT_PAD_OAEP_FLAG,
    NCRYPT_PROV_HANDLE,
};
use zeroize::Zeroizing;

const KEY_NAME: PCWSTR = w!("Commonty app device key");

fn failed(what: &str, e: windows::core::Error) -> Error {
    Error::Failed(format!("{what}: {e}"))
}

/// A key handle freed when dropped
struct Key(NCRYPT_KEY_HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = NCryptFreeObject(NCRYPT_HANDLE(self.0 .0));
        }
    }
}

fn platform_key() -> Result<Key> {
    unsafe {
        let mut provider = NCRYPT_PROV_HANDLE::default();
        NCryptOpenStorageProvider(&mut provider, MS_PLATFORM_CRYPTO_PROVIDER, 0)
            .map_err(|e| failed("the TPM's key provider", e))?;
        let mut key = NCRYPT_KEY_HANDLE::default();
        let opened = NCryptOpenKey(provider, &mut key, KEY_NAME, CERT_KEY_SPEC(0), NCRYPT_FLAGS(0));
        let made = match opened {
            Ok(()) => Ok(()),
            Err(_) => NCryptCreatePersistedKey(
                provider,
                &mut key,
                BCRYPT_RSA_ALGORITHM,
                KEY_NAME,
                CERT_KEY_SPEC(0),
                NCRYPT_FLAGS(0),
            )
            .and_then(|()| {
                NCryptSetProperty(
                    NCRYPT_HANDLE(key.0),
                    NCRYPT_LENGTH_PROPERTY,
                    &2048u32.to_le_bytes(),
                    NCRYPT_FLAGS(0),
                )
            })
            .and_then(|()| NCryptFinalizeKey(key, NCRYPT_FLAGS(0))),
        };
        let _ = NCryptFreeObject(NCRYPT_HANDLE(provider.0));
        made.map_err(|e| failed("making the TPM key", e))?;
        Ok(Key(key))
    }
}

fn oaep() -> BCRYPT_OAEP_PADDING_INFO {
    BCRYPT_OAEP_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
        pbLabel: std::ptr::null_mut(),
        cbLabel: 0,
    }
}

fn rsa(key: &Key, input: &[u8], encrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
    let padding = oaep();
    let info = Some(&padding as *const _ as *const core::ffi::c_void);
    let call = |out: Option<&mut [u8]>, size: &mut u32| unsafe {
        if encrypt {
            NCryptEncrypt(key.0, Some(input), info, out, size, NCRYPT_PAD_OAEP_FLAG)
        } else {
            NCryptDecrypt(key.0, Some(input), info, out, size, NCRYPT_PAD_OAEP_FLAG)
        }
    };
    let mut size = 0u32;
    call(None, &mut size).map_err(|e| failed("the TPM", e))?;
    let mut out = Zeroizing::new(vec![0u8; size as usize]);
    call(Some(&mut out), &mut size).map_err(|e| failed("the TPM", e))?;
    out.truncate(size as usize);
    Ok(out)
}

pub struct PlatformStore {
    dir: PathBuf,
}

impl PlatformStore {
    /// None where the TPM's provider is missing, or will not encrypt and
    /// decrypt
    pub fn open(dir: PathBuf) -> Option<PlatformStore> {
        let key = platform_key().ok()?;
        let probe: [u8; 32] = random().ok()?;
        let sealed = rsa(&key, &probe, true).ok()?;
        (rsa(&key, &sealed, false).ok()?.as_slice() == probe).then_some(PlatformStore { dir })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.pcp"))
    }
}

impl KeyStore for PlatformStore {
    fn id(&self) -> &'static str {
        "platform"
    }
    fn kind(&self) -> &'static str {
        "the TPM"
    }
    fn presence(&self, reason: &str) -> Result<()> {
        crate::hello::presence(reason)
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        let sealed = crate::long::seal(name, secret, |s| Ok(rsa(&platform_key()?, s, true)?.to_vec()))?;
        write_private(&self.path(name), &sealed)
    }
    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(sealed) = read_if_there(&self.path(name))? else {
            return Ok(None);
        };
        crate::long::open(name, &sealed, |b| rsa(&platform_key()?, b, false).map_err(|_| Error::Refused)).map(Some)
    }
}

pub struct DpapiStore {
    dir: PathBuf,
}

impl DpapiStore {
    pub fn new(dir: PathBuf) -> DpapiStore {
        DpapiStore { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.dpapi"))
    }
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    }
}

/// DPAPI's output, copied out and its buffer freed
unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
    let bytes = Zeroizing::new(
        std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec(),
    );
    LocalFree(Some(HLOCAL(out.pbData as *mut core::ffi::c_void)));
    bytes
}

impl KeyStore for DpapiStore {
    fn id(&self) -> &'static str {
        "dpapi"
    }
    fn kind(&self) -> &'static str {
        "the Windows login (DPAPI)"
    }
    fn presence(&self, reason: &str) -> Result<()> {
        crate::hello::presence(reason)
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        let entropy = blob(name.as_bytes());
        let mut out = CRYPT_INTEGER_BLOB::default();
        let sealed = unsafe {
            CryptProtectData(
                &blob(secret),
                PCWSTR::null(),
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
            .map_err(|e| failed("DPAPI", e))?;
            take(out)
        };
        write_private(&self.path(name), &sealed)
    }
    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        let Some(sealed) = read_if_there(&self.path(name))? else {
            return Ok(None);
        };
        let entropy = blob(name.as_bytes());
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &blob(&sealed),
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
            .map_err(|_| Error::Refused)?;
            Ok(Some(take(out)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // runs on GitHub's Windows runners (.github/workflows/app.yml)
    #[test]
    fn dpapi_round_trips_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let s = DpapiStore::new(dir.path().join("keys"));
        s.put("device-key", &[5u8; 32], None).unwrap();
        assert_eq!(s.get("device-key", None).unwrap().unwrap().as_slice(), &[5u8; 32]);
        std::fs::copy(dir.path().join("keys/device-key.dpapi"), dir.path().join("keys/other.dpapi")).unwrap();
        assert_eq!(s.get("other", None).unwrap_err(), Error::Refused);
    }

    #[test]
    fn the_tpm_store_round_trips_where_there_is_one() {
        let dir = tempfile::tempdir().unwrap();
        let Some(s) = PlatformStore::open(dir.path().join("keys")) else {
            eprintln!("no TPM key provider here");
            return;
        };
        s.put("device-key", &[6u8; 32], None).unwrap();
        assert_eq!(s.get("device-key", None).unwrap().unwrap().as_slice(), &[6u8; 32]);
        s.put("passwords", &[9u8; 1500], None).unwrap();
        assert_eq!(s.get("passwords", None).unwrap().unwrap().as_slice(), &[9u8; 1500]);
    }
}
