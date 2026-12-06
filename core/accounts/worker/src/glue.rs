// Cloudflare bindings (wrangler.toml): USERS (the Durable Object),
// FLEET_OWNER (the fleet's key, hex: no one's account; every signature names it),
// ADMIN_KEYS (fleet.json's adminKeys, one per line), MAIL (the mail Worker,
// a service binding), NAMES_SEED and USERS_SEED (secrets: the Ed25519 seeds
// the names table and notice requests are signed with; the mail Worker holds
// their public halves as NAMES_KEY and USERS_KEY), LINK_ORIGIN (where invite
// links point). Every request goes to the one object named "users"; what is
// due for the mail Worker is sent after each request and at the alarm.

use crate::mailside::MailSide;
use crate::service::{Page, Service, Writes};
use std::cell::RefCell;
use worker::*;
use futures_util::StreamExt;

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
        // everything but access records' changes, which sort last ("~a:")
        // and are read a page at a time when asked for
        let map = self.state.storage().list_with_options(ListOptions::new().end("~")).await?;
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
        if let Ok(value) = self.env.var("CONTROL_PUBLIC_KEY") {
            let mut key = [0u8;32];
            if hex::decode_to_slice(value.to_string().trim(), &mut key).is_ok() { s.set_quota_controller(key); }
        }
        let mut slot = self.service.borrow_mut();
        if slot.is_none() {
            *slot = Some(s);
        }
        Ok(())
    }

    // a page of an access record's changes, from storage
    async fn page(&self, p: &Page) -> Result<String> {
        let map = self
            .state
            .storage()
            .list_with_options(ListOptions::new().start(&p.start).end(&p.end))
            .await?;
        let mut changes = Vec::new();
        for key in map.keys() {
            let key = key?;
            if let Some(v) = map.get(&key).as_string() {
                if let Ok(c) = serde_json::from_str::<serde_json::Value>(&v) {
                    changes.push(c);
                }
            }
        }
        Ok(serde_json::json!({ "record": p.record, "count": p.count, "changes": changes }).to_string())
    }

    async fn store(&self, w: Writes) -> Result<()> {
        // Arm retry before committing the outbox, so a crash immediately after
        // storage commit cannot strand a revocation until another request.
        if w.put.contains_key(crate::admission::NOTIFY) {
            self.state.storage().set_alarm(5000i64).await?;
        }
        // One accepted action is one durable transaction even when it spends
        // more than 128 blind tokens. A crash cannot save signatures/spends
        // without their counter/reservation, or half an ordered policy change.
        self.state.storage().transaction(move |transaction| async move {
            // put_multiple serializes dynamic Rust maps as JS Map, which the
            // API does not interpret as own properties. Individual puts keep
            // that representation unambiguous inside the shared transaction.
            for (key, value) in w.put {
                transaction.put(&key, value).await?;
            }
            for chunk in w.delete.chunks(128) { transaction.delete_multiple(chunk.to_vec()).await?; }
            Ok(())
        }).await
    }

    async fn notify_control(&self) -> Result<()> {
        let Some(revision) = self.state.storage().get::<String>(crate::admission::NOTIFY).await? else { return Ok(()); };
        let delivered = async {
            // Cross-script Durable Object binding, not a public Worker route.
            // This hint conveys no authority: control fetches/verifies its own
            // fresh signed complete lifecycle snapshot before reconciliation.
            let stub = self.env.durable_object("CONTROL_V2")?.get_by_name("fleet")?;
            let mut init = RequestInit::new(); init.with_method(Method::Post);
            let request = Request::new_with_init("https://control/v2/authority-changed", &init)?;
            let response = stub.fetch_with_request(request).await?;
            Ok::<bool, Error>(response.status_code() == 200)
        }.await;
        if matches!(delivered, Ok(true)) {
            self.state.storage().transaction(move |transaction| async move {
                // Another request may have committed a newer ban while the
                // control request awaited. Never acknowledge that newer work.
                let rows = transaction.get_multiple(vec![crate::admission::NOTIFY]).await?;
                let current = rows.get(&crate::admission::NOTIFY.into()).as_string();
                if current.as_deref() == Some(revision.as_str()) { transaction.delete(crate::admission::NOTIFY).await?; }
                Ok(())
            }).await?;
        }
        if self.state.storage().get::<String>(crate::admission::NOTIFY).await?.is_some() {
            self.state.storage().set_alarm(5000i64).await?;
        }
        if let Err(error) = delivered { console_error!("controller reconciliation pending: {error}"); }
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
        let mail = self.send_mail().await;
        self.notify_control().await?;
        mail?;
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
            if url.path().starts_with("/v1/fleet/") {
                let limit = if url.path().starts_with("/v1/fleet/quota/") { crate::quota::REQUEST_MAX } else { crate::admission::REQUEST_MAX };
                if req.headers().get("content-length")?.is_some_and(|n| n.parse::<u64>().map_or(true, |n| n > limit as u64)) {
                    return Response::error("fleet request exceeds bounded capacity", 413);
                }
                let mut body = Vec::new(); let mut stream = req.stream()?;
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk?;
                    if chunk.len() > limit.saturating_sub(body.len()) { return Response::error("fleet request exceeds bounded capacity", 413); }
                    body.extend_from_slice(&chunk);
                }
                body
            } else { req.bytes().await? }
        } else {
            Vec::new()
        };
        let now = Date::now().as_millis() / 1000;
        let mut rng = rand_core::OsRng;
        // an answer may first ask for what a cold start does not load (an
        // access record's snapshot, a listing): read, handed over, asked again
        let mut reply;
        let mut tries = 0;
        loop {
            reply = {
                let mut slot = self.service.borrow_mut();
                let s = slot
                    .as_mut()
                    .ok_or_else(|| Error::RustError("not loaded".into()))?;
                s.handle(&method, url.path(), url.query(), &body, now, &mut rng)
            };
            if reply.need.is_empty() && reply.list.is_none() {
                break;
            }
            if tries >= 3 {
                reply = crate::service::Reply::error(503, "busy: try again");
                break;
            }
            tries += 1;
            for k in std::mem::take(&mut reply.need) {
                // a read that fails is an error, never a value that is not there
                let v: Option<String> = self.state.storage().get::<String>(&k).await?;
                if let Some(s) = self.service.borrow_mut().as_mut() {
                    s.supply(&k, v);
                }
            }
            if let Some(prefix) = reply.list.take() {
                let mut end = prefix.clone();
                end.push('\u{10ffff}');
                let map = self.state.storage().list_with_options(ListOptions::new().start(&prefix).end(&end)).await?;
                let mut keys = Vec::new();
                for key in map.keys() {
                    if let Some(k) = key?.as_string() {
                        keys.push(k);
                    }
                }
                if let Some(s) = self.service.borrow_mut().as_mut() {
                    s.supply_list(&prefix, keys);
                }
            }
        }
        // stored before the answer goes out; if storing fails, memory is
        // dropped and read again from storage
        // A controller refresh calls back into our lifecycle/checkpoint read
        // routes. Those reads must not synchronously notify the controller
        // again, which would recursively wait on its own refresh. Their rare
        // bookkeeping writes still arm the durable retry alarm in store().
        let notify = reply.writes.put.contains_key(crate::admission::NOTIFY)
            && matches!(url.path(), "/v1/batch" | "/v1/fleet/apply" | "/v1/fleet/epoch");
        if let Err(e) = self.store(reply.writes).await {
            *self.service.borrow_mut() = None;
            return Err(e);
        }
        if let Err(e) = self.send_mail().await {
            console_error!("the mail Worker: {e}");
        }
        if notify {
            if let Err(e) = self.notify_control().await { console_error!("controller notification: {e}"); }
        }
        let body = match &reply.page {
            Some(p) => self.page(p).await?,
            None => reply.body,
        };
        let headers = Headers::new();
        if url.path() == crate::held::PAGE_PATH {
            for (k, v) in crate::held::PAGE_HEADERS {
                headers.set(k, v)?;
            }
        } else {
            headers.set("content-type", "application/json")?;
        }
        Ok(Response::ok(body)?
            .with_status(reply.status)
            .with_headers(headers))
    }
}
