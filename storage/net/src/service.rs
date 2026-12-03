use crate::arbiter::Worker;
use crate::config::{place_for, place_id, BoxConfig};
use crate::remote::{RemoteStore, Route};
use crate::server::PieceServer;
use crate::wire::{hex, now, Key, MOST_FRAME};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::routing::{get, post};
use axum::Router;
use commonty_storage::boxes::PieceStore;
use commonty_storage::repair::{run_box, Arbiter, Fleet, Helpers, LocalArbiter, Report, Throttle};
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

pub const RELAY_CONTEXT: &str = "commonty relay connect v1\n";

pub fn http(server: Arc<PieceServer>) -> Router {
    Router::new()
        .route(
            "/v1",
            post(
                |State(s): State<Arc<PieceServer>>, body: Bytes| async move {
                    tokio::task::spawn_blocking(move || s.handle(&body))
                        .await
                        .unwrap_or_default()
                },
            ),
        )
        .route(
            "/v1/key",
            get(|State(s): State<Arc<PieceServer>>| async move { hex(&s.key()) }),
        )
        .layer(DefaultBodyLimit::max(MOST_FRAME))
        .with_state(server)
}

// The relay leg: the box dials out (it is behind a home router), proves its
// key, and answers what comes down the socket. A frame is a 4-byte id and the
// request; the answer goes back under the same id.
pub async fn relay(server: Arc<PieceServer>, key: SigningKey, base: String) {
    let mut wait = 1;
    loop {
        match relay_once(&server, &key, &base).await {
            Ok(()) => wait = 1,
            Err(e) => {
                eprintln!("relay: {e}");
                wait = (wait * 2).min(60);
            }
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

pub fn connect_url(key: &SigningKey, base: &str, at: u64) -> String {
    let me = hex(&key.verifying_key().to_bytes());
    let sig = key.sign(format!("{RELAY_CONTEXT}{me}\n{at}").as_bytes());
    let ws = base
        .trim_end_matches('/')
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    format!(
        "{ws}/relay/connect?box={me}&at={at}&sig={}",
        hex(&sig.to_bytes())
    )
}

async fn relay_once(server: &Arc<PieceServer>, key: &SigningKey, base: &str) -> Result<(), String> {
    let url = connect_url(key, base, now());
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MOST_FRAME + 64))
        .max_frame_size(Some(MOST_FRAME + 64));
    let (ws, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), false)
        .await
        .map_err(|e| e.to_string())?;
    eprintln!("relay: connected to {base}");
    let (mut tx, mut rx) = ws.split();
    let (out, mut outq) = tokio::sync::mpsc::channel::<Message>(16);
    let writer = tokio::spawn(async move {
        while let Some(m) = outq.recv().await {
            if tx.send(m).await.is_err() {
                break;
            }
        }
    });
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    let result = loop {
        tokio::select! {
            _ = ping.tick() => {
                if out.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break Err("closed".to_string());
                }
            }
            m = rx.next() => match m {
                Some(Ok(Message::Binary(data))) if data.len() > 4 => {
                    let s = server.clone();
                    let out = out.clone();
                    tokio::spawn(async move {
                        let id = data.slice(..4);
                        let frame = data.slice(4..);
                        let answer = tokio::task::spawn_blocking(move || s.handle(&frame))
                            .await
                            .unwrap_or_default();
                        let mut msg = id.to_vec();
                        msg.extend_from_slice(&answer);
                        let _ = out.send(Message::Binary(msg.into())).await;
                    });
                }
                Some(Ok(Message::Close(_))) | None => break Ok(()),
                Some(Ok(_)) => {}
                Some(Err(e)) => break Err(e.to_string()),
            }
        }
    };
    writer.abort();
    result
}

