// Cloudflare bindings (wrangler.toml): USERS (the Durable Object),
// FLEET_OWNER (the fleet owner's account key, hex: their storage owner key),
// ADMIN_KEYS (fleet.json's adminKeys, one per line), OUTBOX_TOKEN (a secret
// the mail side shows to read the outbox), MAIL_HOOK (optional: the mail
// Worker, as a service binding, handed each new email at once). Every request
// goes to the one object named "users".

use crate::service::{Event, Service, Writes};
use std::cell::RefCell;
use worker::*;

fn owner(env: &Env) -> Result<[u8; 32]> {
    let hexed = env.var("FLEET_OWNER")?.to_string();
    let mut k = [0u8; 32];
    hex::decode_to_slice(hexed.trim(), &mut k)
        .map_err(|_| Error::RustError("FLEET_OWNER is not 32 bytes of hex".into()))?;
    Ok(k)
}

fn admins(env: &Env) -> Vec<String> {
    env.var("ADMIN_KEYS")
        .map(|v| v.to_string())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

#[event(fetch)]
async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    env.durable_object("USERS")?
        .get_by_name("users")?
        .fetch_with_request(req)
        .await
}

#[durable_object]
pub struct Users {
    state: State,
    env: Env,
    service: RefCell<Option<Service>>,
}

impl Users {
    async fn load(&self) -> Result<()> {
        if self.service.borrow().is_some() {
            return Ok(());
        }
        let map = self.state.storage().list().await?;
        let mut stored = Vec::new();
        for key in map.keys() {
            let key = key?
                .as_string()
                .ok_or_else(|| Error::RustError("a key is not text".into()))?;
            let value = map
                .get(&key.clone().into())
                .as_string()
                .ok_or_else(|| Error::RustError("a value is not text".into()))?;
            stored.push((key, value));
        }
        let mut s = Service::restore(owner(&self.env)?, admins(&self.env), stored)
            .map_err(|f| Error::RustError(f.message()))?;
        s.set_outbox_token(self.env.secret("OUTBOX_TOKEN").ok().map(|t| t.to_string()));
        let mut slot = self.service.borrow_mut();
        if slot.is_none() {
            *slot = Some(s);
        }
        Ok(())
    }

    async fn store(&self, w: Writes) -> Result<()> {
        if !w.put.is_empty() {
            self.state.storage().put_multiple(w.put).await?;
        }
        if !w.delete.is_empty() {
            self.state.storage().delete_multiple(w.delete).await?;
        }
        Ok(())
    }

    // each new email straight to the mail Worker when it is bound; what it
    // takes leaves the outbox, the rest waits there for it to read
    async fn hand_over(&self, events: Vec<Event>) {
        let Ok(mail) = self.env.service("MAIL_HOOK") else {
            return;
        };
        for e in events {
            let mut init = RequestInit::new();
            init.with_method(Method::Post);
            let headers = Headers::new();
            let _ = headers.set("content-type", "application/json");
            init.with_headers(headers);
            init.with_body(Some(serde_json::to_string(&e).unwrap_or_default().into()));
            let Ok(req) = Request::new_with_init("https://mail/hook/users", &init) else {
                continue;
            };
            match mail.fetch_request(req).await {
                Ok(r) if r.status_code() == 200 => {
                    let w = self
                        .service
                        .borrow_mut()
                        .as_mut()
                        .map(|s| s.ack_one(e.n))
                        .unwrap_or_default();
                    if self.store(w).await.is_err() {
                        *self.service.borrow_mut() = None;
                    }
                }
                _ => {}
            }
        }
    }
}

impl DurableObject for Users {
    fn new(state: State, env: Env) -> Self {
        Users {
            state,
            env,
            service: RefCell::new(None),
        }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        self.load().await?;
        let url = req.url()?;
        let method = req.method().to_string();
        let auth = req.headers().get("authorization")?;
        let body = if method == "POST" || method == "PUT" {
            req.bytes().await?
        } else {
            Vec::new()
        };
        let now = Date::now().as_millis() / 1000;
        let mut rng = rand_core::OsRng;
        let reply = {
            let mut slot = self.service.borrow_mut();
            let s = slot
                .as_mut()
                .ok_or_else(|| Error::RustError("not loaded".into()))?;
            s.handle(&method, url.path(), url.query(), auth.as_deref(), &body, now, &mut rng)
        };
        // stored before the answer goes out; if storing fails, memory is
        // dropped and read again from storage
        if let Err(e) = self.store(reply.writes).await {
            *self.service.borrow_mut() = None;
            return Err(e);
        }
        if !reply.events.is_empty() {
            self.hand_over(reply.events).await;
        }
        let headers = Headers::new();
        headers.set("content-type", "application/json")?;
        Ok(Response::ok(reply.body)?
            .with_status(reply.status)
            .with_headers(headers))
    }
}
