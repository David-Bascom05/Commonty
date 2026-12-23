// Cloudflare bindings (wrangler.toml): USERS (the Durable Object),
// FLEET_OWNER (the fleet's key, hex: no one's account; every signature names it),
// ADMIN_KEYS (fleet.json's adminKeys, one per line), MAIL (the mail Worker,
// a service binding), NAMES_SEED and USERS_SEED (secrets: the Ed25519 seeds
// the names table and notice requests are signed with; the mail Worker holds
// their public halves as NAMES_KEY and USERS_KEY), TMDB_TOKEN (secret: the
// TMDB read token handed to members' devices), LINK_ORIGIN (where invite
// links point). Every request goes to the one object named "users"; what is
// due for the mail Worker is sent after each request and at the alarm.

use crate::mailside::MailSide;
use crate::service::{Page, Service, Writes};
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

thread_local! {
    static KEPT: RefCell<crate::answers::Kept> = RefCell::new(Default::default());
}

#[event(fetch)]
async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let url = req.url()?;
    let path = url.path().to_string();
    if crate::answers::nothing_here(&path) {
        return Ok(Response::error("not found", 404)?);
    }
    // who is an admin, and how signing in is, are for the other Workers: the
    // public question of status is only whether this one answers
    if (path == "/v1/admins" || path == "/v1/status") && !crate::answers::over_binding(url.host_str()) {
        if path == "/v1/admins" {
            return Ok(Response::error("not found", 404)?);
        }
        let headers = Headers::new();
        headers.set("content-type", "application/json")?;
        return Ok(Response::ok(r#"{"beats":[]}"#)?.with_headers(headers));
    }
    let users = env.durable_object("USERS")?.get_by_name("users")?;
    let method = req.method().to_string();
    if !crate::answers::keepable(&method, &path, url.query()) {
        return users.fetch_with_request(req).await;
    }
    // the public tables: a poll is served from what this isolate kept
    let key = format!("{path}?{}", url.query().unwrap_or(""));
    let now = Date::now().as_millis() / 1000;
    let json = || -> Result<Headers> {
        let h = Headers::new();
        h.set("content-type", "application/json")?;
        Ok(h)
    };
    if let Some(body) = KEPT.with(|k| k.borrow().get(&key, now).map(str::to_string)) {
        return Ok(Response::ok(body)?.with_headers(json()?));
    }
    let mut answer = users.fetch_with_request(req).await?;
    if answer.status_code() != 200 {
        return Ok(answer);
    }
    let body = answer.text().await?;
    KEPT.with(|k| k.borrow_mut().put(key, body.clone(), now));
    Ok(Response::ok(body)?.with_headers(json()?))
}

#[durable_object]
pub struct Users {
    state: State,
    env: Env,
    service: RefCell<Option<Service>>,
    // the status answer, kept a minute: asking often costs nothing
    said: RefCell<Option<(u64, String)>>,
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
        s.set_tmdb(self.env.secret("TMDB_TOKEN").ok().map(|t| t.to_string()));
        s.set_allowance(hex32_of(self.env.secret("ALLOWANCE_SEED").ok().map(|v| v.to_string())), hex32_of(self.env.var("STORAGE_WORKER_KEY").ok().map(|v| v.to_string())));
        s.set_allowance_storage(self.env.var("STORAGE_URL").ok().map(|v| v.to_string()));
        s.set_root_ask(self.env.var("ROOT_ASK").map(|v| v.to_string() == "open").unwrap_or(false));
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

    async fn store(&self, mut w: Writes) -> Result<()> {
        // the keys under each prefix to delete (an expired account's rows),
        // listed first and deleted in the same transaction as the rest
        for prefix in std::mem::take(&mut w.delete_prefix) {
            let mut end = prefix.clone();
            end.push('\u{10ffff}');
            let map = self.state.storage().list_with_options(ListOptions::new().start(&prefix).end(&end)).await?;
            for key in map.keys() {
                if let Some(k) = key?.as_string() {
                    w.delete.push(k);
                }
            }
        }
        // One accepted action is one durable transaction: a crash cannot
        // save half an ordered policy change.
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

    // once a day: the rows of things never saved go (content.rs, sweep)
    async fn sweep(&self, now: u64) -> Result<()> {
        use crate::content::{READERS, REFS, STORED, SWEPT, UNSAVED};
        if !self.service.borrow_mut().as_mut().is_some_and(|s| s.content.look(now)) {
            return Ok(());
        }
        let version = self.env.var("VERSION").map(|v| v.to_string()).unwrap_or_default();
        let stored = self.state.storage().get::<String>(SWEPT).await?;
        match crate::content::sweep_due(stored.as_deref(), &version, now) {
            crate::content::Due::No => return Ok(()),
            crate::content::Due::Later(value) => return self.state.storage().put(SWEPT, value).await,
            crate::content::Due::Now => {}
        }
        // every key, a page at a time: of the values only the lists' are kept
        let mut rows = std::collections::BTreeMap::new();
        for prefix in [STORED, READERS, REFS, UNSAVED] {
            let mut end = prefix.to_string();
            end.push('\u{10ffff}');
            let mut start = prefix.to_string();
            loop {
                let map = self.state.storage().list_with_options(ListOptions::new().start(&start).end(&end).limit(256)).await?;
                let mut got = 0;
                for key in map.keys() {
                    let key = key?;
                    let k = key.as_string().ok_or_else(|| Error::RustError("a key is not text".into()))?;
                    let v = if prefix == UNSAVED { map.get(&key).as_string().unwrap_or_default() } else { String::new() };
                    start = format!("{k}\0");
                    rows.insert(k, v);
                    got += 1;
                }
                if got < 256 {
                    break;
                }
            }
        }
        let (writes, done) = crate::content::sweep(&rows, &version, now);
        console_log!("content sweep: {done:?}");
        if let Some(s) = self.service.borrow_mut().as_mut() {
            s.content.swept(&writes);
        }
        if let Err(e) = self.store(writes).await {
            *self.service.borrow_mut() = None;
            return Err(e);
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
        // the alarm rings for mail waiting and for the next closed account's expiry
        let next = self.service.borrow().as_ref().and_then(|s| match (s.next_mail_at(), s.next_expiry_at()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        });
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

impl Users {
    // a row of nobody's written, read back and removed
    async fn stores(&self) -> bool {
        let storage = self.state.storage();
        let stamp = Date::now().as_millis().to_string();
        let read = async {
            storage.put("status-check", &stamp).await?;
            let got = storage.get::<String>("status-check").await?;
            storage.delete("status-check").await?;
            Ok::<_, Error>(got)
        };
        matches!(read.await, Ok(Some(got)) if got == stamp)
    }

    // GET /v1/status: this service's beat (docs/design/uptime.md)
    async fn status(&self) -> Result<Response> {
        let now = Date::now().as_millis() / 1000;
        let kept = self.said.borrow().as_ref().filter(|(at, _)| now < at + 60).map(|(_, body)| body.clone());
        let body = match kept {
            Some(body) => body,
            None => {
                let loaded = self.load().await.is_ok();
                // a failing check is run once more before it is said
                let stored = self.stores().await || self.stores().await;
                let beat = self.service.borrow_mut().as_mut().map(|s| s.status_beat(stored && loaded, now));
                // not loaded is no beat, which the status page counts as down
                let Some(beat) = beat else {
                    return Response::error("not loaded", 503);
                };
                let body = serde_json::json!({ "beats": [beat] }).to_string();
                *self.said.borrow_mut() = Some((now, body.clone()));
                body
            }
        };
        let headers = Headers::new();
        headers.set("content-type", "application/json")?;
        headers.set("access-control-allow-origin", "*")?;
        Ok(Response::ok(body)?.with_headers(headers))
    }
}

// 64 hex digits, or nothing
fn hex32_of(v: Option<String>) -> Option<[u8; 32]> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(v?.trim(), &mut k).ok()?;
    Some(k)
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
        // closed accounts whose time is up expire even when nobody asks
        let now = Date::now().as_millis() / 1000;
        let expired = self.service.borrow_mut().as_mut().map(|s| s.expire_due(now)).unwrap_or_default();
        if let Err(e) = self.store(expired).await {
            *self.service.borrow_mut() = None;
            return Err(e);
        }
        self.send_mail().await?;
        Response::ok("")
    }

    fn new(state: State, env: Env) -> Self {
        Users {
            state,
            env,
            service: RefCell::new(None),
            said: RefCell::new(None),
        }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let url = req.url()?;
        if url.path() == "/v1/version" {
            // the upload this Durable Object runs, as the deploy named it
            // (deploy.sh waits until it answers the new one)
            return Response::ok(self.env.var("VERSION").map(|v| v.to_string()).unwrap_or_default());
        }
        if url.path() == "/v1/status" && req.method() == Method::Get {
            return self.status().await;
        }
        let began = Date::now().as_millis();
        self.load().await?;
        let method = req.method().to_string();
        let body = if method == "POST" || method == "PUT" {
            req.bytes().await?
        } else {
            Vec::new()
        };
        let now = Date::now().as_millis() / 1000;
        let source = req.headers().get("CF-Connecting-IP").ok().flatten();
        // closed accounts whose time is up expire first, stored on their own
        // before the answer, which may be asked again (closing.rs)
        let expired = self.service.borrow_mut().as_mut().map(|s| s.expire_due(now)).unwrap_or_default();
        if let Err(e) = self.store(expired).await {
            *self.service.borrow_mut() = None;
            return Err(e);
        }
        // an allowance check needs the storage Worker's current boxes list
        let due = self.service.borrow().as_ref().and_then(|s| s.allowance_boxes_due(url.path(), now));
        if let Some(list_url) = due {
            let mut init = RequestInit::new();
            init.with_method(Method::Post).with_body(Some("{}".into()));
            let asked = Request::new_with_init(&list_url, &init)?;
            // through the STORAGE service binding when there is one (a
            // Worker's fetch of another Worker on the same zone may not
            // reach it), else at STORAGE_URL
            let answer = match self.env.service("STORAGE") {
                Ok(storage) => storage.fetch_request(asked).await,
                Err(_) => Fetch::Request(asked).send().await,
            };
            if let Ok(mut answer) = answer {
                if answer.status_code() == 200 {
                    let text = answer.text().await?;
                    if let Some(s) = self.service.borrow_mut().as_mut() {
                        s.set_allowance_boxes(&text, now);
                    }
                }
            }
        }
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
                // a sign-in try is counted once, not again when the answer is asked again
                if tries == 0 {
                    s.handle_from(source.as_deref(), &method, url.path(), url.query(), &body, now, &mut rng)
                } else {
                    s.handle(&method, url.path(), url.query(), &body, now, &mut rng)
                }
            };
            if reply.need.is_empty() && reply.list.is_none() {
                break;
            }
            if tries >= crate::service::MOST_ASKS {
                reply = crate::service::Reply::asked_too_much();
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
                // the guests' rows come with their values: one read for all
                if prefix == crate::guestbook::ROWS {
                    let mut rows = Vec::new();
                    for key in map.keys() {
                        let key = key?;
                        if let (Some(k), Some(v)) = (key.as_string(), map.get(&key).as_string()) {
                            rows.push((k, v));
                        }
                    }
                    if let Some(s) = self.service.borrow_mut().as_mut() {
                        s.guestbook_rows(rows);
                    }
                    continue;
                }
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
        if let Err(e) = self.store(reply.writes).await {
            *self.service.borrow_mut() = None;
            return Err(e);
        }
        if let Err(e) = self.send_mail().await {
            console_error!("the mail Worker: {e}");
        }
        if let Some(s) = self.service.borrow_mut().as_mut() {
            let millis = Date::now().as_millis().saturating_sub(began);
            s.note_request(&method, url.path(), reply.status, millis, now);
        }
        // after the answer's own writes, which the sweep then sees
        if url.path().starts_with("/v1/content/") {
            if let Err(e) = self.sweep(now).await {
                console_error!("the content sweep: {e}");
            }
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
        if let Some(wait) = reply.retry_after {
            headers.set("Retry-After", &wait.to_string())?;
        }
        Ok(Response::ok(body)?
            .with_status(reply.status)
            .with_headers(headers))
    }
}
