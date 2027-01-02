//! Whether to install an update: it must be the release the list named,
//! strictly newer than what runs, and signed for that very version. The
//! signature itself is checked by Tauri's updater (requireSignedVersion);
//! this is the version half, which the updater asks of us
use crate::release::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Install,
    /// the manifest names another version than the list's tag
    NotListed,
    /// older or the same: downgrades are refused
    NotNewer,
    /// not a version of ours (a pre-release, garbage)
    Malformed,
}

/// `running` and `announced` as semver, `listed` from the release's tag
pub fn decide(running: &str, listed: Version, announced: &str) -> Decision {
    let (Some(running), Some(announced)) =
        (Version::from_semver(running), Version::from_semver(announced))
    else {
        return Decision::Malformed;
    };
    if announced != listed {
        Decision::NotListed
    } else if announced <= running {
        Decision::NotNewer
    } else {
        Decision::Install
    }
}

/// The version a minisign trusted comment says it was signed for, as Tauri's
/// signer writes it (`timestamp:..\tfile:..\tversion:0.3.0`)
pub fn signed_version(trusted_comment: &str) -> Option<&str> {
    trusted_comment
        .split('\t')
        .find_map(|f| f.strip_prefix("version:"))
}

/// The platform Android's package is listed under in `update.json`, beside
/// Tauri's own (`linux-x86_64`, `windows-x86_64`, ...): the one built for this
/// app's own processor. `android-armv7` is the package for TVs whose Android
/// is 32-bit
pub const ANDROID_PLATFORM: &str = if cfg!(target_arch = "arm") { "android-armv7" } else { "android-aarch64" };

/// An APK is at most this large
pub const MOST_APK: usize = 256 * 1024 * 1024;

/// Android's package in a release's `update.json`: where it is and its
/// signature. Tauri's updater does this on the other systems; Android has
/// no Tauri updater. The manifest must announce exactly the listed release,
/// newer than `running`, and the package must be a file of that very release
pub fn android_package(
    manifest: &[u8],
    repo: &str,
    running: &str,
    listed: Version,
) -> Result<(String, String), String> {
    package_for(ANDROID_PLATFORM, manifest, repo, running, listed)
}

fn package_for(platform: &str, manifest: &[u8], repo: &str, running: &str, listed: Version) -> Result<(String, String), String> {
    let m: serde_json::Value = serde_json::from_slice(manifest).map_err(|e| format!("not an update manifest: {e}"))?;
    let announced = m["version"].as_str().ok_or("the manifest names no version")?;
    match decide(running, listed, announced) {
        Decision::Install => {}
        d => return Err(format!("not an update for this one: {d:?}")),
    }
    let p = &m["platforms"][platform];
    let url = p["url"].as_str().ok_or("this release has no Android package")?;
    let signature = p["signature"].as_str().ok_or("the Android package has no signature")?;
    let base = crate::release::download_url(repo, &crate::release::Kind::App.tag(listed), "");
    let file = url.strip_prefix(&base).ok_or("the Android package is not a file of the release")?;
    if file.is_empty() || !file.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) || file.starts_with('.') {
        return Err("the Android package is not a file of the release".into());
    }
    Ok((url.to_string(), signature.to_string()))
}

/// The package's bytes are what the update key signed for exactly `listed`:
/// what requireSignedVersion makes Tauri's updater check on the other systems
pub fn check_package(bytes: &[u8], signature: &str, key: &str, listed: Version) -> Result<(), String> {
    check_package_from(bytes, signature, key, listed, &mut |_| Ok(()))
}

