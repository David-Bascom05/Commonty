//! Enabled version-two durable Worker adapter. No external IO occurs between
//! reading normalized state and publishing its new manifest.
use crate::{
    authority::ClientRequest,
    deployment::Deployment,
    durable::{self, Store},
    engine::Engine,
    wire::{Envelope, MAX_WIRE},
};
use futures_util::StreamExt;
use worker::*;
fn fault(e: impl ToString) -> Error {
    Error::RustError(e.to_string())
}
struct SqlStore<'a>(&'a State);
#[derive(serde::Deserialize)]
struct TextRow {
    value: String,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Connection {
    box_id: u64,
    epoch: u64,
    sequence: u64,
    seen: u64,
}
impl SqlStore<'_> {
    fn initialize(&self) -> Result<()> {
        let sql = self.0.storage().sql();
        sql.exec(
            "CREATE TABLE IF NOT EXISTS objects(hash TEXT PRIMARY KEY, value TEXT NOT NULL)",
            None,
        )?;
        sql.exec("CREATE TABLE IF NOT EXISTS manifest(id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)", None)?;
        Ok(())
    }
    fn gc(&self) -> Result<()> {
        // Only after publication. All reachable records are explicit hashes in
        // the manifest, including metadata and outbox rows.
        self.0.storage().sql().exec("DELETE FROM objects WHERE hash NOT IN (SELECT atom FROM json_tree((SELECT value FROM manifest WHERE id=1)) WHERE type='text')", None)?;
        Ok(())
    }
}
impl Store for SqlStore<'_> {
    fn root(&self) -> std::result::Result<Option<String>, String> {
        self.0
            .storage()
            .sql()
            .exec("SELECT value FROM manifest WHERE id=1", None)
            .map_err(|e| e.to_string())?
            .to_array::<TextRow>()
            .map(|r| r.first().map(|r| r.value.clone()))
            .map_err(|e| e.to_string())
    }
    fn read(&self, hash: &str) -> std::result::Result<Option<String>, String> {
        self.0
            .storage()
            .sql()
            .exec(
                "SELECT value FROM objects WHERE hash=?",
                Some(vec![hash.into()]),
            )
            .map_err(|e| e.to_string())?
            .to_array::<TextRow>()
            .map(|r| r.first().map(|r| r.value.clone()))
            .map_err(|e| e.to_string())
    }
    fn stage(&mut self, hash: &str, value: &str) -> std::result::Result<(), String> {
        self.0
            .storage()
            .sql()
            .exec(
                "INSERT OR IGNORE INTO objects(hash,value) VALUES(?,?)",
                Some(vec![hash.into(), value.into()]),
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn publish(&mut self, manifest: &str) -> std::result::Result<(), String> {
        self.0.storage().sql().exec("INSERT INTO manifest(id,value) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET value=excluded.value", Some(vec![manifest.into()])).map_err(|e| e.to_string())?;
        Ok(())
    }
}
#[durable_object]
pub struct ControllerV2 {
    state: State,
    env: Env,
    accounts: std::cell::RefCell<Option<commonty_accounts_worker::fleet::AuthorityCache>>,
}
impl ControllerV2 {
    fn config(&self) -> Result<Deployment> {
        serde_json::from_str(&self.env.var("DEPLOYMENT_V2")?.to_string()).map_err(fault)
    }
    fn signer(&self) -> Result<ed25519_dalek::SigningKey> {
        let seed = crate::authority::key(&self.env.secret("CONTROLLER_SEED")?.to_string())
            .map_err(fault)?;
        Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
    }
    fn load(&self, config: &Deployment, now: u64) -> Result<Engine> {
        let store = SqlStore(&self.state);
        store.initialize()?;
        let mut engine = match durable::load(&store).map_err(fault)? {
            Some(engine) => {
                if engine.state.epoch != config.control.epoch {
                    return Err(fault("explicit authenticated epoch recovery required"));
                }
                engine
            }
            None => config.initialize(now).map_err(fault)?,
        };
        for socket in self.state.get_websockets() {
            if let Some(connection) = socket.deserialize_attachment::<Connection>()? {
                if let Some(node) = engine.state.nodes.get_mut(&connection.box_id) {
                    if node.epoch == connection.epoch {
                        node.seen = node.seen.max(connection.seen);
                        node.sequence = node.sequence.max(connection.sequence);
                    }
                }
            }
        }
        Ok(engine)
    }
    fn save(&self, engine: &Engine) -> Result<()> {
        let mut store = SqlStore(&self.state);
        durable::save(&mut store, engine).map_err(fault)?;
        store.gc()
    }
    async fn report(&self, bytes: &[u8], attached: Option<(u64, u64)>) -> Result<Envelope> {
        if bytes.len() > MAX_WIRE {
            return Err(fault("report bounds"));
        }
        let req: Envelope = serde_json::from_slice(bytes).map_err(fault)?;
        if attached.is_some_and(|identity| identity != (req.sender, req.epoch)) {
            return Err(fault("socket identity changed"));
        }
        let config = self.config()?;
        let signer = self.signer()?;
        let now = Date::now().as_millis() / 1000;
        let before = self.load(&config, now)?;
        let node = before
            .state
            .nodes
            .get(&req.sender)
            .ok_or_else(|| fault("unknown box identity"))?;
        req.verify(&node.key, &config.control.fleet, "control-v2", now)
            .map_err(fault)?;
        if req.epoch != node.epoch {
            return Err(fault("box epoch changed"));
        }
        // During an authority outage reports still acknowledge existing work.
        // The persisted expiry prevents fresh placement once the cache lapses.
        let _ = self.refresh_lifecycle(false).await;
        let now = Date::now().as_millis() / 1000;
        let mut engine = self.load(&config, now)?;
        let reply = engine
            .report(&config.control, &req, now, &signer)
            .map_err(fault)?;
        self.save(&engine)?;
        Ok(reply)
    }
    async fn arm(&self) -> Result<()> {
        self.state
            .storage()
            .set_alarm(std::time::Duration::from_secs(30))
            .await
    }
    async fn refresh_lifecycle(&self, force: bool) -> Result<()> {
        let config = self.config()?;
        let signer = self.signer()?;
        let now = Date::now().as_millis() / 1000;
        let mut engine = self.load(&config, now)?;
        if !force && engine.state.authority_until > now.saturating_add(5) {
            return Ok(());
        }
        let challenge = engine
            .challenges
            .issue(
                &config.control.controller,
                &config.control.fleet,
                now,
                &signer,
            )
            .map_err(fault)?;
        self.save(&engine)?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post).with_body(Some(serde_json::to_string(&serde_json::json!({"nonce":crate::authority::key(&challenge.nonce).map_err(fault)?})).map_err(fault)?.into()));
        let service = self.env.service("USERS")?;
        let work = Box::pin(service.fetch("https://users/v1/fleet/lifecycle", Some(init)));
        let timeout = Box::pin(Delay::from(std::time::Duration::from_secs(5)));
        let mut response = match futures_util::future::select(work, timeout).await {
            futures_util::future::Either::Left((r, _)) => r?,
            futures_util::future::Either::Right((_, _)) => {
                return Err(fault("lifecycle authority timed out"));
            }
        };
        if response.status_code() != 200 {
            return Err(fault("current lifecycle unavailable"));
        }
        let bytes = bounded_body(&mut response, 2 * 1024 * 1024).await?;
        let snapshot = serde_json::from_slice(&bytes).map_err(fault)?;
        let now = Date::now().as_millis() / 1000;
        let mut current = self.load(&config, now)?;
        current
            .lifecycle(&config.control, &snapshot, &challenge.nonce, now)
            .map_err(fault)?;
        self.save(&current)
    }
    async fn register(&self, request: &ClientRequest, home: &str) -> Result<Envelope> {
        let config = self.config()?;
        request
            .verify(&config.control.fleet, Date::now().as_millis() / 1000)
            .map_err(fault)?;
        self.refresh_lifecycle(true).await?;
        let registration: crate::enrollment::Registration =
            serde_json::from_str(&request.payload).map_err(fault)?;
        let proof = &registration.authority;
        if hex::encode(proof.subject) != request.subject
            || hex::encode(proof.nonce) != request.nonce
            || hex::encode(proof.scope) != registration.metadata.scope().map_err(fault)?
        {
            return Err(fault("box receipt request scope"));
        }
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_body(Some(serde_json::to_string(proof).map_err(fault)?.into()));
        let mut response = self
            .env
            .service("USERS")?
            .fetch("https://users/v1/fleet/box-authorize", Some(init))
            .await?;
        if response.status_code() != 200 {
            return Err(fault("current box enrollment refused"));
        }
        let receipt =
            serde_json::from_slice(&bounded_body(&mut response, 16384).await?).map_err(fault)?;
        let now = Date::now().as_millis() / 1000;
        let signer = self.signer()?;
        let mut engine = self.load(&config, now)?;
        let reply = engine
            .register(&config, request, &receipt, home, now, &signer)
            .map_err(fault)?;
        self.save(&engine)?;
        Ok(reply)
    }
    async fn resource_admin(&self, request: &ClientRequest) -> Result<Envelope> {
        use commonty_accounts_worker::{
            fleet::{AuthorityCache, Checkpoint},
            wire::Record,
        };
        let config = self.config()?;
        let signer = self.signer()?;
        let now = Date::now().as_millis() / 1000;
        request.verify(&config.control.fleet, now).map_err(fault)?;
        let snapshot = self.load(&config, now)?;
        let challenge = snapshot
            .challenges
            .pending
            .get(&request.nonce)
            .ok_or_else(|| fault("admin challenge absent"))?;
        if challenge.subject != request.subject || challenge.expires <= now {
            return Err(fault("admin challenge scope"));
        }
        let mut cache = match self.accounts.borrow_mut().take() {
            Some(cache) => cache,
            None => {
                let mut cache = AuthorityCache::new(
                    crate::authority::key(&config.control.fleet).map_err(fault)?,
                    config.release_keys.clone(),
                    crate::authority::key(&config.control.authority).map_err(fault)?,
                );
                cache
                    .pin(snapshot.accounts_count, snapshot.accounts_head)
                    .map_err(fault)?;
                cache
            }
        };
        let users = self.env.service("USERS")?;
        let nonce = crate::authority::key(&request.nonce).map_err(fault)?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post).with_body(Some(
            serde_json::to_string(&serde_json::json!({"nonce":nonce}))
                .map_err(fault)?
                .into(),
        ));
        let mut response = users
            .fetch("https://users/v1/fleet/checkpoint", Some(init))
            .await?;
        if response.status_code() != 200 {
            return Err(fault("fresh accounts checkpoint unavailable"));
        }
        let checkpoint: Checkpoint =
            serde_json::from_slice(&bounded_body(&mut response, 4096).await?).map_err(fault)?;
        #[derive(serde::Deserialize)]
        struct Page {
            entries: Vec<Record>,
        }
        // Every page is signature/rule checked. A hibernation cold start replays
        // the prefix and checks its persisted pin before any privileged action.
        while cache.count() < checkpoint.count {
            let limit = (checkpoint.count - cache.count()).min(128);
            let mut response = users
                .fetch(
                    format!("https://users/v1/log?from={}&limit={limit}", cache.count()),
                    None,
                )
                .await?;
            if response.status_code() != 200 {
                return Err(fault("accounts history unavailable"));
            }
            let bytes = bounded_body(&mut response, 2 * 1024 * 1024).await?;
            let page: Page = serde_json::from_slice(&bytes).map_err(fault)?;
            if page.entries.is_empty() || page.entries.len() > limit as usize {
                return Err(fault("accounts page bounds"));
            }
            cache.append(&page.entries).map_err(fault)?;
        }
        // Reload after IO: a concurrent operation may have consumed the nonce,
        // revoked authority, advanced its floor, or changed a resource hold.
        let now = Date::now().as_millis() / 1000;
        let mut current = self.load(&config, now)?;
        let checked = cache
            .finish(&checkpoint, &nonce, now, current.accounts_count)
            .map_err(fault)?;
        let reply = current
            .resource_admin(&config.control, request, checked, &checkpoint, now, &signer)
            .map_err(fault)?;
        self.save(&current)?;
        *self.accounts.borrow_mut() = Some(cache);
        Ok(reply)
    }
    async fn probe_ready(&self) -> Result<()> {
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        let engine = self.load(&config, now)?;
        let mut candidates: Vec<_> = engine
            .state
            .assignments
            .values()
            .filter(|a| a.desired && a.applied && a.job.is_none())
            .filter_map(|a| {
                let origin = engine
                    .state
                    .nodes
                    .get(&a.box_id)?
                    .origins
                    .get(&a.service)?
                    .clone();
                let readiness = engine
                    .state
                    .services
                    .get(&a.service)?
                    .contract
                    .readiness
                    .clone();
                Some((a.id, a.generation, origin, readiness))
            })
            .collect();
        candidates.sort_by_key(|a| (a.0 <= engine.probe_cursor, a.0));
        candidates.truncate(8);
        // Concurrent bounded probes do not serialize untrusted response delays.
        let results = futures_util::future::join_all(candidates.iter().map(
            |(id, generation, origin, readiness)| async move {
                (*id, *generation, probe(origin, readiness).await)
            },
        ))
        .await;
        let mut current = self.load(&config, Date::now().as_millis() / 1000)?;
        for (id, generation, ready) in results {
            current.probe_cursor = id;
            if let Some(a) = current.state.assignments.get_mut(&id) {
                if a.desired && a.generation == generation {
                    a.ready = ready;
                }
            }
        }
        current
            .reconcile(Date::now().as_millis() / 1000)
            .map_err(fault)?;
        self.save(&current)
    }
    async fn route(&self, mut incoming: Request) -> Result<Response> {
        let path = incoming.path();
        let tail = path
            .strip_prefix("/v2/route/")
            .ok_or_else(|| fault("route prefix"))?;
        let (service, suffix) = tail
            .split_once('/')
            .ok_or_else(|| fault("service route path"))?;
        let service: u64 = service.parse().map_err(fault)?;
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        let mut engine = self.load(&config, now)?;
        let contract = match engine.state.services.get(&service) {
            Some(s) => s.contract.clone(),
            None => return Response::error("unknown service", 404),
        };
        if contract.mode == crate::contracts::Mode::Job
            || contract.data == crate::contracts::DataClass::OwnerHardware
        {
            return Response::error("no public route", 404);
        }
        let candidates: Vec<_> = engine
            .state
            .assignments
            .values()
            .filter(|a| a.service == service && a.desired && a.applied)
            .filter_map(|a| {
                engine
                    .state
                    .nodes
                    .get(&a.box_id)
                    .and_then(|node| node.origins.get(&service))
                    .map(|origin| (a.id, a.generation, origin.clone()))
            })
            .collect();
        // Only Cloudflare ingress measures demand. A host's claimed load never
        // asks the fleet to run unbounded replicas.
        if contract.scaling.trusted_ingress {
            engine.state.traffic(service, now).map_err(fault)?;
        }
        self.save(&engine)?;
        let method = incoming.method();
        let safe_retry = matches!(method, Method::Get | Method::Head);
        let body = if safe_retry {
            None
        } else {
            let mut stream = incoming.stream()?;
            let mut bytes = Vec::new();
            while let Some(part) = stream.next().await {
                let part = part?;
                if part.len() > (1024 * 1024_usize).saturating_sub(bytes.len()) {
                    return Response::error("route body too large", 413);
                }
                bytes.extend_from_slice(&part);
            }
            Some(worker::js_sys::Uint8Array::from(bytes.as_slice()).into())
        };
        let query = incoming
            .url()?
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        for (id, generation, origin) in candidates {
            let ready = probe(&origin, &contract.readiness).await;
            // Network await may have admitted a newer plan. Never overwrite it
            // with the pre-probe snapshot or mark a replacement ready.
            let time = Date::now().as_millis() / 1000;
            let mut current = self.load(&config, time)?;
            let Some(a) = current.state.assignments.get_mut(&id) else {
                continue;
            };
            if !a.desired || a.generation != generation {
                continue;
            }
            a.ready = ready;
            self.save(&current)?;
            if !ready {
                continue;
            }
            let headers = Headers::new();
            for (name, value) in incoming.headers().entries() {
                if !matches!(
                    name.to_ascii_lowercase().as_str(),
                    "host"
                        | "connection"
                        | "upgrade"
                        | "cf-access-client-id"
                        | "cf-access-client-secret"
                        | "x-commonty-auth"
                ) {
                    headers.set(&name, &value)?;
                }
            }
            let mut init = RequestInit::new();
            init.with_method(method.clone())
                .with_headers(headers)
                .with_body(body.clone())
                .with_redirect(RequestRedirect::Manual);
            let request = Request::new_with_init(&format!("{origin}/{suffix}{query}"), &init)?;
            match bounded_fetch(request, 15).await {
                Ok(response) if response.status_code() < 500 || !safe_retry => return Ok(response),
                Ok(_) | Err(_) if safe_retry => {}
                Err(_) => {
                    return Response::error("origin outcome unknown; request was not retried", 502);
                }
                Ok(response) => return Ok(response),
            }
        }
        Response::error("no ready service endpoint", 503)
    }
}
async fn probe(origin: &str, readiness: &crate::contracts::Readiness) -> bool {
    let Ok(request) = Request::new(&format!("{origin}{}", readiness.path), Method::Get) else {
        return false;
    };
    let Ok(mut response) = bounded_fetch(request, 5).await else {
        return false;
    };
    if response.status_code() != 200 {
        return false;
    }
    let Ok(bytes) = bounded_body(&mut response, 65536).await else {
        return false;
    };
    match &readiness.digest {
        Some(d) => crate::wire::digest(&bytes) == *d,
        None => !readiness.needs_data,
    }
}
fn observed_home(req: &Request, signer: &ed25519_dalek::SigningKey) -> Result<String> {
    use ed25519_dalek::Signer;
    let ip = req
        .headers()
        .get("CF-Connecting-IP")?
        .and_then(|s| s.parse::<std::net::IpAddr>().ok());
    let prefix = match ip {
        Some(std::net::IpAddr::V4(ip)) => {
            let a = ip.octets();
            vec![4, a[0], a[1], a[2]]
        }
        Some(std::net::IpAddr::V6(ip)) => {
            let a = ip.octets();
            let mut b = vec![6];
            b.extend_from_slice(&a[..6]);
            b
        }
        None => return Ok("unknown-observed-home".into()),
    };
    let mut bytes = b"commonty observed coarse network home v1\0".to_vec();
    bytes.extend(prefix);
    Ok(crate::wire::digest(&signer.sign(&bytes).to_bytes()))
}
async fn bounded_fetch(request: Request, seconds: u64) -> Result<Response> {
    let controller = AbortController::default();
    let signal = controller.signal();
    let fetch = Fetch::Request(request);
    let work = Box::pin(fetch.send_with_signal(&signal));
    let timeout = Box::pin(Delay::from(std::time::Duration::from_secs(seconds)));
    let outcome = match futures_util::future::select(work, timeout).await {
        futures_util::future::Either::Left((result, _)) => result,
        futures_util::future::Either::Right((_, _)) => {
            controller.abort();
            Err(fault("origin timed out"))
        }
    };
    outcome
}
async fn bounded_body(response: &mut Response, limit: usize) -> Result<Vec<u8>> {
    let work = async {
        let mut stream = response.stream()?;
        let mut bytes = Vec::new();
        while let Some(part) = stream.next().await {
            let part = part?;
            if part.len() > limit.saturating_sub(bytes.len()) {
                return Err(fault("response body bounds"));
            }
            bytes.extend_from_slice(&part);
        }
        Ok(bytes)
    };
    let outcome = match futures_util::future::select(
        Box::pin(work),
        Box::pin(Delay::from(std::time::Duration::from_secs(5))),
    )
    .await
    {
        futures_util::future::Either::Left((result, _)) => result,
        futures_util::future::Either::Right((_, _)) => Err(fault("response body timed out")),
    };
    outcome
}
impl DurableObject for ControllerV2 {
    fn new(state: State, env: Env) -> Self {
        Self {
            state,
            env,
            accounts: std::cell::RefCell::new(None),
        }
    }
    async fn fetch(&self, mut req: Request) -> Result<Response> {
        if req.path().starts_with("/v2/route/") {
            return self.route(req).await;
        }
        if req.path() == "/v2/authority-changed" {
            self.refresh_lifecycle(true).await?;
            for socket in self.state.get_websockets() {
                let _ = socket.send_with_str("report-v2");
            }
            self.arm().await?;
            return Response::ok("acknowledged");
        }
        if req.path().starts_with("/v2/installed/") && req.method() == Method::Get {
            let name = req.path().trim_start_matches("/v2/installed/").to_string();
            if name.is_empty()
                || name.len() > 64
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Response::error("invalid box name", 400);
            }
            let config = self.config()?;
            return match config.installed.get(&name) {
                Some(installed) => Response::from_json(&installed.signed),
                None => Response::error("box release not published", 404),
            };
        }
        if req.path().starts_with("/v2/releases/") && req.method() == Method::Get {
            let digest = req.path().trim_start_matches("/v2/releases/").to_owned();
            let config = self.config()?;
            let now = Date::now().as_millis() / 1000;
            let engine = self.load(&config, now)?;
            if let Some(release) = engine
                .releases
                .history
                .values()
                .find(|r| crate::wire::digest(r.signed.message.as_bytes()) == digest)
            {
                return Response::from_json(&release.signed);
            }
            return Response::error("unknown admitted release", 404);
        }
        if req.path() == "/v2/connect" && req.method() == Method::Get {
            let auth = req
                .headers()
                .get("x-commonty-auth")?
                .ok_or_else(|| fault("authenticated handshake required"))?;
            if auth.len() > 8192 {
                return Response::error("handshake bounds", 413);
            }
            let envelope: Envelope = serde_json::from_str(&auth).map_err(fault)?;
            let reply = self.report(auth.as_bytes(), None).await?;
            let tag = format!("box/{}", envelope.sender);
            // One hibernatable socket per enrolled identity, not per attacker
            // supplied session ID. No unauthenticated connection is accepted.
            for socket in self.state.get_websockets_with_tag(&tag) {
                socket.close(Some(1000), Some("superseded by authenticated reconnect"))?;
            }
            let pair = WebSocketPair::new()?;
            pair.server.serialize_attachment(Connection {
                box_id: envelope.sender,
                epoch: envelope.epoch,
                sequence: envelope.sequence,
                seen: Date::now().as_millis() / 1000,
            })?;
            self.state.accept_websocket_with_tags(&pair.server, &[&tag]);
            pair.server.send(&reply)?;
            self.arm().await?;
            return Response::from_websocket(pair.client);
        }
        if req.path() == "/v2/maintenance" {
            // Only the internal scheduled event reaches this path (outer fetch
            // rejects it); it repairs alarm exhaustion without host authority.
            return <Self as DurableObject>::alarm(self).await;
        }
        if req.method() != Method::Post
            || !matches!(req.path().as_str(), "/v2/report" | "/v2/client")
        {
            return Response::error("not found", 404);
        }
        let length = req
            .headers()
            .get("content-length")?
            .and_then(|s| s.parse::<usize>().ok());
        if !matches!(length, Some(n) if n <= MAX_WIRE) {
            return Response::error("bounded content-length required", 413);
        }
        let mut bytes = Vec::new();
        let mut stream = req.stream()?;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            if chunk.len() > MAX_WIRE.saturating_sub(bytes.len()) {
                return Response::error("too large", 413);
            }
            bytes.extend_from_slice(&chunk);
        }
        let reply = if req.path() == "/v2/report" {
            self.report(&bytes, None).await?
        } else {
            let request: ClientRequest = serde_json::from_slice(&bytes).map_err(fault)?;
            if request.operation == "box-register" {
                // Coarse observed network home is only a diversity hint, never
                // owner identity. No client-chosen home earns independence.
                let home = observed_home(&req, &self.signer()?)?;
                let reply = self.register(&request, &home).await?;
                self.arm().await?;
                return Response::from_json(&reply);
            }
            if request.operation == "resource-admin" {
                let reply = self.resource_admin(&request).await?;
                self.arm().await?;
                return Response::from_json(&reply);
            }
            let config = self.config()?;
            request
                .verify(&config.control.fleet, Date::now().as_millis() / 1000)
                .map_err(fault)?;
            if matches!(
                request.operation.as_str(),
                "submit" | "renew" | "prepare" | "start" | "approve" | "commit" | "box-challenge"
            ) {
                self.refresh_lifecycle(true).await?;
            }
            let signer = self.signer()?;
            let now = Date::now().as_millis() / 1000;
            let mut engine = self.load(&config, now)?;
            let reply = engine
                .client(&config.control, &request, now, &signer)
                .map_err(fault)?;
            self.save(&engine)?;
            reply
        };
        self.arm().await?;
        Response::from_json(&reply)
    }
    async fn alarm(&self) -> Result<Response> {
        let _ = self.refresh_lifecycle(false).await;
        self.probe_ready().await?;
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        let mut engine = self.load(&config, now)?;
        // Verified idle heartbeats live in hibernatable socket attachments and
        // are checkpointed together, rather than rewriting SQLite per box.
        for socket in self.state.get_websockets() {
            if let Some(connection) = socket.deserialize_attachment::<Connection>()? {
                if let Some(node) = engine.state.nodes.get_mut(&connection.box_id) {
                    if node.epoch == connection.epoch {
                        node.seen = node.seen.max(connection.seen);
                        node.sequence = node.sequence.max(connection.sequence);
                    }
                }
            }
        }
        engine.reconcile(now).map_err(fault)?;
        self.save(&engine)?;
        // A wakeup is only a hint. The box sends a fresh signed report before
        // receiving a plan; hibernation attachments carry no authority.
        for socket in self.state.get_websockets() {
            let _ = socket.send_with_str("report-v2");
        }
        self.arm().await?;
        Response::ok("ok")
    }
    async fn websocket_message(
        &self,
        socket: WebSocket,
        message: WebSocketIncomingMessage,
    ) -> Result<()> {
        let mut connection = socket
            .deserialize_attachment::<Connection>()?
            .ok_or_else(|| fault("socket admission absent"))?;
        let bytes = match message {
            WebSocketIncomingMessage::String(s) => s.into_bytes(),
            WebSocketIncomingMessage::Binary(b) => b,
        };
        // This path acknowledges only an unchanged applied set. Stops, results,
        // authority, resource pressure and new plans always use durable engine
        // transactions. An `alive` response carries no command authority.
        if bytes.len() <= MAX_WIRE {
            if let Ok(req) = serde_json::from_slice::<Envelope>(&bytes) {
                let config = self.config()?;
                let now = Date::now().as_millis() / 1000;
                let engine = self.load(&config, now)?;
                if let Some(node) = engine.state.nodes.get(&connection.box_id) {
                    if req.sender == connection.box_id
                        && req.epoch == connection.epoch
                        && req.sequence >= connection.sequence
                        && req.operation == "report-v2"
                        && req
                            .verify(&node.key, &config.control.fleet, "control-v2", now)
                            .is_ok()
                        && engine.heartbeat_only(connection.box_id, &req.payload)
                    {
                        connection.sequence = req.sequence;
                        connection.seen = now;
                        socket.serialize_attachment(connection)?;
                        return socket.send_with_str("alive-v2");
                    }
                }
            }
        }
        match self
            .report(&bytes, Some((connection.box_id, connection.epoch)))
            .await
        {
            Ok(reply) => {
                let req: Envelope = serde_json::from_slice(&bytes).map_err(fault)?;
                connection.sequence = req.sequence;
                connection.seen = Date::now().as_millis() / 1000;
                socket.serialize_attachment(connection)?;
                socket.send(&reply)?;
                self.arm().await
            }
            Err(_) => socket.close(Some(1008), Some("report refused")),
        }
    }
    async fn websocket_close(
        &self,
        socket: WebSocket,
        code: usize,
        _reason: String,
        _clean: bool,
    ) -> Result<()> {
        socket.close(Some(if code == 1000 { 1000 } else { 1001 }), Some("closed"))
    }
    async fn websocket_error(&self, socket: WebSocket, _error: Error) -> Result<()> {
        socket.close(Some(1011), Some("connection error"))
    }
}
