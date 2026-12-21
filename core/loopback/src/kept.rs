//! What the device keeps in the app's data folder, under `loopback/`: the
//! certificate every loopback service serves (the authority's certificate,
//! the server certificate and its key, and the trust stores the authority
//! went into), and each service's port and secret. The authority's own key
//! is never among them

use crate::server::Service;
use crate::tls::Made;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct CertFile {
    ca: String,
    cert: String,
    key: String,
    /// the trust stores the authority was put in, to take it out again
    #[serde(default)]
    stores: Vec<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct ServiceFile {
    port: u16,
    secret: String,
}

fn folder(dir: &Path) -> PathBuf {
    dir.join("loopback")
}

pub fn cert_path(dir: &Path) -> PathBuf {
    folder(dir).join("certificate.json")
}

fn service_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.len() > 32 || !name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return Err(format!("not a service name: {name:?}"));
    }
    Ok(folder(dir).join(format!("service-{name}.json")))
}

// written whole or not at all, readable by this user only
fn write_private(p: &Path, body: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = p.parent().ok_or("no folder")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(".{}.new", p.file_name().unwrap_or_default().to_string_lossy()));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut file = o.open(&tmp).map_err(|e| e.to_string())?;
    file.write_all(body).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
}

fn remove(p: &Path) -> Result<(), String> {
    match std::fs::remove_file(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// The kept certificate and the stores it went into, if there is one
pub fn read_cert(dir: &Path) -> Option<(Made, Vec<PathBuf>)> {
    let f: CertFile = serde_json::from_slice(&std::fs::read(cert_path(dir)).ok()?).ok()?;
    let made = Made { ca: B64.decode(f.ca).ok()?, cert: B64.decode(f.cert).ok()?, key: B64.decode(f.key).ok()? };
    crate::tls::names(&made.ca)?;
    Some((made, f.stores))
}

pub fn write_cert(dir: &Path, made: &Made, stores: &[PathBuf]) -> Result<(), String> {
    let f = CertFile { ca: B64.encode(&made.ca), cert: B64.encode(&made.cert), key: B64.encode(&made.key), stores: stores.to_vec() };
    write_private(&cert_path(dir), &serde_json::to_vec_pretty(&f).map_err(|e| e.to_string())?)
}

pub fn forget_cert(dir: &Path) -> Result<(), String> {
    remove(&cert_path(dir))
}

pub fn read_service(dir: &Path, name: &str) -> Option<Service> {
    let f: ServiceFile = serde_json::from_slice(&std::fs::read(service_path(dir, name).ok()?).ok()?).ok()?;
    let s = Service { port: f.port, secret: f.secret };
    s.valid().then_some(s)
}

pub fn write_service(dir: &Path, name: &str, s: &Service) -> Result<(), String> {
    let f = ServiceFile { port: s.port, secret: s.secret.clone() };
    write_private(&service_path(dir, name)?, &serde_json::to_vec_pretty(&f).map_err(|e| e.to_string())?)
}

pub fn forget_service(dir: &Path, name: &str) -> Result<(), String> {
    remove(&service_path(dir, name)?)
}

/// The services set up on this device
pub fn services(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(folder(dir))
        .map(|r| {
            r.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    n.strip_prefix("service-").and_then(|n| n.strip_suffix(".json")).map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    // passwords.md, Threats: the device's certificate authority misused
    // (`ca_key_erased`): after setup, the only private key on disk is the
    // server certificate's own, and it is not the authority's
    #[test]
    fn ca_key_erased() {
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
        let dir = tempfile::tempdir().unwrap();
        let made = crate::tls::make().unwrap();
        write_cert(dir.path(), &made, &[]).unwrap();
        write_service(dir.path(), "passwords", &Service::new().unwrap()).unwrap();
        let mut keys = Vec::new();
        for e in std::fs::read_dir(folder(dir.path())).unwrap() {
            let text = std::fs::read_to_string(e.unwrap().path()).unwrap();
            assert!(!text.contains("PRIVATE KEY"), "no PEM keys");
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            for (_, s) in v.as_object().unwrap() {
                if let Some(b) = s.as_str().and_then(|s| B64.decode(s).ok()) {
                    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(b.clone()));
                    #[allow(deprecated)]
                    let any = rustls::crypto::ring::sign::any_supported_type(&key).is_ok();
                    if any {
                        keys.push(b);
                    }
                }
            }
        }
        assert_eq!(keys, vec![made.key.clone()], "one private key: the server certificate's");
        // and its public half is the server certificate's, not the authority's
        let kp = rcgen::KeyPair::try_from(made.key.as_slice()).unwrap();
        let spki = rcgen::PublicKeyData::subject_public_key_info(&kp);
        assert!(contains(&made.cert, &spki));
        assert!(!contains(&made.ca, &spki));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [cert_path(dir.path()), service_path(dir.path(), "passwords").unwrap()] {
                assert_eq!(std::fs::metadata(p).unwrap().permissions().mode() & 0o077, 0, "this user only");
            }
        }
        assert_eq!(read_cert(dir.path()).unwrap().0.cert, made.cert);
        assert_eq!(services(dir.path()), ["passwords"]);
        forget_service(dir.path(), "passwords").unwrap();
        forget_cert(dir.path()).unwrap();
        assert!(read_cert(dir.path()).is_none() && services(dir.path()).is_empty());
        assert!(write_service(dir.path(), "../x", &Service::new().unwrap()).is_err());
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }
}
