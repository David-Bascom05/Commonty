//! A box's own bucket over the network: S3 with limited keys for writing
//! ([`crate::local`], at [`Place::OwnBox`]), and, when the bucket is open,
//! reads of one file with no key at all, sent from disk without holding it.
//! For files that are public anyway and checked by their reader
//! (docs/design/build-cache.md).

use crate::disk::{write_whole, Disk};
use crate::local::{Keep, Local};
use crate::s3::Server;
use crate::sigv4::decode;
use crate::store::Bucket;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use commonty_accounts_limited::services::Place;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::AsyncReadExt;
use tokio::sync::Semaphore;

/// The month the cap on reads is counted over.
const MONTH: u64 = 30 * 24 * 3600;

struct Keys(PathBuf);

impl Keep for Keys {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(&self.0) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, state: &[u8]) -> Result<(), String> {
        write_whole(&self.0, state).map_err(|e| e.to_string())
    }
}

/// A bucket's id on a box that keeps it: its name's.
pub fn id_of(name: &str) -> Bucket {
    Sha256::digest([b"commonty-box-bucket-v1\0".as_slice(), name.as_bytes()].concat()).into()
}

/// The files and keys under `dir`, which only this program's user may read.
pub struct Kept {
    pub local: Local,
    disk: Arc<Disk>,
}

pub fn open(dir: &Path) -> Result<Kept, String> {
    let said = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(said)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(said)?;
    }
    let disk = Arc::new(Disk::open(dir).map_err(said)?);
    let local = Local::open_at(Place::OwnBox, disk.clone(), Box::new(Keys(dir.join("keys"))))?;
    Ok(Kept { local, disk })
}

/// Who may read without a key, and how much.
pub struct Open {
    pub bucket: String,
    /// Bytes a month, 0 for no cap.
    pub month_bytes: u64,
    /// Downloads under way at once; more are told to go elsewhere.
    pub at_once: usize,
}

struct Reading {
    disk: Arc<Disk>,
    server: Arc<Server>,
    open: Option<Open>,
    free: Arc<Semaphore>,
    /// The month, and the bytes sent in it.
    sent: Mutex<(u64, u64)>,
}

impl Reading {
    /// The answer to a read with no key, None when this is not one.
    fn unsigned(&self, request: &Request) -> Option<Response> {
        let open = self.open.as_ref()?;
        let head = request.method() == Method::HEAD;
        let signed = request.headers().contains_key(header::AUTHORIZATION)
            || request.uri().query().is_some_and(|q| q.contains("X-Amz-Algorithm"));
        if signed || !(head || request.method() == Method::GET) {
            return None;
        }
        let (bucket, name) = request.uri().path().strip_prefix('/')?.split_once('/')?;
        if bucket != open.bucket || name.is_empty() {
            return None;
        }
        // only a whole file: there is no listing without a key
        let Some((file, size)) = decode(name).and_then(|name| self.disk.file(&id_of(bucket), &name)) else {
            return Some(StatusCode::NOT_FOUND.into_response());
        };
        let Ok(turn) = self.free.clone().try_acquire_owned() else {
            return Some(StatusCode::SERVICE_UNAVAILABLE.into_response());
        };
        if !head {
            let month = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) / MONTH;
            let mut sent = self.sent.lock().unwrap_or_else(|p| p.into_inner());
            if sent.0 != month {
                *sent = (month, 0);
            }
            if open.month_bytes != 0 && sent.1.saturating_add(size) > open.month_bytes {
                return Some(StatusCode::SERVICE_UNAVAILABLE.into_response());
            }
            sent.1 = sent.1.saturating_add(size);
        }
        let body = futures_util::stream::unfold((tokio::fs::File::from_std(file), turn), |(mut file, turn)| async move {
            let mut chunk = vec![0; 1 << 16];
            match file.read(&mut chunk).await {
                Ok(0) => None,
                Ok(n) => {
                    chunk.truncate(n);
                    Some((Ok::<_, std::io::Error>(chunk), (file, turn)))
                }
                Err(e) => Some((Err(e), (file, turn))),
            }
        });
        let headers = [
            (header::CONTENT_LENGTH, size.to_string()),
            (header::CONTENT_TYPE, "application/octet-stream".into()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        ];
        let body = if head { Body::empty() } else { Body::from_stream(body) };
        Some((headers, body).into_response())
    }
}

async fn unsigned_first(State(reading): State<Arc<Reading>>, request: Request, next: Next) -> Response {
    match reading.unsigned(&request) {
        Some(answer) => answer,
        None => next.run(request).await,
    }
}

impl Kept {
    pub fn router(&self, open: Option<Open>) -> Router {
        let free = Arc::new(Semaphore::new(open.as_ref().map_or(0, |o| o.at_once)));
        let reading = Arc::new(Reading { disk: self.disk.clone(), server: self.local.server.clone(), open, free, sent: Mutex::default() });
        crate::http::router(reading.server.clone()).layer(middleware::from_fn_with_state(reading, unsigned_first))
    }
}
