// Packages (docs/design/ci.md, Packages): npm, PyPI, container (OCI) and
// crates registries, a package living in a repository as GitHub's linked
// packages do, so it is read by those with Read on the repository. Each
// version is a signed record beside the repository's (signed.rs); its files
// are kept as Git LFS objects are, by SHA-256: in the clear on every box for
// a public repository, which serves them to stock clients, encrypted in the
// owner's storage for a private one. They count against the owner's storage
// and never expire.
//
// What a stock client needs beside the files is in the record, worked out
// here on the device from the file itself: npm's version manifest, the crate
// index line, the image's manifests. A box only reads signed records.

use crate::record::{hex, Key};
use crate::repo::{area, locate, Fresh};
use crate::signed::{self, Record};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const KINDS: [&str; 4] = ["npm", "pypi", "cargo", "oci"];

// a manifest, a package.json, a Cargo.toml read from an archive, at most
const MOST_META_FILE: u64 = 1 << 20;
// the record's kind-specific part, at most: the envelope is 1 MB
const MOST_META: usize = 512 << 10;
// one image manifest, as registries take them
const MOST_MANIFEST: usize = 256 << 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub name: String,
    pub oid: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub owner: Key,
    pub repo: String,
    /// npm, pypi, cargo or oci
    pub kind: String,
    pub name: String,
    /// the version; an image's tag
    pub version: String,
    pub files: Vec<File>,
    /// npm: the version's manifest (package.json, its readme left out, and
    /// `dist`); cargo: the index line; oci: `manifests` [{digest, mediaType,
    /// body}], the first the tag's; pypi: {} or `requires_python`
    pub meta: Value,
    pub published: u64,
    pub seq: u64,
    pub deleted: bool,
}

pub fn name_ok(kind: &str, n: &str) -> bool {
    let low = |s: &str, extra: &[u8]| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || extra.contains(&b));
    match kind {
        "npm" => {
            let bare = |s: &str| low(s, b"-._~") && !s.starts_with(['.', '_']);
            n.len() <= 214
                && match n.strip_prefix('@').map(|s| s.split_once('/')) {
                    Some(Some((scope, name))) => bare(scope) && bare(name),
                    Some(None) => false,
                    None => bare(n),
                }
        }
        // PEP 503's normal form
        "pypi" => n.len() <= 128 && low(n, b"-") && !n.starts_with('-') && !n.ends_with('-') && !n.contains("--"),
        "cargo" => {
            (1..=64).contains(&n.len())
                && n.as_bytes()[0].is_ascii_alphabetic()
                && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }
        // the distribution spec's path components
        "oci" => {
            n.len() <= 200
                && n.split('/').all(|part| {
                    !part.is_empty()
                        && part.split(['.', '_', '-']).all(|w| low(w, b""))
                        && !part.contains("..")
                })
        }
        _ => false,
    }
}

pub fn version_ok(kind: &str, v: &str) -> bool {
    let first = v.as_bytes().first().copied().unwrap_or(b'.');
    match kind {
        "oci" => v.len() <= 128 && (first.is_ascii_alphanumeric() || first == b'_') && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "pypi" => v.len() <= 128 && first.is_ascii_alphanumeric() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+!".contains(&b)),
        "npm" | "cargo" => v.len() <= 128 && first.is_ascii_digit() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)),
        _ => false,
    }
}

// a manifest's media type: a JSON one, never one a browser would render
pub fn manifest_type_ok(t: &str) -> bool {
    t.len() <= 255
        && t.bytes().all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b) || b == b'/')
        && (t == "application/json" || (t.starts_with("application/vnd.") && t.ends_with("+json")))
}

fn file_name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 255 && !n.contains(['/', '\\', '\0', '#', '?']) && n != "." && n != ".." && !n.chars().any(char::is_control)
}

