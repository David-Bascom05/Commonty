//! GitHub's release list, read for one kind of release. OS releases are tagged
//! `v0.N`, app releases `app-v0.N`; each reader reads the list for its own
//! kind and never relies on "latest" (docs/design/app.md)
use serde::Deserialize;
use std::fmt;

/// A release's number. Tags carry major.minor; Tauri wants a whole semver,
/// which is major.minor.0
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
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
    /// `0.3`
    pub fn parse(s: &str) -> Option<Version> {
        let (major, minor) = s.split_once('.')?;
        Some(Version {
            major: number(major)?,
            minor: number(minor)?,
        })
    }

    /// `0.3.0`; any other patch, pre-release or build is not one of ours
    pub fn from_semver(s: &str) -> Option<Version> {
        let (head, patch) = s.rsplit_once('.')?;
        if patch != "0" {
            return None;
        }
        Version::parse(head)
    }

    pub fn semver(&self) -> String {
        format!("{}.{}.0", self.major, self.minor)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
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

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Asset {
    pub name: String,
}

/// One entry of `GET /repos/<owner>/<repo>/releases`, as much as is read
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Listed {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

pub fn parse_list(json: &[u8]) -> Result<Vec<Listed>, String> {
    serde_json::from_slice(json).map_err(|e| format!("not a release list: {e}"))
}

/// Releases of one kind, newest first. Drafts and pre-releases are not
/// releases yet; a version listed twice counts once
pub fn of_kind(list: &[Listed], kind: Kind) -> Vec<(Version, &Listed)> {
    let mut out: Vec<(Version, &Listed)> = list
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| Some((kind.version_of(&r.tag_name)?, r)))
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.0));
    out.dedup_by_key(|r| r.0);
    out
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

pub fn list_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases?per_page=100")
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

/// The newest app release strictly newer than the running one that has an
/// update manifest. Only its signature, checked by the updater, makes it one
/// to install
pub fn app_offer(list: &[Listed], repo: &str, running: Version) -> Option<Offer> {
    if !valid_repo(repo) {
        return None;
    }
    of_kind(list, Kind::App)
        .into_iter()
        .take_while(|(v, _)| *v > running)
        .find(|(_, r)| r.assets.iter().any(|a| a.name == UPDATE_MANIFEST))
        .map(|(version, r)| Offer {
            version,
            manifest: download_url(repo, &r.tag_name, UPDATE_MANIFEST),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(tag: &str, assets: &[&str]) -> Listed {
        Listed {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: assets.iter().map(|a| Asset { name: a.to_string() }).collect(),
        }
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn versions_have_one_spelling() {
        assert_eq!(v("0.3"), Version { major: 0, minor: 3 });
        assert_eq!(v("1.12"), Version { major: 1, minor: 12 });
        for bad in ["", "0", "0.", ".1", "0.03", "00.3", "0.3.0", "0.-1", "0.+1", "0.1a", " 0.1"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        assert!(v("0.10") > v("0.9"));
        assert_eq!(Version::from_semver("0.3.0"), Some(v("0.3")));
        for bad in ["0.3.1", "0.3.0-rc1", "0.3.0+x", "0.3", "v0.3.0"] {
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
    fn newest_first_without_drafts_or_prereleases() {
        let mut draft = listed("app-v0.9", &[UPDATE_MANIFEST]);
        draft.draft = true;
        let mut pre = listed("app-v0.8", &[UPDATE_MANIFEST]);
        pre.prerelease = true;
        let list = vec![
            listed("app-v0.2", &[]),
            listed("v0.7", &[]),
            draft,
            pre,
            listed("app-v0.10", &[]),
            listed("app-v0.3", &[]),
            listed("nightly", &[]),
        ];
        let got: Vec<Version> = of_kind(&list, Kind::App).iter().map(|r| r.0).collect();
        assert_eq!(got, vec![v("0.10"), v("0.3"), v("0.2")]);
        let os: Vec<Version> = of_kind(&list, Kind::Os).iter().map(|r| r.0).collect();
        assert_eq!(os, vec![v("0.7")]);
    }

    #[test]
    fn an_offer_is_strictly_newer_and_has_a_manifest() {
        let list = vec![
            listed("v0.9", &[UPDATE_MANIFEST]),
            listed("app-v0.5", &["app.AppImage"]),
            listed("app-v0.4", &[UPDATE_MANIFEST]),
            listed("app-v0.3", &[UPDATE_MANIFEST]),
        ];
        let offer = app_offer(&list, "o/r", v("0.3")).unwrap();
        assert_eq!(offer.version, v("0.4"));
        assert_eq!(
            offer.manifest,
            "https://github.com/o/r/releases/download/app-v0.4/update.json"
        );
        assert_eq!(app_offer(&list, "o/r", v("0.4")), None);
        assert_eq!(app_offer(&list, "o/r", v("0.6")), None);
        // the OS release is newer, and not the app's
        assert_eq!(app_offer(&list[..1], "o/r", v("0.1")), None);
    }

    #[test]
    fn the_address_is_built_from_a_checked_repo() {
        let list = vec![listed("app-v0.4", &[UPDATE_MANIFEST])];
        for bad in ["o", "o/r/x", "../r", "o/..", "o/r?x", "o/r#", "o r/x", "/r"] {
            assert!(!valid_repo(bad), "{bad}");
            assert_eq!(app_offer(&list, bad, v("0.1")), None);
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

    #[test]
    fn github_lists_parse() {
        let json = br#"[{"tag_name":"app-v0.2","draft":false,"prerelease":false,
            "assets":[{"name":"update.json","browser_download_url":"https://x"}],"other":1},
            {"tag_name":"v0.3"}]"#;
        let list = parse_list(json).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].assets[0].name, "update.json");
        assert!(parse_list(b"{}").is_err());
    }
}
