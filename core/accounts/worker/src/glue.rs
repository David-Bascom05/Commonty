// Cloudflare bindings (wrangler.toml): USERS (the Durable Object),
// FLEET_OWNER (the fleet's key, hex: no one's account; every signature names it),
// ADMIN_KEYS (fleet.json's adminKeys, one per line), MAIL (the mail Worker,
// a service binding), NAMES_SEED and USERS_SEED (secrets: the Ed25519 seeds
// the names table and notice requests are signed with; the mail Worker holds
// their public halves as NAMES_KEY and USERS_KEY), LINK_ORIGIN (where invite
// links point). Every request goes to the one object named "users"; what is
// due for the mail Worker is sent after each request and at the alarm.

use crate::mailside::MailSide;
use crate::service::{Service, Writes};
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
        s.set_mail(mail_side(&self.env));
        let mut slot = self.service.borrow_mut();
        if slot.is_none() {
            *slot = Some(s);
        }
        Ok(())
    }

    async fn store(&self, w: Writes) -> Result<()> {
        if !w.put.is_empty() {
            // a plain object: put_multiple would serialise the map as a JS Map,
            // which storage takes without error and stores nothing from
            let obj = js_sys::Object::new();
            for (k, v) in &w.put {
                js_sys::Reflect::set(&obj, &k.as_str().into(), &v.as_str().into())?;
            }
            self.state.storage().put_multiple_raw(obj).await?;
        }
        if !w.delete.is_empty() {
            self.state.storage().delete_multiple(w.delete).await?;
        }
        Ok(())
    }

    // what is due for the mail Worker, sent now; the alarm for what waits
    async fn send_mail(&self) -> Result<()> {
        let Ok(mail) = self.env.service("MAIL") else {
            return Ok(());
        };
        let now = Date::now().as_millis() / 1000;
        let due = {
            let mut slot = self.service.borrow_mut();
            match slot.as_mut() {
                Some(s) => s.mail_due(now, now, &mut rand_core::OsRng),
                None => return Ok(()),
            }
        };
        let mut failed = false;
        for r in due {
            let mut init = RequestInit::new();
            init.with_method(Method::Post);
            let headers = Headers::new();
            headers.set("content-type", "application/json")?;
            init.with_headers(headers);
            init.with_body(Some(r.body.clone().into()));
            let req = Request::new_with_init(&format!("https://mail{}", r.path), &init)?;
            let status = match mail.fetch_request(req).await {
                Ok(a) => a.status_code(),
                Err(_) => 0,
            };
            failed |= status != 200 && status != 409;
            let w = self
                .service
                .borrow_mut()
                .as_mut()
                .map(|s| s.mail_answered(r.target, status, now))
                .unwrap_or_default();
            if let Err(e) = self.store(w).await {
                *self.service.borrow_mut() = None;
                return Err(e);
            }
        }
        let next = self.service.borrow().as_ref().and_then(|s| s.next_mail_at());
        let when = match (next, failed) {
            (_, true) => Some(now + 60),
            (Some(t), _) => Some(t.max(now + 1)),
            (None, _) => None,
        };
        if let Some(t) = when {
            // an offset in milliseconds from now
            self.state.storage().set_alarm((t.saturating_sub(now) * 1000) as i64).await?;
        }
        Ok(())
    }
}

fn seed(env: &Env, name: &str) -> Option<ed25519_dalek::SigningKey> {
    let hexed = env.secret(name).ok()?.to_string();
    let mut k = [0u8; 32];
    hex::decode_to_slice(hexed.trim(), &mut k).ok()?;
    Some(ed25519_dalek::SigningKey::from_bytes(&k))
}

// the mail Worker is asked only when both keys are set
fn mail_side(env: &Env) -> Option<MailSide> {
    Some(MailSide {
        names: seed(env, "NAMES_SEED")?,
        users: seed(env, "USERS_SEED")?,
        link_origin: env
            .var("LINK_ORIGIN")
            .map(|v| v.to_string())
            .unwrap_or_else(|_| "https://commonty.org".into()),
    })
}

impl DurableObject for Users {
    async fn alarm(&self) -> Result<Response> {
        self.load().await?;
        self.send_mail().await?;
        Response::ok("")
    }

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
            s.handle(&method, url.path(), url.query(), &body, now, &mut rng)
        };
        // stored before the answer goes out; if storing fails, memory is
        // dropped and read again from storage
        if let Err(e) = self.store(reply.writes).await {
            *self.service.borrow_mut() = None;
            return Err(e);
        }
        if let Err(e) = self.send_mail().await {
            console_error!("the mail Worker: {e}");
        }
        let headers = Headers::new();
        if url.path() == crate::held::PAGE_PATH {
            for (k, v) in crate::held::PAGE_HEADERS {
                headers.set(k, v)?;
            }
        } else {
            headers.set("content-type", "application/json")?;
        }
        Ok(Response::ok(reply.body)?
            .with_status(reply.status)
            .with_headers(headers))
    }
}
