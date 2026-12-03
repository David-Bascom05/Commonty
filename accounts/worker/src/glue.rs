// Cloudflare bindings: NAMES (the Durable Object), FLEET_OWNER (the fleet
// owner's Ed25519 public key, hex). Every request goes to the one object
// named "names"; it serves the log and takes signed requests.

use crate::service::{route, Route, Service};
use crate::wire::Kind;
use std::cell::RefCell;
use worker::*;

fn owner(env: &Env) -> Result<[u8; 32]> {
    let hexed = env.var("FLEET_OWNER")?.to_string();
    let mut k = [0u8; 32];
    hex::decode_to_slice(hexed.trim(), &mut k)
        .map_err(|_| Error::RustError("FLEET_OWNER is not 32 bytes of hex".into()))?;
    Ok(k)
}

fn record_key(index: u64) -> String {
    // fixed width, so the storage's key order is the log's order
    format!("e:{index:020}")
}

#[event(fetch)]
async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    env.durable_object("NAMES")?
        .get_by_name("names")?
        .fetch_with_request(req)
        .await
}

#[durable_object]
pub struct Names {
    state: State,
    env: Env,
    service: RefCell<Option<Service>>,
}

impl Names {
    async fn load(&self) -> Result<()> {
        if self.service.borrow().is_some() {
            return Ok(());
        }
        let owner = owner(&self.env)?;
        let map = self
            .state
            .storage()
            .list_with_options(ListOptions::new().prefix("e:"))
            .await?;
        let mut records = Vec::new();
        for v in map.values() {
            let text = v?
                .as_string()
                .ok_or_else(|| Error::RustError("record is not text".into()))?;
            records.push(serde_json::from_str(&text).map_err(|e| Error::RustError(e.to_string()))?);
        }
        let s = Service::restore(owner, records).map_err(|f| Error::RustError(f.message()))?;
        let mut slot = self.service.borrow_mut();
        if slot.is_none() {
            *slot = Some(s);
        }
        Ok(())
    }

    async fn submit(&self, kind: Kind, body: Vec<u8>) -> Result<Response> {
        let prepared = {
            let slot = self.service.borrow();
            let s = slot
                .as_ref()
                .ok_or_else(|| Error::RustError("not loaded".into()))?;
            s.prepare(kind, &body, Date::now().as_millis() / 1000)
        };
        let p = match prepared {
            Ok(p) => p,
            Err(f) => return Response::error(f.message(), f.status()),
        };
        let text = serde_json::to_string(&p.record).map_err(|e| Error::RustError(e.to_string()))?;
        // stored before it is taken in: a failed write leaves the state as it was
        self.state
            .storage()
            .put(&record_key(p.record.index), text)
            .await?;
        let record = p.record.clone();
        let committed = self
            .service
            .borrow_mut()
            .as_mut()
            .ok_or_else(|| Error::RustError("not loaded".into()))?
            .commit(p);
        match committed {
            Ok(()) => Response::from_json(&record),
            Err(f) => Response::error(f.message(), f.status()),
        }
    }
}

impl DurableObject for Names {
    fn new(state: State, env: Env) -> Self {
        Names {
            state,
            env,
            service: RefCell::new(None),
        }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let url = req.url()?;
        let r = route(req.method().as_ref(), url.path(), url.query());
        if matches!(r, Route::NotFound) {
            return Response::error("not found", 404);
        }
        if matches!(r, Route::Method) {
            return Response::error("method not allowed", 405);
        }
        self.load().await?;
        match r {
            Route::Submit(kind) => {
                let body = req.bytes().await?;
                self.submit(kind, body).await
            }
            Route::Log { from, limit } => {
                let slot = self.service.borrow();
                let s = slot
                    .as_ref()
                    .ok_or_else(|| Error::RustError("not loaded".into()))?;
                Response::from_json(&s.page(from, limit))
            }
            _ => Response::error("not found", 404),
        }
    }
}
