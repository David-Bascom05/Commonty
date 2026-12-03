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
    /// not a version of ours (a pre-release, a patch, garbage)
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
        assert_eq!(decide("0.3.0", v("0.4"), "0.4.1"), Decision::Malformed);
        assert_eq!(decide("junk", v("0.4"), "0.4.0"), Decision::Malformed);
    }

    #[test]
    fn the_signed_version_is_read_from_the_trusted_comment() {
        assert_eq!(
            signed_version("timestamp:1700000000\tfile:app.tar.gz\tversion:0.4.0"),
            Some("0.4.0")
        );
        assert_eq!(signed_version("timestamp:1700000000\tfile:app.tar.gz"), None);
    }
}