/// The same, read from `from` a piece at a time (never held whole), each
/// piece also handed to `each` (to write it where it is kept). At most
/// MOST_APK bytes
pub fn check_package_from(
    mut from: impl std::io::Read,
    signature: &str,
    key: &str,
    listed: Version,
    each: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    use base64::Engine;
    let b64 = |t: &str| -> Result<String, String> {
        let raw = base64::engine::general_purpose::STANDARD.decode(t.trim()).map_err(|_| "not base64".to_string())?;
        String::from_utf8(raw).map_err(|_| "not text".to_string())
    };
    let key = minisign_verify::PublicKey::decode(&b64(key)?).map_err(|e| format!("the update key: {e}"))?;
    let sig = minisign_verify::Signature::decode(&b64(signature)?).map_err(|e| format!("the signature: {e}"))?;
    if signed_version(sig.trusted_comment()) != Some(listed.semver().as_str()) {
        return Err(format!("not signed for {listed}"));
    }
    let mut check = key.verify_stream(&sig).map_err(|_| "not signed with the update key".to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        let n = from.read(&mut buf).map_err(|e| format!("the package: {e}"))?;
        if n == 0 {
            break;
        }
        total += n;
        if total > MOST_APK {
            return Err("the package is too large".into());
        }
        check.update(&buf[..n]);
        each(&buf[..n])?;
    }
    check.finalize().map_err(|_| "not signed with the update key".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn only_the_listed_newer_version() {
        assert_eq!(decide("0.3.0", v("0.4"), "0.4.0"), Decision::Install);
        assert_eq!(decide("0.3.0", v("0.4"), "0.5.0"), Decision::NotListed);
        assert_eq!(decide("0.3.0", v("0.3"), "0.3.0"), Decision::NotNewer);
        assert_eq!(decide("0.3.0", v("0.2"), "0.2.0"), Decision::NotNewer);
        assert_eq!(decide("0.3.0", v("0.4"), "0.4.0-rc1"), Decision::Malformed);
        assert_eq!(decide("0.3.0", v("0.4"), "0.4.1"), Decision::NotListed);
        assert_eq!(decide("0.3.0", v("0.3.1"), "0.3.1"), Decision::Install);
        assert_eq!(decide("0.3.2", v("0.3.1"), "0.3.1"), Decision::NotNewer);
        assert_eq!(decide("0.3.2", v("0.4"), "0.4.0"), Decision::Install);
        assert_eq!(decide("junk", v("0.4"), "0.4.0"), Decision::Malformed);
    }

    #[test]
    fn the_signed_version_is_read_from_the_trusted_comment() {
        assert_eq!(
            signed_version("timestamp:1700000000\tfile:app.tar.gz\tversion:0.4.0"),
            Some("0.4.0")
        );
        // app/sign-update.sh adds the commit after the version
        assert_eq!(
            signed_version("timestamp:1\tfile:app.tar.gz\tversion:0.4.0\trev:ab12"),
            Some("0.4.0")
        );
        assert_eq!(signed_version("timestamp:1700000000\tfile:app.tar.gz"), None);
    }

    const REPO: &str = "David-Bascom05/Commonty";

    fn manifest(version: &str, url: &str) -> Vec<u8> {
        serde_json::json!({
            "version": version,
            "platforms": { "android-aarch64": { "url": url, "signature": "c2ln" } }
        })
        .to_string()
        .into_bytes()
    }

    const APK: &str = "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.5/commonty-0.5.apk";

    #[test]
    fn the_android_package_is_a_file_of_the_listed_newer_release() {
        let (url, sig) = android_package(&manifest("0.5.0", APK), REPO, "0.4.0", v("0.5")).unwrap();
        assert_eq!((url.as_str(), sig.as_str()), (APK, "c2ln"));
        // older, the same, or not the listed one
        assert!(android_package(&manifest("0.5.0", APK), REPO, "0.5.0", v("0.5")).is_err());
        assert!(android_package(&manifest("0.6.0", APK), REPO, "0.4.0", v("0.5")).is_err());
        for url in [
            "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.4/commonty-0.5.apk",
            "https://github.com/someone/Commonty/releases/download/app-v0.5/commonty-0.5.apk",
            "https://example.com/commonty.apk",
            "http://github.com/David-Bascom05/Commonty/releases/download/app-v0.5/commonty-0.5.apk",
            "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.5/",
            "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.5/../app-v0.4/x.apk",
            "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.5/a/b.apk",
            "https://github.com/David-Bascom05/Commonty/releases/download/app-v0.5/x.apk?y",
        ] {
            assert!(android_package(&manifest("0.5.0", url), REPO, "0.4.0", v("0.5")).is_err(), "{url}");
        }
        let none = serde_json::json!({ "version": "0.5.0", "platforms": {} }).to_string();
        assert!(android_package(none.as_bytes(), REPO, "0.4.0", v("0.5")).is_err());
    }

    /// each processor's own package, and never the other's in its place
    #[test]
    fn a_32_bit_tv_takes_its_own_package() {
        let tv = APK.replace(".apk", "-tv32.apk");
        let mut m = serde_json::json!({ "version": "0.5.0", "platforms": {
            "android-aarch64": { "url": APK, "signature": "c2ln" },
            "android-armv7": { "url": tv, "signature": "dHY=" },
        } });
        let asked = |m: &serde_json::Value, p| package_for(p, m.to_string().as_bytes(), REPO, "0.4.0", v("0.5"));
        assert_eq!(asked(&m, "android-armv7").unwrap(), (tv, "dHY=".to_string()));
        assert_eq!(asked(&m, "android-aarch64").unwrap().0, APK);
        // a release made before there was one
        m["platforms"].as_object_mut().unwrap().remove("android-armv7");
        assert!(asked(&m, "android-armv7").is_err());
    }

    fn b64(s: &str) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    #[test]
    fn a_package_must_be_signed_for_its_version() {
        let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let key = b64(&kp.pk.to_box().unwrap().to_string());
        let sign = |bytes: &[u8], comment: &str, sk: &minisign::SecretKey| {
            b64(&minisign::sign(None, sk, bytes, Some(comment), None).unwrap().to_string())
        };
        let apk = b"the new app";
        let good = sign(apk, "timestamp:1\tfile:commonty-0.5.apk\tversion:0.5.0", &kp.sk);
        check_package(apk, &good, &key, v("0.5")).unwrap();
        assert!(check_package(b"something else", &good, &key, v("0.5")).is_err());
        assert!(check_package(apk, &good, &key, v("0.6")).is_err());
        let unversioned = sign(apk, "timestamp:1\tfile:commonty-0.5.apk", &kp.sk);
        assert!(check_package(apk, &unversioned, &key, v("0.5")).is_err());
        let old = sign(apk, "timestamp:1\tfile:commonty-0.2.apk\tversion:0.2.0", &kp.sk);
        assert!(check_package(apk, &old, &key, v("0.5")).is_err());
        let stranger = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let theirs = sign(apk, "timestamp:1\tfile:commonty-0.5.apk\tversion:0.5.0", &stranger.sk);
        assert!(check_package(apk, &theirs, &key, v("0.5")).is_err());
        // read as a stream, every piece handed on
        let mut seen = Vec::new();
        check_package_from(std::io::Read::take(&apk[..], 1 << 20), &good, &key, v("0.5"), &mut |p| {
            seen.extend_from_slice(p);
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, apk);
    }
}
