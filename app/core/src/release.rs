//! Which app release is the newest. OS releases are tagged `v0.N`, app
//! releases `app-v0.N`; the release tagged `index` holds a signed file for
//! each kind, and the app reads only `app.json`. Never "latest", nor GitHub's
//! API, which limits how often a house may ask (docs/internal/releases.md)
use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use std::fmt;

/// A release's number. Tags carry major.minor, and a patch's its patch too
/// (`0.3.1`); Tauri wants a whole semver, where a release's patch is 0
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

fn number(s: &str) -> Option<u64> {
    // digits only, no sign, no leading zero: one spelling per number
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse().ok()
}

impl Version {
    /// `0.3`, or a patch of it: `0.3.1`. `0.3.0` is `0.3`, and said so
    pub fn parse(s: &str) -> Option<Version> {
        let whole = match s.matches('.').count() {
            1 => format!("{s}.0"),
            _ => s.to_string(),
        };
        Version::from_semver(&whole).filter(|v| v.to_string() == s)
    }

    /// `0.3.0`, `0.3.1`; a pre-release or build is not one of ours
    pub fn from_semver(s: &str) -> Option<Version> {
        let mut parts = s.split('.').map(number);
        let v = Version { major: parts.next()??, minor: parts.next()??, patch: parts.next()?? };
        parts.next().is_none().then_some(v)
    }

    pub fn semver(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)?;
        if self.patch > 0 { write!(f, ".{}", self.patch)? }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Os,
    App,
}

impl Kind {
    pub fn prefix(self) -> &'static str {
        match self {
            Kind::Os => "v",
            Kind::App => "app-v",
        }
    }

    pub fn tag(self, v: Version) -> String {
        format!("{}{v}", self.prefix())
    }

    /// The version a tag names, if it is a release of this kind
    pub fn version_of(self, tag: &str) -> Option<Version> {
        Version::parse(tag.strip_prefix(self.prefix())?)
    }
}

/// owner/repo, letters, digits, '-', '_' and '.' only
pub fn valid_repo(repo: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    matches!(repo.split_once('/'), Some((o, r)) if ok(o) && ok(r))
}

/// owner/repo of a GitHub releases address in fleet.json's releaseSources:
/// `https://github.com/<owner>/<repo>/releases`, or `.../releases/latest/download`
/// as the boxes read it today. Only the repo is taken: the app never follows "latest"
pub fn github_repo(source: &str) -> Option<String> {
    let rest = source.strip_prefix("https://github.com/")?;
    let repo = ["/releases", "/releases/", "/releases/latest/download"]
        .iter()
        .find_map(|suffix| rest.strip_suffix(suffix))?;
    valid_repo(repo).then(|| repo.to_string())
}

/// Where a release's file is served. Built here from the tag, never taken
/// from the list
pub fn download_url(repo: &str, tag: &str, file: &str) -> String {
    format!("https://github.com/{repo}/releases/download/{tag}/{file}")
}

/// The updater's manifest, one per app release: versions, files, signatures
pub const UPDATE_MANIFEST: &str = "update.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    pub manifest: String,
}

/// The release that holds each kind's index, and the app's
pub const INDEX_TAG: &str = "index";
pub const APP_INDEX: &str = "app.json";

pub fn index_url(repo: &str) -> String {
    download_url(repo, INDEX_TAG, APP_INDEX)
}

/// `app.json`: the newest app release, signed with the app's update key
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppIndex {
    pub kind: String,
    pub version: String,
    pub tag: String,
    /// where that release's files are
    pub base: String,
}

impl AppIndex {
    pub fn new(repo: &str, version: Version) -> AppIndex {
        let tag = Kind::App.tag(version);
        AppIndex {
            kind: "app".into(),
            version: version.to_string(),
            base: format!("https://github.com/{repo}/releases/download/{tag}"),
            tag,
        }
    }
}

/// Tauri's form for keys and signatures: the minisign file, in base64
fn unwrap_b64(text: &str) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .map_err(|_| "not base64".to_string())?;
    String::from_utf8(bytes).map_err(|_| "not text".to_string())
}

