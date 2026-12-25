//! `usb.json`: the newest Commonty USB image (docs/design/device-backups.md,
//! Making one), beside `app.json` in the release tagged `index` and signed the
//! same way, with the app's update key. It names the image file in that app
//! release, its size and its SHA-256. "Make a restore USB" takes the image
//! only if the index is signed, names this repository's app release, and the
//! bytes it writes (and reads back from the stick) are exactly those
use crate::release::{download_url, valid_repo, verify_signed, Kind, Version, INDEX_TAG};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const USB_INDEX: &str = "usb.json";

pub fn usb_index_url(repo: &str) -> String {
    download_url(repo, INDEX_TAG, USB_INDEX)
}

/// The image's file in its app release
pub fn image_file(version: Version) -> String {
    format!("commonty-usb-{version}.img")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsbIndex {
    pub kind: String,
    pub version: String,
    pub tag: String,
    pub base: String,
    pub file: String,
    pub size: u64,
    /// of the image's bytes, in lower-case hex
    pub sha256: String,
}

impl UsbIndex {
    pub fn new(repo: &str, version: Version, size: u64, sha256: &[u8; 32]) -> UsbIndex {
        let tag = Kind::App.tag(version);
        UsbIndex {
            kind: "usb".into(),
            version: version.to_string(),
            base: format!("https://github.com/{repo}/releases/download/{tag}"),
            tag,
            file: image_file(version),
            size,
            sha256: hex(sha256),
        }
    }

    /// What is signed: these bytes, as `minisign` signs `app.json`
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }
}

/// The image a signed index names
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbImage {
    pub version: Version,
    /// built here from the tag and the file, never taken from the index
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The image a signed `usb.json` names, if the signature is the update key's
/// over exactly these bytes and it names this repository's app release
pub fn usb_offer(index: &[u8], signature: &str, key: &str, repo: &str) -> Result<UsbImage, String> {
    if !valid_repo(repo) {
        return Err(format!("not a repository: {repo}"));
    }
    verify_signed(index, signature, key)?;
    let named: UsbIndex = serde_json::from_slice(index).map_err(|e| format!("not a USB index: {e}"))?;
    let version = Version::parse(&named.version).ok_or("the index names no version")?;
    let sha256 = unhex32(&named.sha256).ok_or("the index names no SHA-256")?;
    if named.size == 0 || named != UsbIndex::new(repo, version, named.size, &sha256) {
        return Err("the index does not name a USB image of this repository's app release".into());
    }
    Ok(UsbImage {
        version,
        url: download_url(repo, &named.tag, &named.file),
        size: named.size,
        sha256,
    })
}

/// The image's bytes as they are downloaded, written or read back from the
/// stick, checked against what the signed index names
#[derive(Default)]
pub struct ImageCheck {
    hash: Sha256,
    len: u64,
}

impl ImageCheck {
    pub fn update(&mut self, bytes: &[u8]) {
        self.hash.update(bytes);
        self.len += bytes.len() as u64;
    }

    pub fn finish(self, image: &UsbImage) -> Result<(), String> {
        if self.len != image.size {
            return Err(format!("the image is {} bytes, not the {} its index names", self.len, image.size));
        }
        if self.hash.finalize().as_slice() != image.sha256 {
            return Err("the image is not the one its signed index names".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    fn b64(s: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    struct Keys {
        pk: minisign::PublicKey,
        sk: minisign::SecretKey,
    }

    impl Keys {
        fn new() -> Keys {
            let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
            Keys { pk: kp.pk, sk: kp.sk }
        }
        fn public(&self) -> String {
            b64(&self.pk.to_box().unwrap().to_string())
        }
        fn sign(&self, bytes: &[u8]) -> String {
            let sig = minisign::sign(None, &self.sk, bytes, Some("timestamp:1\tfile:usb.json"), None).unwrap();
            b64(&sig.to_string())
        }
    }

    fn sha(b: &[u8]) -> [u8; 32] {
        Sha256::digest(b).into()
    }

    fn check(image: &UsbImage, bytes: &[u8]) -> Result<(), String> {
        let mut c = ImageCheck::default();
        for part in bytes.chunks(7) {
            c.update(part);
        }
        c.finish(image)
    }

    #[test]
    fn make_usb_refuses_unsigned_image() {
        let (k, stranger) = (Keys::new(), Keys::new());
        let image = b"the stick's bytes".repeat(100);
        let v = Version::parse("0.7").unwrap();
        let index = UsbIndex::new("o/r", v, image.len() as u64, &sha(&image)).to_bytes();
        let offer = usb_offer(&index, &k.sign(&index), &k.public(), "o/r").unwrap();
        assert_eq!(offer.url, "https://github.com/o/r/releases/download/app-v0.7/commonty-usb-0.7.img");
        assert_eq!(usb_index_url("o/r"), "https://github.com/o/r/releases/download/index/usb.json");
        assert_eq!(check(&offer, &image), Ok(()));
        // an index nobody signed, or a stranger signed, or signed over other bytes
        for (sig, key) in [
            ("".to_string(), k.public()),
            (stranger.sign(&index), k.public()),
            (k.sign(b"something else"), k.public()),
            (k.sign(&index), "NO-RELEASE-KEY-YET".to_string()),
        ] {
            assert!(usb_offer(&index, &sig, &key, "o/r").is_err());
        }
        // an image that is not the one the signed index names: changed, cut, longer
        let mut changed = image.clone();
        changed[3] ^= 1;
        assert!(check(&offer, &changed).is_err());
        assert!(check(&offer, &image[..image.len() - 1]).is_err());
        assert!(check(&offer, &[image.as_slice(), b"x"].concat()).is_err());
    }

    #[test]
    fn a_usb_index_must_name_this_repos_app_release() {
        let k = Keys::new();
        let good = UsbIndex::new("o/r", Version::parse("0.7").unwrap(), 10, &[1; 32]);
        for bad in [
            UsbIndex { kind: "app".into(), ..good.clone() },
            UsbIndex { tag: "v0.7".into(), ..good.clone() },
            UsbIndex { base: "https://evil.example/app-v0.7".into(), ..good.clone() },
            UsbIndex { file: "../../other.img".into(), ..good.clone() },
            UsbIndex { sha256: "AB".repeat(32), ..good.clone() },
            UsbIndex { size: 0, ..good.clone() },
            UsbIndex::new("o/other", Version::parse("0.7").unwrap(), 10, &[1; 32]),
        ] {
            let bytes = bad.to_bytes();
            assert!(usb_offer(&bytes, &k.sign(&bytes), &k.public(), "o/r").is_err(), "{bad:?}");
        }
        let extra = br#"{"kind":"usb","version":"0.7","tag":"app-v0.7","base":"https://github.com/o/r/releases/download/app-v0.7","file":"commonty-usb-0.7.img","size":10,"sha256":"0101010101010101010101010101010101010101010101010101010101010101","x":1}"#;
        assert!(usb_offer(extra, &k.sign(extra), &k.public(), "o/r").is_err());
    }
}