fn sha256_hex(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

// PEP 503: runs of -, _ and . are one -, all lowercase
pub fn pypi_normal(n: &str) -> String {
    let mut out = String::new();
    for ch in n.chars() {
        if matches!(ch, '-' | '_' | '.') {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

impl Record for Package {
    const DIR: &'static str = "packages";
    fn owner(&self) -> Key {
        self.owner
    }
    fn repo(&self) -> &str {
        &self.repo
    }
    fn name(&self) -> String {
        format!("{}\0{}\0{}", self.kind, self.name, self.version)
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn objects(&self) -> Vec<(String, u64)> {
        self.files.iter().map(|f| (f.oid.clone(), f.size)).collect()
    }
    fn renamed(&self, to: &str) -> Self {
        Package { repo: to.into(), ..self.clone() }
    }
    fn shape_ok(&self) -> bool {
        let names: BTreeSet<&str> = self.files.iter().map(|f| f.name.as_str()).collect();
        let meta_ok = serde_json::to_vec(&self.meta).is_ok_and(|b| b.len() <= MOST_META) && self.meta.is_object();
        let kind_ok = match self.kind.as_str() {
            // the manifests' bytes are what their digests say, the tag's one first
            "oci" => self.meta["manifests"].as_array().is_some_and(|ms| {
                !ms.is_empty()
                    && ms.len() <= 64
                    && ms.iter().all(|m| {
                        let body = m["body"].as_str().unwrap_or_default();
                        body.len() <= MOST_MANIFEST
                            && m["mediaType"].as_str().is_some_and(manifest_type_ok)
                            && m["digest"].as_str() == Some(&format!("sha256:{}", sha256_hex(body.as_bytes())))
                    })
            }) && self.files.iter().all(|f| f.name == format!("sha256:{}", f.oid)),
            "cargo" => self.meta["name"] == self.name.as_str() && self.meta["vers"] == self.version.as_str() && self.files.len() == 1 && self.meta["cksum"] == self.files[0].oid.as_str(),
            "npm" => self.meta["name"] == self.name.as_str() && self.meta["version"] == self.version.as_str() && self.files.len() == 1,
            "pypi" => !self.files.is_empty(),
            _ => false,
        };
        name_ok(&self.kind, &self.name)
            && version_ok(&self.kind, &self.version)
            && (self.deleted || kind_ok)
            && meta_ok
            && self.files.len() <= 1000
            && names.len() == self.files.len()
            && self.files.iter().all(|f| file_name_ok(&f.name) && f.oid.len() == 64 && f.oid.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
            && self.seq > 0
    }
}

/// The repository's packages, every version, newest published first;
/// deleted ones left out.
pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Package>, String> {
    let owner = c.owner();
    let signers = c.signers();
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let mut a = area(c, repo, public);
    let mut out: Vec<Package> = signed::newest::<Package>(a.as_mut(), &owner, repo, &signers).into_values().filter(|p| !p.deleted).collect();
    sort(&mut out);
    Ok(out)
}

pub fn sort(out: &mut [Package]) {
    out.sort_by(|a, b| b.published.cmp(&a.published).then_with(|| (&a.kind, &a.name, &a.version).cmp(&(&b.kind, &b.name, &b.version))));
}

/// Every object the repository's packages name, for the other deletes to keep.
pub fn named(c: &mut dyn Storage, repo: &str) -> Result<BTreeSet<String>, String> {
    Ok(list(c, repo)?.into_iter().flat_map(|p| p.files.into_iter().map(|f| f.oid)).collect())
}

/// What `publish` is told beside the file.
#[derive(Default)]
pub struct Options {
    /// oci: the image's name (required) and tag (else the archive's own
    /// ref name, else `latest`)
    pub name: Option<String>,
    pub tag: Option<String>,
    /// the file's own name, when `path` is a copy of it (a wheel's name
    /// says what it is)
    pub file: Option<String>,
}

// what a file says it is, and the files it brings with it
struct Parsed {
    name: String,
    version: String,
    meta: Value,
    files: Vec<(String, PathBuf)>,
    // made here, removed after
    scratch: Option<PathBuf>,
}

/// Publishes the package `path` holds into the repository: an npm tarball
/// (`npm pack`), a wheel or sdist, a `.crate` (`cargo package`), or an OCI
/// image layout as a tar (`docker save`, `skopeo copy ... oci-archive:`).
/// An npm or crate version, or a PyPI file, once published never changes;
/// an image's tag moves.
pub fn publish(c: &mut dyn Storage, repo: &str, kind: &str, path: &Path, opts: &Options, now: u64, fresh: &Fresh) -> Result<Package, String> {
    if !KINDS.contains(&kind) {
        return Err(format!("{kind}: not a package kind (npm, pypi, cargo, oci)"));
    }
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository: push to it first")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let parsed = match kind {
        "npm" => npm(path),
        "pypi" => pypi(path, opts.file.as_deref()),
        "cargo" => cargo(path),
        _ => oci(path, opts),
    }?;
    let r = (|| {
        if !name_ok(kind, &parsed.name) || !version_ok(kind, &parsed.version) {
            return Err(format!("{} {}: not a {kind} name and version this registry takes", parsed.name, parsed.version));
        }
        let owner = c.owner();
        let signers = c.signers();
        let all = signed::newest::<Package>(area(c, repo, public).as_mut(), &owner, repo, &signers);
        let before = all.get(&format!("{kind}\0{}\0{}", parsed.name, parsed.version)).cloned();
        let live = before.as_ref().filter(|p| !p.deleted);
        let mut files: Vec<File> = Vec::new();
        if kind == "pypi" {
            files = live.map(|p| p.files.clone()).unwrap_or_default();
            if let Some((n, _)) = parsed.files.iter().find(|(n, _)| files.iter().any(|f| &f.name == n)) {
                return Err(format!("{n} is published already: a file never changes"));
            }
        } else if live.is_some() && kind != "oci" {
            return Err(format!("{} {} is published already: a version never changes", parsed.name, parsed.version));
        }
        for (n, p) in &parsed.files {
            let (oid, size) = crate::ci::put(c, repo, public, p)?;
            if !files.iter().any(|f| f.oid == oid && f.name == *n) {
                files.push(File { name: n.clone(), oid, size });
            }
        }
        let mut meta = parsed.meta.clone();
        if kind == "cargo" {
            meta["cksum"] = json!(files[0].oid);
        }
        let p = Package {
            owner,
            repo: repo.into(),
            kind: kind.into(),
            name: parsed.name.clone(),
            version: parsed.version.clone(),
            files,
            meta,
            published: now,
            seq: before.map_or(0, |p| p.seq) + 1,
            deleted: false,
        };
        if !p.shape_ok() {
            return Err("not a package this registry takes: its manifest or files are too large, or named oddly".into());
        }
        let key = c.device_key();
        signed::put(area(c, repo, public).as_mut(), &p, key.as_ref())?;
        Ok(p)
    })();
    if let Some(s) = parsed.scratch {
        let _ = std::fs::remove_dir_all(s);
    }
    r
}

/// One file of a package version into `dest`, checked against its oid.
pub fn file(c: &mut dyn Storage, repo: &str, kind: &str, name: &str, version: &str, file: &str, dest: &Path) -> Result<u64, String> {
    let p = list(c, repo)?.into_iter().find(|p| p.kind == kind && p.name == name && p.version == version).ok_or("no such package version")?;
    let f = p.files.iter().find(|f| f.name == file).ok_or("no such file in this package version")?;
    let (_, public) = locate(c, repo);
    area(c, repo, public).lfs_get(&f.oid, f.size, dest)
}

/// Deletes a version: a newer record saying so, then its files, but none
/// another package, a release, a run, a cache or a pointer in the commits
/// still names.
pub fn delete(c: &mut dyn Storage, repo: &str, kind: &str, name: &str, version: &str, fresh: &Fresh) -> Result<(), String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let all = list(c, repo)?;
    let old = all.iter().find(|p| p.kind == kind && p.name == name && p.version == version).ok_or("no such package version")?.clone();
    crate::left_out::none(c, repo, public, "Deleting the package", None)?;
    let gone = Package { seq: old.seq + 1, deleted: true, files: vec![], meta: json!({}), ..old.clone() };
    let mut kept: BTreeSet<String> = all.iter().filter(|p| **p != old).flat_map(|p| p.files.iter().map(|f| f.oid.clone())).collect();
    kept.extend(crate::releases::list(c, repo)?.into_iter().flat_map(|r| r.assets.into_iter().map(|a| a.oid)));
    kept.extend(crate::caches::list(c, repo)?.into_iter().map(|e| e.oid));
    kept.extend(crate::ci::runs(c, repo)?.values().filter(|r| !r.deleted).flat_map(|r| r.outputs.iter().map(|o| o.oid.clone())));
    kept.extend(crate::repo::named_objects(c, repo)?);
    let key = c.device_key();
    let mut a = area(c, repo, public);
    let mut drops = Vec::new();
    signed::put(a.as_mut(), &gone, key.as_ref())?;
    for f in &old.files {
        if !kept.contains(&f.oid) {
            if public {
                drops.extend(crate::repo::lfs_versions(a.as_mut(), &f.oid));
            }
            a.lfs_delete(&f.oid)?;
        }
    }
    a.done()?;
    drop(a);
    // in the clear, exactly those files' retained versions go too (git.md,
    // Purging the public copy)
    if !drops.is_empty() {
        crate::repo::purge_history(c, repo, drops, fresh.seen());
    }
    Ok(())
}

// --- reading what a file is ------------------------------------------------

fn open(path: &Path) -> Result<std::fs::File, String> {
    std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))
}

// one member of a gzipped tar, by a test on its path, at most MOST_META_FILE
fn from_tgz(path: &Path, pick: &dyn Fn(&str) -> bool) -> Result<Option<(String, Vec<u8>)>, String> {
    let mut t = tar::Archive::new(flate2::read::GzDecoder::new(open(path)?));
    for e in t.entries().map_err(|e| e.to_string())? {
        let mut e = e.map_err(|e| e.to_string())?;
        let p = e.path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        if pick(&p) {
            if e.size() > MOST_META_FILE {
                return Err(format!("{p} is too large"));
            }
            let mut b = Vec::new();
            e.read_to_end(&mut b).map_err(|e| e.to_string())?;
            return Ok(Some((p, b)));
        }
    }
    Ok(None)
}

fn whole_hashes(path: &Path) -> Result<(String, String), String> {
    use base64::Engine;
    let mut f = open(path)?;
    let (mut s1, mut s512) = (sha1::Sha1::new(), sha2::Sha512::new());
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        s1.update(&buf[..n]);
        s512.update(&buf[..n]);
    }
    Ok((hex(&s1.finalize()), format!("sha512-{}", base64::engine::general_purpose::STANDARD.encode(s512.finalize()))))
}

// npm pack's tarball: package/package.json says what it is
fn npm(path: &Path) -> Result<Parsed, String> {
    let (_, b) = from_tgz(path, &|p| p.split_once('/').is_some_and(|(_, rest)| rest == "package.json"))?.ok_or("no package.json in the tarball: not an npm package")?;
    let mut m: Map<String, Value> = serde_json::from_slice(&b).map_err(|e| format!("package.json: {e}"))?;
    let name = m.get("name").and_then(Value::as_str).ok_or("package.json names no package")?.to_string();
    let version = m.get("version").and_then(Value::as_str).ok_or("package.json names no version")?.to_string();
    for k in ["readme", "readmeFilename", "_id", "dist"] {
        m.remove(k);
    }
    let (shasum, integrity) = whole_hashes(path)?;
    m.insert("_id".into(), json!(format!("{name}@{version}")));
    // the tarball's address is the box's: it fills it in when serving
    m.insert("dist".into(), json!({ "shasum": shasum, "integrity": integrity }));
    let base = name.rsplit('/').next().unwrap_or(&name).to_string();
    Ok(Parsed { files: vec![(format!("{base}-{version}.tgz"), path.into())], name, version, meta: Value::Object(m), scratch: None })
}

// a wheel or an sdist: its file name says what it is (PEP 427, PEP 625)
fn pypi(path: &Path, named: Option<&str>) -> Result<Parsed, String> {
    let file = named.or_else(|| path.file_name().and_then(|n| n.to_str())).ok_or("not a file name")?.to_string();
    let (name, version) = if let Some(stem) = file.strip_suffix(".whl") {
        let parts: Vec<&str> = stem.split('-').collect();
        if !(5..=6).contains(&parts.len()) {
            return Err(format!("{file}: not a wheel's name"));
        }
        (parts[0].to_string(), parts[1].to_string())
    } else if let Some(stem) = file.strip_suffix(".tar.gz").or_else(|| file.strip_suffix(".zip")) {
        let (n, v) = stem.rsplit_once('-').ok_or_else(|| format!("{file}: not an sdist's name"))?;
        (n.to_string(), v.to_string())
    } else {
        return Err(format!("{file}: a wheel (.whl) or an sdist (.tar.gz) is published"));
    };
    if !file_name_ok(&file) {
        return Err(format!("{file}: not a plain file name"));
    }
    Ok(Parsed { name: pypi_normal(&name), version, meta: json!({}), files: vec![(file, path.into())], scratch: None })
}

// cargo package's .crate: <name>-<version>/Cargo.toml, normalized by cargo,
// gives the index line (the cargo book, Registry index)
fn cargo(path: &Path) -> Result<Parsed, String> {
    let (_, b) = from_tgz(path, &|p| p.split_once('/').is_some_and(|(_, rest)| rest == "Cargo.toml"))?.ok_or("no Cargo.toml in the .crate: not a crate")?;
    let text = String::from_utf8(b).map_err(|_| "Cargo.toml is not UTF-8")?;
    let t: toml::Table = text.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let pkg = t.get("package").and_then(toml::Value::as_table).ok_or("Cargo.toml has no [package]")?;
    let s = |k: &str| pkg.get(k).and_then(toml::Value::as_str).map(str::to_string);
    let name = s("name").ok_or("Cargo.toml names no package")?;
    let version = s("version").ok_or("Cargo.toml names no version")?;
    let mut deps = Vec::new();
    let mut tables: Vec<(Option<String>, &toml::Table)> = vec![(None, &t)];
    if let Some(targets) = t.get("target").and_then(toml::Value::as_table) {
        for (cfg, v) in targets {
            if let Some(tt) = v.as_table() {
                tables.push((Some(cfg.clone()), tt));
            }
        }
    }
    for (target, table) in tables {
        for (section, kind) in [("dependencies", "normal"), ("dev-dependencies", "dev"), ("build-dependencies", "build")] {
            let Some(ds) = table.get(section).and_then(toml::Value::as_table) else { continue };
            for (dname, d) in ds {
                let (req, detail) = match d {
                    toml::Value::String(r) => (r.clone(), toml::Table::new()),
                    toml::Value::Table(dt) => (dt.get("version").and_then(toml::Value::as_str).unwrap_or("*").to_string(), dt.clone()),
                    _ => return Err(format!("Cargo.toml: dependency {dname} is neither a version nor a table")),
                };
                let features: Vec<String> = detail
                    .get("features")
                    .and_then(toml::Value::as_array)
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let mut dep = json!({
                    "name": dname,
                    "req": req,
                    "features": features,
                    "optional": detail.get("optional").and_then(toml::Value::as_bool).unwrap_or(false),
                    "default_features": detail.get("default-features").or_else(|| detail.get("default_features")).and_then(toml::Value::as_bool).unwrap_or(true),
                    "target": target,
                    "kind": kind,
                    // cargo package writes registry-index for another
                    // registry's crate and nothing for crates.io's
                    "registry": detail.get("registry-index").and_then(toml::Value::as_str).unwrap_or("https://github.com/rust-lang/crates.io-index"),
                });
                if let Some(p) = detail.get("package").and_then(toml::Value::as_str) {
                    dep["package"] = json!(p);
                }
                deps.push(dep);
            }
        }
    }
    let (mut features, mut features2) = (Map::new(), Map::new());
    if let Some(fs) = t.get("features").and_then(toml::Value::as_table) {
        for (f, v) in fs {
            let list: Vec<String> = v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            if list.iter().any(|x| x.starts_with("dep:") || x.contains("?/")) {
                features2.insert(f.clone(), json!(list));
            } else {
                features.insert(f.clone(), json!(list));
            }
        }
    }
    let mut line = json!({
        "name": name, "vers": version, "deps": deps, "cksum": "", "features": features,
        "yanked": false, "links": s("links"), "v": if features2.is_empty() { 1 } else { 2 },
    });
    if !features2.is_empty() {
        line["features2"] = Value::Object(features2);
    }
    if let Some(rv) = s("rust-version") {
        line["rust_version"] = json!(rv);
    }
    Ok(Parsed { files: vec![(format!("{name}-{version}.crate"), path.into())], name, version, meta: line, scratch: None })
}

const INDEX_TYPES: [&str; 2] = ["application/vnd.oci.image.index.v1+json", "application/vnd.docker.distribution.manifest.list.v2+json"];

// an OCI image layout in a tar: index.json names the image's manifest (or an
// index of one per platform); every blob they name comes along
fn oci(path: &Path, opts: &Options) -> Result<Parsed, String> {
    let name = opts.name.clone().ok_or("an image needs its name (--name)")?;
    let scratch = std::env::temp_dir().join(format!("commonty-oci-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
    let r = oci_in(path, opts, name, &scratch);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&scratch);
    }
    r
}

fn oci_in(path: &Path, opts: &Options, name: String, scratch: &Path) -> Result<Parsed, String> {
    let mut index = None;
    let mut blobs: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut t = tar::Archive::new(open(path)?);
    for e in t.entries().map_err(|e| e.to_string())? {
        let mut e = e.map_err(|e| e.to_string())?;
        let p = e.path().map_err(|e| e.to_string())?.to_string_lossy().trim_start_matches("./").to_string();
        if p == "index.json" {
            if e.size() > MOST_META_FILE {
                return Err("index.json is too large".into());
            }
            let mut b = Vec::new();
            e.read_to_end(&mut b).map_err(|e| e.to_string())?;
            index = Some(b);
        } else if let Some(h) = p.strip_prefix("blobs/sha256/") {
            if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
                let to = scratch.join(h);
                let mut out = std::fs::File::create(&to).map_err(|e| e.to_string())?;
                std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
                blobs.insert(h.to_string(), to);
            }
        }
    }
    let index: Value = serde_json::from_slice(&index.ok_or("no index.json: not an OCI image layout")?).map_err(|e| format!("index.json: {e}"))?;
    let tops = index["manifests"].as_array().ok_or("index.json lists no manifests")?;
    let top = match &opts.tag {
        Some(tag) => tops.iter().find(|m| m["annotations"]["org.opencontainers.image.ref.name"] == tag.as_str()).or(tops.first()),
        None => tops.first(),
    }
    .ok_or("index.json lists no manifests")?;
    let tag = opts
        .tag
        .clone()
        .or_else(|| top["annotations"]["org.opencontainers.image.ref.name"].as_str().map(str::to_string))
        .unwrap_or_else(|| "latest".into());
    // a manifest by its descriptor: its bytes checked, kept whole in the record
    let read = |d: &Value| -> Result<(String, String, Value), String> {
        let digest = d["digest"].as_str().ok_or("a manifest without a digest")?;
        let h = digest.strip_prefix("sha256:").ok_or("only sha256 digests")?;
        let f = blobs.get(h).ok_or_else(|| format!("{digest} is not in the archive"))?;
        let b = std::fs::read(f).map_err(|e| e.to_string())?;
        if b.len() > MOST_MANIFEST || sha256_hex(&b) != h {
            return Err(format!("{digest}: too large, or not what its digest says"));
        }
        let body = String::from_utf8(b).map_err(|_| "a manifest is not UTF-8")?;
        let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let media = d["mediaType"].as_str().or(v["mediaType"].as_str()).ok_or("a manifest without a media type")?.to_string();
        Ok((media, body, v))
    };
    let mut manifests = Vec::new();
    let mut want: BTreeSet<String> = BTreeSet::new();
    let (media, body, v) = read(top)?;
    let mut images = vec![];
    if INDEX_TYPES.contains(&media.as_str()) {
        manifests.push(json!({ "digest": top["digest"], "mediaType": media, "body": body }));
        for d in v["manifests"].as_array().ok_or("an index without manifests")? {
            // a platform the archive left out stays out
            if d["digest"].as_str().and_then(|x| x.strip_prefix("sha256:")).is_some_and(|h| blobs.contains_key(h)) {
                let (m, b, v) = read(d)?;
                manifests.push(json!({ "digest": d["digest"], "mediaType": m, "body": b }));
                images.push(v);
            }
        }
    } else {
        manifests.push(json!({ "digest": top["digest"], "mediaType": media, "body": body }));
        images.push(v);
    }
    for v in &images {
        for d in std::iter::once(&v["config"]).chain(v["layers"].as_array().into_iter().flatten()) {
            let digest = d["digest"].as_str().ok_or("a blob without a digest")?;
            let h = digest.strip_prefix("sha256:").ok_or("only sha256 digests")?;
            if !blobs.contains_key(h) {
                return Err(format!("{digest} is not in the archive"));
            }
            want.insert(h.to_string());
        }
    }
    let files = want.into_iter().map(|h| (format!("sha256:{h}"), blobs[&h].clone())).collect();
    Ok(Parsed { name, version: tag, meta: json!({ "manifests": manifests }), files, scratch: Some(scratch.to_path_buf()) })
}