/// Check `signature` (as `tauri signer sign` writes it) over exactly `message`
/// with the app's update key (tauri.conf.json's updater pubkey)
pub fn verify_signed(message: &[u8], signature: &str, key: &str) -> Result<(), String> {
    let key = PublicKey::decode(&unwrap_b64(key)?).map_err(|e| format!("the update key: {e}"))?;
    let signature =
        Signature::decode(&unwrap_b64(signature)?).map_err(|e| format!("the signature: {e}"))?;
    key.verify(message, &signature, false)
        .map_err(|_| "not signed with the update key".to_string())
}

/// The release a signed `app.json` names, if it is strictly newer than the
/// running one. Its manifest's address is built here from the tag, and the
/// index must name exactly that release of this repo
pub fn app_offer(
    index: &[u8],
    signature: &str,
    key: &str,
    repo: &str,
    running: Version,
) -> Result<Option<Offer>, String> {
    if !valid_repo(repo) {
        return Err(format!("not a repository: {repo}"));
    }
    verify_signed(index, signature, key)?;
    let named: AppIndex =
        serde_json::from_slice(index).map_err(|e| format!("not an app index: {e}"))?;
    let version = Version::parse(&named.version).ok_or("the index names no version")?;
    if named != AppIndex::new(repo, version) {
        return Err("the index does not name an app release of this repository".into());
    }
    Ok((version > running).then(|| Offer {
        version,
        manifest: download_url(repo, &named.tag, UPDATE_MANIFEST),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn versions_have_one_spelling() {
        assert_eq!(v("0.3"), Version { major: 0, minor: 3, patch: 0 });
        assert_eq!(v("1.12"), Version { major: 1, minor: 12, patch: 0 });
        assert_eq!(v("0.3.12"), Version { major: 0, minor: 3, patch: 12 });
        for bad in ["", "0", "0.", ".1", "0.03", "00.3", "0.3.0", "0.3.01", "0.3.", "0.3.1.2", "0.-1", "0.+1", "0.1a", " 0.1"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        assert!(v("0.10") > v("0.9"));
        assert_eq!(Version::from_semver("0.3.0"), Some(v("0.3")));
        assert_eq!(Version::from_semver("0.3.1"), Some(v("0.3.1")));
        assert!(v("0.3") < v("0.3.1") && v("0.3.9") < v("0.3.10") && v("0.3.10") < v("0.4"));
        assert_eq!((v("0.3.1").semver(), Kind::App.tag(v("0.3.1"))), ("0.3.1".into(), "app-v0.3.1".into()));
        for bad in ["0.3.0-rc1", "0.3.1-rc1", "0.3.0.0", "0.3.0+x", "0.3", "v0.3.0"] {
            assert_eq!(Version::from_semver(bad), None, "{bad:?}");
        }
        assert_eq!(v("0.3").semver(), "0.3.0");
    }

    #[test]
    fn each_kind_reads_its_own_tags() {
        assert_eq!(Kind::Os.version_of("v0.4"), Some(v("0.4")));
        assert_eq!(Kind::Os.version_of("app-v0.4"), None);
        assert_eq!(Kind::App.version_of("app-v0.4"), Some(v("0.4")));
        assert_eq!(Kind::App.version_of("v0.4"), None);
        assert_eq!(Kind::App.version_of("app-v0.4-rc"), None);
        assert_eq!(Kind::App.tag(v("0.4")), "app-v0.4");
    }

    #[test]
    fn the_address_is_built_from_a_checked_repo() {
        for bad in ["o", "o/r/x", "../r", "o/..", "o/r?x", "o/r#", "o r/x", "/r"] {
            assert!(!valid_repo(bad), "{bad}");
            assert!(app_offer(b"{}", "", "", bad, v("0.1")).is_err());
        }
        assert!(valid_repo("David-Bascom05/Commonty"));
    }

    #[test]
    fn the_repo_comes_from_a_releases_address() {
        assert_eq!(github_repo("https://github.com/a/b/releases").as_deref(), Some("a/b"));
        assert_eq!(
            github_repo("https://github.com/a/b/releases/latest/download").as_deref(),
            Some("a/b")
        );
        for other in [
            "https://github.com/a/b/releases/latest",
            "https://github.com/a/b/releases/download/v0.1",
            "https://github.com/a/b",
            "https://example.com/a/b/releases",
            "https://github.com/a/b/c/releases",
            "http://github.com/a/b/releases",
        ] {
            assert_eq!(github_repo(other), None, "{other}");
        }
    }

    struct Keys {
        pk: minisign::PublicKey,
        sk: minisign::SecretKey,
    }

    fn b64(s: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    impl Keys {
        fn new() -> Keys {
            let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
            Keys { pk: kp.pk, sk: kp.sk }
        }
        /// as tauri.conf.json holds it
        fn public(&self) -> String {
            b64(&self.pk.to_box().unwrap().to_string())
        }
        /// as `tauri signer sign` writes the .sig
        fn sign(&self, bytes: &[u8]) -> String {
            let sig = minisign::sign(None, &self.sk, bytes, Some("timestamp:1\tfile:app.json"), None)
                .unwrap();
            b64(&sig.to_string())
        }
    }

    fn index(i: &AppIndex) -> Vec<u8> {
        serde_json::to_vec(i).unwrap()
    }

    #[test]
    fn a_signed_index_offers_a_newer_release_only() {
        let k = Keys::new();
        let named = index(&AppIndex::new("o/r", v("0.4")));
        let sig = k.sign(&named);
        let offer = app_offer(&named, &sig, &k.public(), "o/r", v("0.3")).unwrap().unwrap();
        assert_eq!(offer.version, v("0.4"));
        assert_eq!(
            offer.manifest,
            "https://github.com/o/r/releases/download/app-v0.4/update.json"
        );
        assert_eq!(app_offer(&named, &sig, &k.public(), "o/r", v("0.4")), Ok(None));
        assert_eq!(app_offer(&named, &sig, &k.public(), "o/r", v("0.5")), Ok(None));
        assert_eq!(
            index_url("o/r"),
            "https://github.com/o/r/releases/download/index/app.json"
        );
    }

    #[test]
    fn an_index_not_signed_with_the_update_key_is_refused() {
        let (k, stranger) = (Keys::new(), Keys::new());
        let named = index(&AppIndex::new("o/r", v("0.4")));
        let refused = |sig: &str, key: &str| app_offer(&named, sig, key, "o/r", v("0.3")).is_err();
        assert!(refused(&stranger.sign(&named), &k.public()));
        assert!(refused(&k.sign(b"something else"), &k.public()));
        assert!(refused("", &k.public()));
        assert!(refused(&k.sign(&named), "NO-RELEASE-KEY-YET"));
    }

    #[test]
    fn a_signed_index_must_name_this_repos_app_release() {
        let k = Keys::new();
        let good = AppIndex::new("o/r", v("0.4"));
        for bad in [
            AppIndex { kind: "os".into(), ..good.clone() },
            AppIndex { tag: "v0.4".into(), ..good.clone() },
            AppIndex { tag: "app-v0.5".into(), ..good.clone() },
            AppIndex { version: "0.4.0".into(), ..good.clone() },
            AppIndex { base: "https://evil.example/app-v0.4".into(), ..good.clone() },
            AppIndex::new("o/other", v("0.4")),
        ] {
            let bytes = index(&bad);
            assert!(app_offer(&bytes, &k.sign(&bytes), &k.public(), "o/r", v("0.1")).is_err(), "{bad:?}");
        }
        let extra = br#"{"kind":"app","version":"0.4","tag":"app-v0.4","base":"https://github.com/o/r/releases/download/app-v0.4","x":1}"#;
        assert!(app_offer(extra, &k.sign(extra), &k.public(), "o/r", v("0.1")).is_err());
    }
}
