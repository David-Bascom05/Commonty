//! The device's Bitwarden keys (passwords.md, Keys and unlock): made here
//! when Passwords is first opened on the device, kept only in the device's
//! key store behind the PIN step, never in storage and never sent anywhere
//! but to this device's own Bitwarden apps. Disposable: a device that lost
//! them makes new ones and its apps sign in again

use crate::crypto::{random, Error, RsaKey, SymKey};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use zeroize::Zeroizing;

/// What a key file starts with, and its version
const MAGIC: &[u8; 8] = b"cpwkeys1";

pub struct DeviceKeys {
    /// the Bitwarden user id the apps see (a UUID made with the keys)
    pub user: String,
    /// handed to the apps by the key connector; opens the user key
    pub master: Zeroizing<[u8; 32]>,
    /// everything the apps hold is under it
    pub user_key: SymKey,
    pub rsa: RsaKey,
    /// signs access tokens
    pub token: Zeroizing<[u8; 32]>,
    /// the security stamp the apps compare at each sync: new keys, new stamp
    pub stamp: String,
}

/// A random UUID (v4) in its usual text form
pub fn uuid() -> String {
    let mut b = random::<16>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

impl DeviceKeys {
    pub fn new() -> Result<DeviceKeys, Error> {
        Ok(DeviceKeys {
            user: uuid(),
            master: Zeroizing::new(random()),
            user_key: SymKey::new(),
            rsa: RsaKey::new()?,
            token: Zeroizing::new(random()),
            stamp: uuid(),
        })
    }

    /// The bytes the key store keeps
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut v = Zeroizing::new(Vec::new());
        v.extend_from_slice(MAGIC);
        for part in [self.user.as_bytes(), self.master.as_slice(), &self.user_key.to_bytes(), &self.rsa.to_pkcs8(), self.token.as_slice(), self.stamp.as_bytes()] {
            v.extend_from_slice(&(part.len() as u32).to_be_bytes());
            v.extend_from_slice(part);
        }
        v
    }

    pub fn from_bytes(b: &[u8]) -> Result<DeviceKeys, Error> {
        let mut rest = b.strip_prefix(MAGIC.as_slice()).ok_or(Error::Key("not a Passwords key file"))?;
        let mut parts = Vec::new();
        for _ in 0..6 {
            if rest.len() < 4 {
                return Err(Error::Key("a short key file"));
            }
            let n = u32::from_be_bytes(rest[..4].try_into().expect("4")) as usize;
            let part = rest.get(4..4 + n).ok_or(Error::Key("a short key file"))?;
            parts.push(part);
            rest = &rest[4 + n..];
        }
        if !rest.is_empty() {
            return Err(Error::Key("a long key file"));
        }
        let text = |p: &[u8]| String::from_utf8(p.to_vec()).map_err(|_| Error::Key("a key file's text"));
        let arr = |p: &[u8]| -> Result<Zeroizing<[u8; 32]>, Error> { Ok(Zeroizing::new(p.try_into().map_err(|_| Error::Key("a 32-byte key"))?)) };
        Ok(DeviceKeys {
            user: text(parts[0])?,
            master: arr(parts[1])?,
            user_key: SymKey::from_bytes(parts[2])?,
            rsa: RsaKey::from_pkcs8(parts[3])?,
            token: arr(parts[4])?,
            stamp: text(parts[5])?,
        })
    }

    /// The user key sealed under the stretched master key: the token
    /// answer's `Key`
    pub fn sealed_user_key(&self) -> String {
        SymKey::stretch(&self.master).encrypt_key(&self.user_key)
    }

    /// The private key sealed under the user key: `PrivateKey`
    pub fn sealed_private_key(&self) -> String {
        self.user_key.encrypt(&self.rsa.to_pkcs8()).to_string()
    }

    pub fn public_key(&self) -> String {
        B64.encode(self.rsa.public_spki())
    }

    /// The master key as the key connector hands it over
    pub fn master_b64(&self) -> String {
        B64.encode(self.master.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_and_open() {
        let k = DeviceKeys::new().unwrap();
        let back = DeviceKeys::from_bytes(&k.to_bytes()).unwrap();
        assert_eq!((back.user.as_str(), back.stamp.as_str()), (k.user.as_str(), k.stamp.as_str()));
        assert_eq!(back.user_key, k.user_key);
        assert_eq!(back.public_key(), k.public_key());
        // what the apps do with the token answer: the master key from the key
        // connector opens the user key, which opens the private key
        let master: [u8; 32] = B64.decode(k.master_b64()).unwrap().try_into().unwrap();
        let user = SymKey::stretch(&master).decrypt_key(&k.sealed_user_key()).unwrap();
        assert_eq!(user, k.user_key);
        let pkcs8 = user.decrypt_str(&k.sealed_private_key()).unwrap();
        assert_eq!(RsaKey::from_pkcs8(&pkcs8).unwrap().public_spki(), k.rsa.public_spki());
        let b = k.to_bytes();
        assert!(DeviceKeys::from_bytes(&b[..b.len() - 1]).is_err());
        assert!(DeviceKeys::from_bytes(b"nonsense").is_err());
        let u = uuid();
        assert_eq!((u.len(), &u[14..15]), (36, "4"));
    }
}