// --- what a registry answers, from the records -------------------------------
// The box (public) answers these; `url` makes a file's address.

/// npm's packument for one package: its versions, `latest` the newest
/// published, each tarball at `url(oid)`.
pub fn npm_packument(all: &[Package], name: &str, url: &dyn Fn(&File) -> Option<String>) -> Option<Value> {
    let mut versions = Map::new();
    let mut time = Map::new();
    let mut latest: Option<&Package> = None;
    for p in all.iter().filter(|p| p.kind == "npm" && p.name == name && !p.deleted) {
        let Some(f) = p.files.first() else { continue };
        let Some(u) = url(f) else { continue };
        let mut m = p.meta.clone();
        m["dist"]["tarball"] = json!(u);
        versions.insert(p.version.clone(), m);
        time.insert(p.version.clone(), json!(rfc3339(p.published)));
        if latest.is_none_or(|l| p.published > l.published) {
            latest = Some(p);
        }
    }
    let latest = latest?;
    Some(json!({ "name": name, "dist-tags": { "latest": latest.version }, "versions": versions, "time": time }))
}

/// PyPI's simple index (PEP 691's JSON form; the HTML one is made of it).
pub fn pypi_project(all: &[Package], project: &str, url: &dyn Fn(&File) -> Option<String>) -> Option<Value> {
    let project = pypi_normal(project);
    let mut files = Vec::new();
    let mut versions = BTreeSet::new();
    for p in all.iter().filter(|p| p.kind == "pypi" && p.name == project && !p.deleted) {
        for f in &p.files {
            if let Some(u) = url(f) {
                let mut e = json!({ "filename": f.name, "url": u, "hashes": { "sha256": f.oid }, "size": f.size, "upload-time": rfc3339(p.published) });
                if let Some(rp) = p.meta["requires_python"].as_str() {
                    e["requires-python"] = json!(rp);
                }
                files.push(e);
                versions.insert(p.version.clone());
            }
        }
    }
    if files.is_empty() {
        return None;
    }
    Some(json!({ "meta": { "api-version": "1.1" }, "name": project, "versions": versions, "files": files }))
}

