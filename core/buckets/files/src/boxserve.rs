//! The program on a box that serves public buckets: its settings, the other
//! boxes as a public bucket's reader key reaches them, and the server. It
//! holds no key of any member's.

use crate::publish::{AsReader, FromBoxes};
use crate::serving::{Serving, Site, MOST, UPLOAD};
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{header::HOST, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use commonty_accounts::transport::Transport;
use commonty_accounts::Users;
use commonty_accounts_keys::content::BoxStore;
use commonty_buckets::http::public_router;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::FileDeviceKey;
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often the lists are read again.
const LOAD: Duration = Duration::from_secs(3);
/// Lists being received at once, and how long one may take to arrive.
const RECEIVING: usize = 4;
const ARRIVE: Duration = Duration::from_secs(60);
/// Reader keys whose connections are kept; past it they are made again.
const KEPT: usize = 256;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SiteConfig {
    pub host: String,
    /// Keys and ids are 64 hex digits.
    pub member: String,
    pub account: String,
    pub id: String,
    #[serde(default)]
    pub cap: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub listen: SocketAddr,
    /// The users Worker, its fleet key, its names key and the fleet's admins.
    pub users_url: String,
    pub fleet: String,
    pub names_key: String,
    pub admins: Vec<String>,
    /// Keys that may sign a takedown.
    #[serde(default)]
    pub takedown_keys: Vec<String>,
    /// Where each site's list is put.
    pub lists: PathBuf,
    /// The fleet's boxes, as the storage catalog names them (`net:...`).
    pub boxes: Vec<String>,
    pub sites: Vec<SiteConfig>,
    /// A tunnel on this box carries visitors in and says who each is.
    #[serde(default)]
    pub tunnelled: bool,
}

/// Where the tunnel says a visitor is.
const VISITOR: &str = "cf-connecting-ip";

/// Whose requests these are, for the abuse limits: the tunnel's word only from
/// this machine, where it runs. Else every visitor through it would count as one.
pub fn visitor(peer: SocketAddr, said: Option<&str>) -> SocketAddr {
    match said.and_then(|s| s.parse().ok()) {
        Some(ip) if peer.ip().is_loopback() => SocketAddr::new(ip, 0),
        _ => peer,
    }
}

/// Counts each visitor by [`visitor`]: a layer for a box's own router.
pub async fn through_tunnel(mut request: Request, next: Next) -> Response {
    if let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>().copied() {
        let said = request.headers().get(VISITOR).and_then(|v| v.to_str().ok());
        let who = visitor(peer, said);
        request.extensions_mut().insert(ConnectInfo(who));
    }
    next.run(request).await
}

fn key(hex: &str) -> Result<[u8; 32], String> {
    let mut out = [0; 32];
    hex::decode_to_slice(hex, &mut out).map_err(|_| format!("not a key of 64 hex digits: {hex}"))?;
    Ok(out)
}

/// The boxes, each asked with reads signed by the reader key it is given.
pub fn reading(specs: &[String]) -> Result<Box<AsReader>, String> {
    let boxes: Vec<_> = specs
        .iter()
        .map(|s| parse_spec(s).ok_or_else(|| format!("not a box: {s}")))
        .collect::<Result<_, _>>()?;
    let kept: Mutex<HashMap<[u8; 32], Vec<BoxStore>>> = Mutex::default();
    Ok(Box::new(move |seed| {
        let mut kept = kept.lock().unwrap_or_else(|p| p.into_inner());
        if kept.len() >= KEPT && !kept.contains_key(seed) {
            kept.clear();
        }
        kept.entry(*seed)
            .or_insert_with(|| {
                let signer = Arc::new(FileDeviceKey::from_secret(*seed));
                boxes
                    .iter()
                    .map(|(to, routes)| {
                        let store: Arc<dyn PieceStore> = Arc::new(RemoteStore::new(*to, signer.clone(), routes.clone()));
                        BoxStore { disk: *to, home: None, region: None, store }
                    })
                    .collect()
            })
            .clone()
    }))
}

struct Receiving {
    serving: Arc<Serving>,
    slots: tokio::sync::Semaphore,
}

/// A device's new list (`serving::upload`).
async fn receive(
    State(to): State<Arc<Receiving>>,
    Path(digest): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> StatusCode {
    let host = headers.get(HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let Ok(digest) = key(&digest) else { return StatusCode::NOT_FOUND };
    let Ok(_slot) = to.slots.try_acquire() else { return StatusCode::TOO_MANY_REQUESTS };
    let (serving, asking) = (to.serving.clone(), host.clone());
    // unknown, private and not the current list all answer alike
    let wanted = tokio::task::spawn_blocking(move || serving.wants(&asking, &digest)).await;
    if !matches!(wanted, Ok(true)) {
        return StatusCode::NOT_FOUND;
    }
    let Ok(Ok(body)) = tokio::time::timeout(ARRIVE, axum::body::to_bytes(body, MOST as usize)).await else {
        return StatusCode::BAD_REQUEST;
    };
    let serving = to.serving.clone();
    match tokio::task::spawn_blocking(move || serving.receive(&host, body.into())).await {
        Ok(Ok(true)) => StatusCode::NO_CONTENT,
        Ok(Ok(false)) => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// Serves on `listener` until it fails.
pub async fn run(config: Config, users: Box<dyn Transport>, listener: tokio::net::TcpListener) -> Result<(), String> {
    let users = Arc::new(Users::new(users, key(&config.fleet)?, config.admins.clone()));
    users.set_names_key(Some(key(&config.names_key)?));
    let admins = config.takedown_keys.iter().map(|k| key(k)).collect::<Result<Vec<_>, _>>()?;
    let sites = config
        .sites
        .iter()
        .map(|s| {
            Ok(Site { host: s.host.clone(), member: key(&s.member)?, account: key(&s.account)?, id: key(&s.id)?, cap: s.cap })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let chunks = Arc::new(FromBoxes(reading(&config.boxes)?));
    let serving = Arc::new(Serving::new(users, admins, sites, config.lists.clone()));
    let public = serving.public.clone();
    let receiving = Arc::new(Receiving { serving: serving.clone(), slots: tokio::sync::Semaphore::new(RECEIVING) });
    let taking = axum::Router::new().route(&format!("{UPLOAD}{{digest}}"), axum::routing::put(receive)).with_state(receiving);
    let loading = tokio::spawn(async move {
        loop {
            let serving = serving.clone();
            // reading files and checking signatures
            let _ = tokio::task::spawn_blocking(move || serving.load()).await;
            tokio::time::sleep(LOAD).await;
        }
    });
    let mut routes = taking.merge(public_router(public, chunks));
    if config.tunnelled {
        routes = routes.layer(axum::middleware::from_fn(through_tunnel));
    }
    let app = routes.into_make_service_with_connect_info::<SocketAddr>();
    let served = axum::serve(listener, app).await.map_err(|e| e.to_string());
    loading.abort();
    served
}