// A box's own repair: its piece store, the other boxes through the network,
// and the Worker's leases.
pub struct Repairer {
    pub cfg: BoxConfig,
    pub owner: Key,
    pub stores: Vec<Arc<dyn PieceStore>>,
    pub places: Vec<commonty_storage_core::place::Place>,
    pub arbiter: Arc<dyn Arbiter>,
    pub worker: Option<Worker>,
    // repair's share of the home connection (cfg.repair_rate)
    pub throttle: Throttle,
    started: u64,
    seen: Mutex<HashMap<u64, u64>>,
}

impl Repairer {
    pub fn new(
        cfg: &BoxConfig,
        key: &SigningKey,
        local: Arc<dyn PieceStore>,
    ) -> Result<Repairer, commonty_storage::Error> {
        let me = key.verifying_key().to_bytes();
        let mut stores: Vec<Arc<dyn PieceStore>> = vec![local];
        let mut places = vec![cfg.place(&me)];
        for p in &cfg.peers {
            let pk = p.key()?;
            let mut routes: Vec<Route> = p.addrs.iter().cloned().map(Route::Direct).collect();
            if let Some(r) = &cfg.relay {
                routes.push(Route::Relay(r.clone()));
            }
            stores.push(Arc::new(RemoteStore::new(pk, key.clone(), routes)));
            places.push(place_for(&pk, &p.region, &p.home, &p.name));
        }
        let receipts = cfg.worker_key()?;
        let worker_for = |k: &SigningKey| {
            cfg.worker.as_ref().map(|w| {
                let mut w = Worker::new(w, k.clone());
                w.receipts = receipts;
                w
            })
        };
        let arbiter: Arc<dyn Arbiter> = match worker_for(key) {
            Some(w) => Arc::new(w),
            None => Arc::new(LocalArbiter::new()?),
        };
        Ok(Repairer {
            cfg: cfg.clone(),
            owner: cfg.owner_key()?,
            stores,
            places,
            arbiter,
            worker: worker_for(key),
            throttle: Throttle::new(cfg.repair_rate),
            started: now(),
            seen: Mutex::new(HashMap::new()),
        })
    }

    pub fn my_place(&self) -> u64 {
        self.places[0].id
    }

    // which boxes answer, and with how much room, asked all at once
    pub fn fleet(&self) -> Fleet {
        let free: Vec<Option<u64>> = std::thread::scope(|s| {
            let asks: Vec<_> = self
                .stores
                .iter()
                .map(|st| s.spawn(move || st.free().ok()))
                .collect();
            asks.into_iter().map(|a| a.join().ok().flatten()).collect()
        });
        let t = now();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut places = self.places.clone();
        for (p, f) in places.iter_mut().zip(&free) {
            p.up = f.is_some();
            p.free = f.unwrap_or(0);
            if p.up {
                seen.insert(p.id, t);
            }
        }
        Fleet {
            places,
            stores: self.stores.iter().cloned().map(Some).collect(),
        }
    }

    pub fn round(&self) -> Report {
        let fleet = self.fleet();
        let t = now();
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let scale = self.cfg.time_scale.max(1);
        let started = self.started;
        let silence = |place: u64| -> u64 {
            let last = seen.get(&place).copied().unwrap_or(started);
            t.saturating_sub(last).saturating_mul(scale)
        };
        let helpers = Helpers {
            arbiter: self.arbiter.as_ref(),
            throttle: &self.throttle,
            now: t,
        };
        let r = run_box(&fleet, 0, &self.owner, &silence, &helpers);
        if let Some(w) = &self.worker {
            if let Err(e) = w.report(&r) {
                eprintln!("repair: report not taken: {e}");
            }
        }
        r
    }
}

pub fn describe(r: &Report) -> String {
    format!(
        "{} stripe(s): rebuilt {}, removed {}, bad {}, waiting {}, stuck {}, no room {}, lease refused {}",
        r.stripes, r.rebuilt, r.removed, r.bad_pieces, r.waiting, r.stuck, r.no_room, r.lease_refused
    )
}

pub fn my_place(key: &SigningKey) -> u64 {
    place_id(&key.verifying_key().to_bytes())
}