pub fn pypi_projects(all: &[Package]) -> Vec<String> {
    all.iter().filter(|p| p.kind == "pypi" && !p.deleted).map(|p| p.name.clone()).collect::<BTreeSet<_>>().into_iter().collect()
}

/// The crate's index file (the cargo book, Sparse protocol): one line a
/// version, oldest published first, only those whose file is served.
pub fn cargo_index(all: &[Package], name: &str, served: &dyn Fn(&File) -> bool) -> Option<String> {
    let mut vs: Vec<&Package> = all.iter().filter(|p| p.kind == "cargo" && p.name.eq_ignore_ascii_case(name) && !p.deleted && p.files.first().is_some_and(served)).collect();
    if vs.is_empty() {
        return None;
    }
    vs.sort_by_key(|p| p.published);
    Some(vs.iter().map(|p| format!("{}\n", p.meta)).collect())
}

/// Where the sparse index keeps a crate's file; none for a name a crate
/// cannot have (a request's name is anyone's: never sliced unchecked).
pub fn cargo_index_path(name: &str) -> Option<String> {
    if !name_ok("cargo", name) {
        return None;
    }
    let n = name.to_ascii_lowercase();
    Some(match n.len() {
        1 => format!("1/{n}"),
        2 => format!("2/{n}"),
        3 => format!("3/{}/{n}", n.get(..1)?),
        _ => format!("{}/{}/{n}", n.get(..2)?, n.get(2..4)?),
    })
}

/// An image's manifest by tag or digest: its media type and bytes.
pub fn oci_manifest<'a>(all: &'a [Package], name: &str, reference: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let images = all.iter().filter(|p| p.kind == "oci" && p.name == name && !p.deleted);
    let pick = |m: &'a Value| Some((m["mediaType"].as_str()?, m["body"].as_str()?, m["digest"].as_str()?));
    if reference.starts_with("sha256:") {
        let mut found = None;
        for p in images {
            for m in p.meta["manifests"].as_array().into_iter().flatten() {
                if m["digest"] == reference {
                    found = pick(m);
                }
            }
        }
        found
    } else {
        images.filter(|p| p.version == reference).find_map(|p| p.meta["manifests"].get(0).and_then(pick))
    }
}

/// An image's blob, by digest, among the image's files.
pub fn oci_blob<'a>(all: &'a [Package], name: &str, digest: &str) -> Option<&'a File> {
    all.iter().filter(|p| p.kind == "oci" && p.name == name && !p.deleted).flat_map(|p| p.files.iter()).find(|f| f.name == digest)
}

/// Seconds since 1970 as RFC 3339, UTC.
pub fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Howard Hinnant's civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths() {
        assert!(name_ok("npm", "@ann/tool") && name_ok("npm", "tool") && !name_ok("npm", "@ann") && !name_ok("npm", "Tool"));
        assert!(name_ok("oci", "tool/web") && !name_ok("oci", "tool//web") && !name_ok("oci", "Tool"));
        assert!(name_ok("cargo", "my_tool") && !name_ok("cargo", "1tool"));
        assert_eq!(pypi_normal("My.Tool__x"), "my-tool-x");
        assert!(version_ok("npm", "1.0.0-rc.1") && !version_ok("npm", "../1"));
        assert_eq!(cargo_index_path("a").as_deref(), Some("1/a"));
        assert_eq!(cargo_index_path("abc").as_deref(), Some("3/a/abc"));
        assert_eq!(cargo_index_path("Serde").as_deref(), Some("se/rd/serde"));
        assert_eq!(cargo_index_path("é"), None);
        assert_eq!(cargo_index_path("aé"), None);
        assert_eq!(cargo_index_path(""), None);
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert!(manifest_type_ok("application/vnd.oci.image.manifest.v1+json") && !manifest_type_ok("text/html"));
        assert_eq!(rfc3339(1_796_674_758), "2026-12-07T20:19:18Z");
    }

    // whatever a request names, the registries' parsing never panics: every
    // check and lookup a box runs on a request's names, versions and paths
    #[test]
    fn requests_never_panic() {
        let pieces = ["a", "Z", "0", "-", "_", ".", "/", "@", "é", "ß", "日", "😀", "\u{0}", "%", "~", "+", "!", ":", "sha256:", " ", "\u{301}", "..", "a/b"];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let file = File { name: "x.tgz".into(), oid: "0".repeat(64), size: 1 };
        let mut all = Vec::new();
        for kind in ["npm", "pypi", "cargo", "oci"] {
            all.push(Package {
                owner: [0; 32], repo: "r".into(), kind: kind.into(), name: "a".into(), version: "1.0.0".into(), files: vec![file.clone()],
                meta: json!({ "manifests": [{ "mediaType": "application/json", "body": "{}", "digest": "sha256:0" }] }),
                published: 1, seq: 1, deleted: false,
            });
        }
        for _ in 0..20_000 {
            let len = (next() % 9) as usize;
            let s: String = (0..len).map(|_| pieces[(next() % pieces.len() as u64) as usize]).collect();
            for kind in ["npm", "pypi", "cargo", "oci", "other"] {
                let _ = name_ok(kind, &s);
                let _ = version_ok(kind, &s);
            }
            let _ = manifest_type_ok(&s);
            let _ = file_name_ok(&s);
            let _ = pypi_normal(&s);
            let _ = cargo_index_path(&s);
            let _ = npm_packument(&all, &s, &|_| Some(String::new()));
            let _ = pypi_project(&all, &s, &|_| Some(String::new()));
            let _ = cargo_index(&all, &s, &|_| true);
            let _ = oci_manifest(&all, "a", &s);
            let _ = oci_manifest(&all, &s, "1.0.0");
            let _ = oci_blob(&all, &s, &s);
            let _ = rfc3339(next());
        }
    }
}
