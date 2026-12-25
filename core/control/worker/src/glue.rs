//! The control Worker's Cloudflare part: one SQLite Durable Object per fleet.
//! No external IO occurs between reading normalized state and publishing its
//! new manifest. The names log is read from the users Worker's public, signed
//! log (GET /v1/log) and checked here; the users Worker has no way in.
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
/// How often the names log is read again while nothing else asks (each
/// read writes its window: the budget's renewals), and how long placement
/// goes on after the last read: an outage of the users Worker stops new
/// placements, never running work. The window outlasts the renewal by the
/// watchdog's five minutes, so a renewal always comes before it ends; with
/// half the window as the threshold the five-minute watchdog renewed every
/// time (twice the budget's rows, measured 2026-12-10).
const ACCOUNTS_RENEW: u64 = 10 * 60;
const ACCOUNTS_WINDOW: u64 = ACCOUNTS_RENEW + 5 * 60;
#[event(fetch)]
async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    // the watchdog's path is internal: only the scheduled event reaches it
    // a public site the controller serves (git.<domain>): its requests go to
    // the ready instances of the service that serves it
    let host = req.url()?.host_str().unwrap_or_default().to_string();
    let site = env
        .var("DEPLOYMENT")
        .ok()
        .and_then(|v| serde_json::from_str::<Deployment>(&v.to_string()).ok())
        .and_then(|d| d.sites.get(&host).copied());
    if let Some(service) = site {
        return route_site(req, &env, service).await;
    }
    // the OIDC issuer for CI jobs (oidc.rs): discovery and keys answered
    // here, tokens by the Durable Object, which holds the names log
    if host == "oidc.commonty.org" {
        let mut headers = Headers::new();
        headers.set("cache-control", "public, max-age=300")?;
        return match (req.method(), req.path().as_str()) {
            (Method::Get, "/.well-known/openid-configuration") => {
                Ok(Response::from_json(&crate::oidc::discovery())?.with_headers(headers))
            }
            (Method::Get, "/.well-known/jwks") => {
                let issuer = crate::oidc::Issuer::from_secret(&env.secret("OIDC_KEY")?.to_string())
                    .map_err(fault)?;
                Ok(Response::from_json(&issuer.jwks())?.with_headers(headers))
            }
            (Method::Get, "/token") | (Method::Post, "/grants") => {
                let mut url = req.url()?;
                let post = req.method() == Method::Post;
                url.set_path(if post { "/v2/oidc/change" } else { "/v2/oidc/token" });
                let mut init = RequestInit::new();
                init.with_method(req.method()).with_headers(req.headers().clone());
                if post {
                    init.with_body(req.inner().body().map(Into::into));
                }
                let routed = Request::new_with_init(url.as_str(), &init)?;
                env.durable_object("CONTROLLER")?
                    .get_by_name("fleet")?
                    .fetch_with_request(routed)
                    .await
            }
            _ => Response::error("not found", 404),
        };
    }
    // internal paths: only this Worker reaches them (the watchdog, the OIDC
    // issuer, site routing, whose visit counts are demand)
    if !req.path().starts_with("/v2/")
        || req.path() == "/v2/maintenance"
        || req.path().starts_with("/v2/oidc/")
        || req.path().starts_with("/v2/routes/")
        || req.path().starts_with("/v2/route/")
    {
        return Response::error("not found", 404);
    }
    env.durable_object("CONTROLLER")?
        .get_by_name("fleet")?
        .fetch_with_request(req)
        .await
}
/// What the Worker keeps of a public site's ready instances, a minute at a
/// time, so a visitor never costs a Durable Object request (the free plan's
/// daily requests ran out on 2026-12-08 under a stale runner polling
/// git.<domain> once a second): the instances, and visits not yet reported
struct Routes {
    /// until when they stand: the shorter of a minute and what the
    /// controller said (its next reconcile)
    until: u64,
    /// the controller's state epoch they were read at
    epoch: u64,
    list: Vec<(bool, String)>,
    readiness: crate::contracts::Readiness,
    unreported: u64,
}
thread_local! {
    static ROUTES: std::cell::RefCell<std::collections::BTreeMap<u64, Routes>> = Default::default();
}
/// How long the Worker routes from what it has before asking again
const ROUTES_SECONDS: u64 = 60;
/// With the controller unreachable, how long past their time kept routes
/// still serve before the site answers 503 (availability against how late
/// a removed box stops receiving traffic: docs/internal/control-plane.md)
const ROUTES_GRACE: u64 = 600;

/// The site with the controller away and nothing usable kept: the snapshot
/// the Durable Object keeps in KV (fallback.rs), against the pins this
/// deploy names
async fn route_static(incoming: Request, env: &Env, service: u64) -> Result<Response> {
    let now = Date::now().as_millis() / 1000;
    let Some(deployment) = env.var("DEPLOYMENT").ok().and_then(|v| serde_json::from_str::<Deployment>(&v.to_string()).ok()) else {
        return Response::error("no ready service endpoint", 503);
    };
    let snapshot = match env.kv("ROUTES") {
        Ok(kv) => kv.get(crate::fallback::KEY).json::<crate::fallback::Snapshot>().await.ok().flatten(),
        Err(_) => None,
    };
    let Some(snapshot) = snapshot else {
        return Response::error("no ready service endpoint", 503);
    };
    match crate::fallback::origins(&snapshot, &deployment, service, now) {
        Ok((list, readiness)) => forward(incoming, list.into_iter().map(|o| (false, o)).collect(), readiness).await,
        Err(why) => Response::error(why, 503),
    }
}

async fn route_site(mut incoming: Request, env: &Env, service: u64) -> Result<Response> {
    let now = Date::now().as_millis() / 1000;
    let stale = ROUTES.with(|r| r.borrow().get(&service).is_none_or(|x| now >= x.until));
    if stale {
        let served = ROUTES.with(|r| r.borrow().get(&service).map_or(0, |x| x.unreported));
        let asked = env
            .durable_object("CONTROLLER")?
            .get_by_name("fleet")?
            .fetch_with_str(&format!("https://internal/v2/routes/{service}?served={served}"))
            .await;
        match asked {
            Ok(mut r) if r.status_code() == 200 => {
                #[derive(serde::Deserialize)]
                struct Answer {
                    list: Vec<(bool, String)>,
                    readiness: crate::contracts::Readiness,
                    expires: u64,
                    epoch: u64,
                }
                let a: Answer = r.json().await?;
                let until = now.saturating_add(ROUTES_SECONDS).min(a.expires.max(now));
                ROUTES.with(|m| {
                    m.borrow_mut().insert(service, Routes { until, epoch: a.epoch, list: a.list, readiness: a.readiness, unreported: 0 });
                });
            }
            Ok(r) if r.status_code() == 404 => return Response::error("no public route", 404),
            // the controller away: route from what is kept, at most
            // ROUTES_GRACE past its time, then not at all
            _ => {
                let usable = ROUTES.with(|m| m.borrow().get(&service).is_some_and(|x| now < x.until.saturating_add(ROUTES_GRACE)));
                if !usable {
                    ROUTES.with(|m| m.borrow_mut().remove(&service));
                    // nothing kept: the admin's pinned boxes for this
                    // service, as the deploy names them, each probed before
                    // use, so the site survives any controller outage
                    return route_static(incoming, env, service).await;
                }
            }
        }
    }
    let (mut candidates, readiness) = ROUTES.with(|m| {
        let mut m = m.borrow_mut();
        let r = m.get_mut(&service).expect("routes kept above");
        r.unreported = r.unreported.saturating_add(1).min(100_000);
        (r.list.clone(), r.readiness.clone())
    });
    let ready = candidates.iter().filter(|c| c.0).count();
    if ready > 1 {
        let turn = (Date::now().as_millis() as usize) % ready;
        candidates[..ready].rotate_left(turn);
    }
    forward(incoming, candidates, readiness).await
}

/// One visit to the first of `candidates` that answers (a not-ready one is
/// probed first); reads and heads move on past a failure, others do not
async fn forward(mut incoming: Request, candidates: Vec<(bool, String)>, readiness: crate::contracts::Readiness) -> Result<Response> {
    let suffix = incoming.path().trim_start_matches('/').to_string();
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
    let query = incoming.url()?.query().map(|q| format!("?{q}")).unwrap_or_default();
    for (ready, origin) in candidates {
        if !ready && !probe(&origin, &readiness).await {
            continue;
        }
        let headers = Headers::new();
        for (name, value) in incoming.headers().entries() {
            if !matches!(
                name.to_ascii_lowercase().as_str(),
                "host" | "connection" | "upgrade" | "cf-access-client-id" | "cf-access-client-secret" | "x-commonty-auth"
            ) {
                headers.set(&name, &value)?;
            }
        }
        let mut init = RequestInit::new();
        init.with_method(method.clone()).with_headers(headers).with_body(body.clone()).with_redirect(RequestRedirect::Manual);
        let request = Request::new_with_init(&format!("{origin}/{suffix}{query}"), &init)?;
        match bounded_fetch(request, 15).await {
            Ok(response) if response.status_code() < 500 || !safe_retry => return Ok(response),
            Ok(_) | Err(_) if safe_retry => {}
            Err(_) => return Response::error("origin outcome unknown; request was not retried", 502),
            Ok(response) => return Ok(response),
        }
    }
    Response::error("no ready service endpoint", 503)
}

/// Belt and braces: re-runs the Durable Object's alarm every five minutes in
/// case its own alarm retries ran out.
#[event(scheduled)]
/// It also carries the brake: the alerts Worker's usage check puts `slow`
/// (until when, UTC seconds) in the routes KV namespace when the account is
/// past 70% of a daily free limit; read here, one KV read every five minutes.
async fn watchdog(_event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    let slow = match env.kv("ROUTES") {
        Ok(kv) => kv.get(SLOW_KEY).text().await.ok().flatten().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0),
        Err(_) => 0,
    };
    if let Ok(namespace) = env.durable_object("CONTROLLER") {
        if let Ok(stub) = namespace.get_by_name("fleet") {
            let _ = stub.fetch_with_str(&format!("https://internal/v2/maintenance?slow={slow}")).await;
        }
    }
}
/// The brake's KV key (workers/alerts/worker.js, SLOW_KEY)
const SLOW_KEY: &str = "slow";
/// The object's SQLite storage; `.1` counts the rows it writes (Cloudflare's
/// count: a row inserted, updated or deleted, each index entry another)
struct SqlStore<'a>(&'a State, std::cell::Cell<u64>);
impl<'a> SqlStore<'a> {
    fn new(state: &'a State) -> Self {
        Self(state, std::cell::Cell::new(0))
    }
    fn wrote(&self, rows: u64) {
        self.1.set(self.1.get().saturating_add(rows));
    }
}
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
    /// A heartbeat taken on the full path: the box's key, the stored
    /// manifest's digest and the report's. The same report while the state
    /// is unchanged is the same heartbeat, answered after a wake from
    /// hibernation without reading the state (two rows, not all of them)
    #[serde(default)]
    quiet: Option<(String, String, String)>,
}
impl SqlStore<'_> {
    fn initialize(&self) -> Result<()> {
        let sql = self.0.storage().sql();
        // WITHOUT ROWID: the hash is the table's own key, so a record is one
        // row written, not a row and its key's index entry (the first table,
        // `objects`, cost two)
        sql.exec(
            "CREATE TABLE IF NOT EXISTS records(hash TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID",
            None,
        )?;
        sql.exec("CREATE TABLE IF NOT EXISTS manifest(id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)", None)?;
        // the routes snapshot last written to KV (fallback.rs)
        sql.exec("CREATE TABLE IF NOT EXISTS routes_written(id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)", None)?;
        // slow mode until then (the brake): written when it changes
        sql.exec("CREATE TABLE IF NOT EXISTS slow(id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)", None)?;
        // the whole saved state in one row, with the digest of the manifest
        // it is: an object woken from hibernation reads two rows, not every
        // record (each wake read them all: 14,000 rows an hour with 3 boxes)
        sql.exec("CREATE TABLE IF NOT EXISTS snapshot(id INTEGER PRIMARY KEY CHECK(id=1), root TEXT NOT NULL, value TEXT NOT NULL)", None)?;
        // once: the records the manifest names moved from `objects` (gone
        // after, so this fails and nothing more happens)
        if sql
            .exec("INSERT OR IGNORE INTO records(hash,value) SELECT hash,value FROM objects WHERE hash IN (SELECT atom FROM json_tree((SELECT value FROM manifest WHERE id=1)) WHERE type='text')", None)
            .is_ok()
        {
            sql.exec("DROP TABLE objects", None)?;
        }
        Ok(())
    }
    fn gc(&self) -> Result<()> {
        // Only after publication. All reachable records are explicit hashes in
        // the manifest, including metadata and outbox rows.
        let gone = self.0.storage().sql().exec("DELETE FROM records WHERE hash NOT IN (SELECT atom FROM json_tree((SELECT value FROM manifest WHERE id=1)) WHERE type='text')", None)?;
        self.wrote(gone.rows_written() as u64);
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
                "SELECT value FROM records WHERE hash=?",
                Some(vec![hash.into()]),
            )
            .map_err(|e| e.to_string())?
            .to_array::<TextRow>()
            .map(|r| r.first().map(|r| r.value.clone()))
            .map_err(|e| e.to_string())
    }
    fn stage(&mut self, hash: &str, value: &str) -> std::result::Result<(), String> {
        let c = self
            .0
            .storage()
            .sql()
            .exec(
                "INSERT OR IGNORE INTO records(hash,value) VALUES(?,?)",
                Some(vec![hash.into(), value.into()]),
            )
            .map_err(|e| e.to_string())?;
        self.wrote(c.rows_written() as u64);
        Ok(())
    }
    fn publish(&mut self, manifest: &str) -> std::result::Result<(), String> {
        let c = self.0.storage().sql().exec("INSERT INTO manifest(id,value) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET value=excluded.value", Some(vec![manifest.into()])).map_err(|e| e.to_string())?;
        self.wrote(c.rows_written() as u64);
        Ok(())
    }
    fn remove(&mut self, hash: &str) -> std::result::Result<(), String> {
        let c = self.0.storage().sql().exec("DELETE FROM records WHERE hash=?", Some(vec![hash.into()])).map_err(|e| e.to_string())?;
        self.wrote(c.rows_written() as u64);
        Ok(())
    }
}
#[durable_object]
pub struct Controller {
    state: State,
    env: Env,
    accounts: std::cell::RefCell<Option<commonty_accounts_worker::fleet::AuthorityCache>>,
    /// requests routed per service since the last alarm
    traffic: std::cell::RefCell<std::collections::BTreeMap<u64, u64>>,
    /// when joined boxes' tunnels were last checked against the fleet
    swept: std::cell::Cell<u64>,
    /// the routes snapshot last written to KV (fallback.rs)
    snapshot: std::cell::RefCell<Option<crate::fallback::Snapshot>>,
    /// when unreferenced records were last collected
    collected: std::cell::Cell<u64>,
    /// when the names log was last read
    accounts_read: std::cell::Cell<u64>,
    /// the engine as last saved, with what is kept in memory only
    /// (Engine::persisted_form): loads read this, not SQLite
    kept: std::cell::RefCell<Option<Engine>>,
    /// what storage holds: the persisted form last written and its manifest
    stored: std::cell::RefCell<Option<(Engine, durable::Manifest)>>,
    /// slow mode until then (Engine::slow_until), and the boxes told of it
    slow_until: std::cell::Cell<u64>,
    slow_told: std::cell::RefCell<std::collections::BTreeSet<u64>>,
    /// who asked how often this minute, and hints sent (pace.rs)
    pace: std::cell::RefCell<crate::pace::Pace>,
    /// whether the hints kept in storage were read into `pace` since start
    hints_read: std::cell::Cell<bool>,
    /// which front doors answered the last probe, (service, box): in memory
    /// only, a visit probes one not known to answer
    fronts: std::cell::RefCell<std::collections::BTreeSet<(u64, u64)>>,
}
impl Controller {
    fn config(&self) -> Result<Deployment> {
        serde_json::from_str(&self.env.var("DEPLOYMENT")?.to_string()).map_err(fault)
    }
    fn signer(&self) -> Result<ed25519_dalek::SigningKey> {
        let seed = crate::authority::key(&self.env.secret("CONTROLLER_SEED")?.to_string())
            .map_err(fault)?;
        Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
    }
    /// The engine as last saved: from memory, or SQLite once after a start
    fn current(&self) -> Result<Option<Engine>> {
        if let Some(e) = self.kept.borrow().as_ref() {
            let mut e = e.clone();
            e.slow_until = self.slow_until.get();
            return Ok(Some(e));
        }
        let store = SqlStore::new(&self.state);
        store.initialize()?;
        let slow = self.state.storage().sql().exec("SELECT value FROM slow WHERE id=1", None)?.to_array::<TextRow>()?;
        if let Some(row) = slow.first() {
            self.slow_until.set(self.slow_until.get().max(row.value.parse().unwrap_or(0)));
        }
        let loaded = match self.snapshot_read(&store)? {
            Some(l) => Some(l),
            None => {
                console_log!("woke: the records read (no snapshot of this manifest)");
                durable::load_manifest(&store).map_err(fault)?
            }
        };
        let mut engine = loaded.as_ref().map(|(e, _)| e.clone());
        // read again on every wake from hibernation, when the boxes' sockets
        // (and what they kept of each box) are still here; with none, the
        // object restarted (a deploy drops them all) and the boxes reconnect
        if self.state.get_websockets().is_empty() {
            if let Some(e) = engine.as_mut() {
                e.restarted(Date::now().as_millis() / 1000);
            }
        }
        *self.kept.borrow_mut() = engine.clone();
        *self.stored.borrow_mut() = loaded;
        if let Some(e) = engine.as_mut() {
            e.slow_until = self.slow_until.get();
        }
        Ok(engine)
    }
    /// The saved state from its one-row snapshot, when that is of the
    /// manifest stored now; else None (the records are read)
    fn snapshot_read(&self, store: &SqlStore) -> Result<Option<(Engine, durable::Manifest)>> {
        let Some(root) = store.root().map_err(fault)? else {
            return Ok(None);
        };
        #[derive(serde::Deserialize)]
        struct Snap {
            root: String,
            value: String,
        }
        let rows = self.state.storage().sql().exec("SELECT root, value FROM snapshot WHERE id=1", None)?.to_array::<Snap>()?;
        let Some(snap) = rows.first().filter(|s| s.root == crate::wire::digest(root.as_bytes())) else {
            return Ok(None);
        };
        let (Ok(engine), Ok(manifest)) = (serde_json::from_str::<Engine>(&snap.value), serde_json::from_str::<durable::Manifest>(&root)) else {
            return Ok(None);
        };
        Ok(Some((engine, manifest)))
    }
    /// The brake's word from the watchdog: slow mode until `until` (a later
    /// one only; midnight ends it), kept in memory and written on a change
    fn brake(&self, until: u64) -> Result<()> {
        if self.kept.borrow().is_none() {
            self.current()?;
        }
        if until > self.slow_until.get() {
            self.slow_until.set(until);
            self.slow_told.borrow_mut().clear();
            self.state.storage().sql().exec(
                "INSERT INTO slow(id,value) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET value=excluded.value",
                Some(vec![until.to_string().into()]),
            )?;
            console_log!("slow mode until {until}");
        }
        Ok(())
    }
    fn load(&self, config: &Deployment, now: u64) -> Result<Engine> {
        let mut engine = match self.current()? {
            Some(engine) => {
                if engine.state.epoch != config.control.epoch {
                    return Err(fault("explicit authenticated epoch recovery required"));
                }
                engine
            }
            None => config.initialize(now).map_err(fault)?,
        };
        // pins an admin added since: they count from the next request
        config.pin(&mut engine, now).map_err(fault)?;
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
    /// What only a closing socket's attachment knew (seen, sequence), written
    fn persist_attachment(&self, socket: &WebSocket) -> Result<()> {
        if let Some(c) = socket.deserialize_attachment::<Connection>()? {
            let config = self.config()?;
            let mut engine = self.load(&config, Date::now().as_millis() / 1000)?;
            if let Some(node) = engine.state.nodes.get_mut(&c.box_id) {
                if node.epoch == c.epoch {
                    node.seen = node.seen.max(c.seen);
                    node.sequence = node.sequence.max(c.sequence);
                    // its socket is going: what its attachment kept is written
                    self.save_except(&engine, Some(c.box_id))?;
                }
            }
        }
        Ok(())
    }
    fn save(&self, engine: &Engine) -> Result<()> {
        self.save_except(engine, None)
    }
    /// Writes what changed of `engine` (Engine::persisted_form against what
    /// storage holds); `closing` is a box whose socket is going, whose seen
    /// and sequence are written though its socket is still listed
    fn save_except(&self, engine: &Engine, closing: Option<u64>) -> Result<()> {
        if self.kept.borrow().is_none() {
            self.current()?;
        }
        let live: std::collections::BTreeSet<u64> = self
            .state
            .get_websockets()
            .iter()
            .filter_map(|s| s.deserialize_attachment::<Connection>().ok().flatten())
            .filter(|c| Some(c.box_id) != closing)
            .map(|c| c.box_id)
            .collect();
        let stored = self.stored.borrow().clone();
        let mut store = SqlStore::new(&self.state);
        let (persisted, manifest) = durable::save_engine(&mut store, engine, stored.as_ref(), &live).map_err(fault)?;
        if store.1.get() > 0 {
            let changed: Vec<&str> = match stored.as_ref() {
                Some((_, old)) => manifest
                    .tables
                    .iter()
                    .filter(|(t, r)| old.tables.get(*t) != Some(*r))
                    .map(|(t, _)| t.as_str())
                    .chain((old.metadata != manifest.metadata).then_some("metadata"))
                    .chain((old.outbox != manifest.outbox).then_some("outbox"))
                    .collect(),
                None => vec!["all"],
            };
            console_log!("saved: {} rows written ({})", store.1.get(), changed.join(" "));
        }
        if store.1.get() > 0 {
            // one row more a save, past a size a row cannot take none (the
            // records are read instead)
            if let (Ok(value), Ok(root)) = (serde_json::to_string(&persisted), serde_json::to_string(&manifest)) {
                if value.len() < 1_500_000 {
                    self.state.storage().sql().exec(
                        "INSERT INTO snapshot(id,root,value) VALUES(1,?,?) ON CONFLICT(id) DO UPDATE SET root=excluded.root, value=excluded.value",
                        Some(vec![crate::wire::digest(root.as_bytes()).into(), value.into()]),
                    )?;
                }
            }
        }
        *self.kept.borrow_mut() = Some(engine.clone());
        *self.stored.borrow_mut() = Some((persisted, manifest));
        // records left unnamed by an earlier version or a failed write go
        // once a day: the scan reads every row
        // (when it last ran is kept in a row: kept in memory only, every
        // object woken from hibernation ran it again, ~210 rows a save)
        let now = Date::now().as_millis() / 1000;
        let sql = self.state.storage().sql();
        if self.collected.get() == 0 {
            sql.exec("CREATE TABLE IF NOT EXISTS collected(id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)", None)?;
            let at = sql.exec("SELECT value FROM collected WHERE id=1", None)?.to_array::<TextRow>()?;
            self.collected.set(at.first().and_then(|r| r.value.parse().ok()).unwrap_or(1));
        }
        if now >= self.collected.get().saturating_add(86_400) && self.slow_until.get() <= now {
            self.collected.set(now);
            store.gc()?;
            sql.exec(
                "INSERT INTO collected(id,value) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET value=excluded.value",
                Some(vec![now.to_string().into()]),
            )?;
        }
        Ok(())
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
        let now = Date::now().as_millis() / 1000;
        let mut engine = self.load(&config, now)?;
        let reply = engine
            .report(&config.control, &req, now, &signer)
            .map_err(fault)?;
        self.save(&engine)?;
        Ok(reply)
    }
    /// The alarm soon (30 s): after a request that may have left work
    async fn arm(&self) -> Result<()> {
        self.arm_in(30).await
    }
    /// The routes snapshot last written to KV, from this object's storage;
    /// none after a restart without a record (then it is written once)
    fn routes_written(&self) -> Option<crate::fallback::Snapshot> {
        let rows = self.state.storage().sql().exec("SELECT value FROM routes_written WHERE id=1", None).ok()?;
        let row = rows.to_array::<TextRow>().ok()?.into_iter().next()?;
        serde_json::from_str(&row.value).ok()
    }
    /// Hints to one box's sockets
    fn send_hints(&self, engine: &Engine, box_key: &str, what: &[&'static str]) {
        if what.is_empty() {
            return;
        }
        if let Some(n) = engine.state.nodes.values().find(|n| n.key == box_key) {
            for socket in self.state.get_websockets_with_tag(&format!("box/{}", n.id)) {
                for w in what {
                    let _ = socket.send_with_str(w);
                }
            }
        }
    }
    /// The hints kept for boxes (pace.rs), read once after a start: an
    /// object evicted or restarted keeps them in storage, not memory
    fn hints_restore(&self) -> Result<()> {
        if self.hints_read.get() {
            return Ok(());
        }
        #[derive(serde::Deserialize)]
        struct Kept {
            box_key: String,
            what: String,
            held: f64,
        }
        let sql = self.state.storage().sql();
        sql.exec("CREATE TABLE IF NOT EXISTS hints(box_key TEXT PRIMARY KEY, what TEXT NOT NULL, held INTEGER NOT NULL) WITHOUT ROWID", None)?;
        let rows = sql.exec("SELECT box_key, what, held FROM hints", None)?.to_array::<Kept>()?;
        self.pace.borrow_mut().restore(rows.into_iter().map(|k| (k.box_key, k.what, k.held as u64)));
        self.hints_read.set(true);
        // read ones no longer known are deleted at once
        self.hints_store()
    }
    /// Writes what changed of the hints kept: a row per box with hints
    /// waiting, deleted once they are sent; nothing for a hint sent at once
    fn hints_store(&self) -> Result<()> {
        let changes = self.pace.borrow_mut().changes();
        let sql = self.state.storage().sql();
        for (box_key, row) in changes {
            match row {
                Some((_, what, held)) => sql.exec(
                    "INSERT INTO hints(box_key, what, held) VALUES(?, ?, ?) ON CONFLICT(box_key) DO UPDATE SET what=excluded.what, held=excluded.held",
                    Some(vec![box_key.into(), what.into(), (held as f64).into()]),
                )?,
                None => sql.exec("DELETE FROM hints WHERE box_key=?", Some(vec![box_key.into()]))?,
            };
        }
        Ok(())
    }
    /// The alarm in `seconds`, unless one is set sooner already
    async fn arm_in(&self, seconds: u64) -> Result<()> {
        let at = (Date::now().as_millis() as i64).saturating_add((seconds as i64).saturating_mul(1000));
        if let Some(set) = self.state.storage().get_alarm().await? {
            if set <= at && set > Date::now().as_millis() as i64 {
                return Ok(());
            }
        }
        self.state.storage().set_alarm(std::time::Duration::from_secs(seconds)).await
    }
    /// Reads the names log past what was checked before, checks it, and
    /// records the new position (it never goes back). Returns the replayed
    /// state and its entry count.
    async fn accounts(&self) -> Result<(commonty_accounts_worker::service::State, u64)> {
        use commonty_accounts_worker::{fleet::AuthorityCache, wire::Record};
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        let engine = self.load(&config, now)?;
        let mut cache = match self.accounts.borrow_mut().take() {
            Some(cache) if cache.count() >= engine.accounts_count => cache,
            _ => {
                let mut cache = AuthorityCache::new(
                    crate::authority::key(&config.control.fleet).map_err(fault)?,
                    config.admin_keys.clone(),
                );
                cache.pin(engine.accounts_count, engine.accounts_head).map_err(fault)?;
                cache
            }
        };
        #[derive(serde::Deserialize)]
        struct Page {
            entries: Vec<Record>,
        }
        // the names log read at most once a minute: requests in between use
        // what was read (each read is a users Worker Durable Object request)
        let fresh = Date::now().as_millis() / 1000 < self.accounts_read.get().saturating_add(60) && cache.count() >= engine.accounts_count;
        let users = self.env.service("USERS")?;
        for _ in 0..if fresh { 0 } else { 64 } {
            let mut response = users
                .fetch(format!("https://users/v1/log?from={}&limit=128", cache.count()), None)
                .await?;
            if response.status_code() != 200 {
                return Err(fault("the names log is unavailable"));
            }
            let page: Page = serde_json::from_slice(&bounded_body(&mut response, 2 * 1024 * 1024).await?).map_err(fault)?;
            if page.entries.is_empty() {
                break;
            }
            if page.entries.len() > 128 {
                return Err(fault("names log page bounds"));
            }
            cache.append(&page.entries).map_err(fault)?;
        }
        if !fresh {
            self.accounts_read.set(Date::now().as_millis() / 1000);
        }
        let state = cache.current().map_err(fault)?.clone();
        let count = cache.count();
        let now = Date::now().as_millis() / 1000;
        let mut current = self.load(&config, now)?;
        if count > current.accounts_count || current.state.authority_until <= now.saturating_add(ACCOUNTS_WINDOW - ACCOUNTS_RENEW) {
            current.accounts_head = cache.head();
            current.accounts_changed(&config.control.fleet, &state, count, now, now.saturating_add(ACCOUNTS_WINDOW), &self.signer()?).map_err(fault)?;
            self.save(&current)?;
        }
        *self.accounts.borrow_mut() = Some(cache);
        Ok((state, count))
    }
    /// A job's OIDC token (oidc.rs): GitHub's request shape, the grant as
    /// the bearer token and `audience` in the query; GitHub's answer shape.
    /// The grants' use (oidc::Use), by grant id (Grant::id), and the signed requests'
    /// nonces already taken.
    fn oidc_table(&self) -> Result<()> {
        let sql = self.state.storage().sql();
        sql.exec("CREATE TABLE IF NOT EXISTS oidc_use(nonce TEXT PRIMARY KEY, value TEXT NOT NULL, expires INTEGER NOT NULL)", None)?;
        sql.exec("CREATE TABLE IF NOT EXISTS oidc_requests(nonce TEXT PRIMARY KEY, expires INTEGER NOT NULL)", None)?;
        let now = (Date::now().as_millis() / 1000) as f64;
        sql.exec("DELETE FROM oidc_use WHERE expires < ?", Some(vec![now.into()]))?;
        sql.exec("DELETE FROM oidc_requests WHERE expires < ?", Some(vec![now.into()]))?;
        Ok(())
    }
    fn oidc_use(&self, nonce: &str) -> Result<Option<crate::oidc::Use>> {
        let rows = self
            .state
            .storage()
            .sql()
            .exec("SELECT value FROM oidc_use WHERE nonce=?", Some(vec![nonce.into()]))?
            .to_array::<TextRow>()?;
        rows.first().map(|r| serde_json::from_str(&r.value).map_err(fault)).transpose()
    }
    fn oidc_put(&self, nonce: &str, row: &crate::oidc::Use) -> Result<()> {
        self.state.storage().sql().exec(
            "INSERT OR REPLACE INTO oidc_use(nonce, value, expires) VALUES(?, ?, ?)",
            Some(vec![nonce.into(), serde_json::to_string(row).map_err(fault)?.into(), (row.expires as f64).into()]),
        )?;
        Ok(())
    }
    /// Whether the controller's placed job has ended; None when it does not
    /// know the job (never placed, or pruned).
    fn placed_ended(&self, job: &str, now: u64) -> Result<Option<bool>> {
        let config = self.config()?;
        let engine = self.load(&config, now)?;
        Ok(engine.state.jobs.get(job).map(|j| {
            matches!(j.status, crate::scheduler::JobStatus::Accepted | crate::scheduler::JobStatus::Canceled)
        }))
    }
    /// A job's OIDC token (oidc.rs): GitHub's request shape, the grant as
    /// the bearer token and `audience` in the query; GitHub's answer shape.
    async fn oidc_token(&self, req: &Request) -> Result<Response> {
        let bearer = req.headers().get("authorization")?.unwrap_or_default();
        let Some(text) = bearer.strip_prefix("Bearer ").or_else(|| bearer.strip_prefix("bearer ")) else {
            return Response::error("a grant is needed", 401);
        };
        let grant = match crate::oidc::Grant::decode(text) {
            Ok(g) => g,
            Err(_) => return Response::error("invalid grant", 401),
        };
        let audience = req
            .url()?
            .query_pairs()
            .find(|(k, _)| k == "audience")
            .map(|(_, v)| v.into_owned());
        let now = Date::now().as_millis() / 1000;
        let (accounts, _) = self.accounts().await?;
        if let Err(e) = crate::oidc::verify(&grant, &accounts, now) {
            return Response::error(e, 403);
        }
        self.oidc_table()?;
        let id = grant.id().map_err(fault)?;
        let mut row = self.oidc_use(&id)?;
        let scheduler = self.placed_ended(&grant.job, now)?;
        // an end seen is written down, so pruning cannot undo it
        if let (Some(r), true, Some(true)) = (row.as_mut(), grant.placed, scheduler) {
            if !r.ended {
                r.ended = true;
                self.oidc_put(&id, r)?;
            }
        }
        if let Err(e) = crate::oidc::may_redeem(true, row.as_ref(), &grant, scheduler, audience.as_deref(), now) {
            return Response::error(e, 403);
        }
        let mut row = row.ok_or_else(|| fault("grant record"))?;
        let count = row.count;
        row.count += 1;
        self.oidc_put(&id, &row)?;
        let issuer = crate::oidc::Issuer::from_secret(&self.env.secret("OIDC_KEY")?.to_string()).map_err(fault)?;
        match issuer.token(&grant, audience.as_deref(), count, now) {
            Ok(value) => {
                let mut headers = Headers::new();
                headers.set("cache-control", "no-store")?;
                Ok(Response::from_json(&serde_json::json!({ "count": count + 1, "value": value }))?.with_headers(headers))
            }
            Err(e) => Response::error(e, 400),
        }
    }
    /// The owner's device begins a job's grant (`oidc-begin`) or ends it
    /// (`oidc-end`): a client request signed as every other, its nonce taken
    /// once, payload the grant, which must be wholly valid and the
    /// requester's account's.
    async fn oidc_change(&self, mut req: Request) -> Result<Response> {
        let length = req.headers().get("content-length")?.and_then(|s| s.parse::<usize>().ok());
        if !matches!(length, Some(n) if n <= 32 * 1024) {
            return Response::error("bounded content-length required", 413);
        }
        let body = req.bytes().await?;
        if body.len() > 32 * 1024 {
            return Response::error("too large", 413);
        }
        let Ok(request) = serde_json::from_slice::<ClientRequest>(&body) else {
            return Response::error("invalid request", 400);
        };
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        if let Err(e) = request.verify(&config.control.fleet, now) {
            return Response::error(e, 403);
        }
        if !matches!(request.operation.as_str(), "oidc-begin" | "oidc-end") || request.nonce.is_empty() || request.nonce.len() > 128 {
            return Response::error("wrong operation", 400);
        }
        let Ok(grant) = crate::oidc::Grant::decode(&request.payload) else {
            return Response::error("invalid grant", 400);
        };
        let (accounts, _) = self.accounts().await?;
        // the grant holds (signature, expiry, the repository the account's)
        // and the requester speaks for that same account
        if let Err(e) = crate::oidc::verify(&grant, &accounts, now).and_then(|_| {
            // the grant's own device too, while the grant begins; ending one
            // asks only for the requester
            let open = crate::authority::stays_open(&request.operation, &request.payload);
            let member = |device: &str| crate::authority::member_asks(&accounts, &grant.account, device, commonty_accounts_core::policy::Purpose::JobSubmit, open, now);
            member(&request.subject)?;
            if request.operation == "oidc-begin" { member(&grant.device) } else { Ok(()) }
        }) {
            return Response::error(e, 403);
        }
        self.oidc_table()?;
        let sql = self.state.storage().sql();
        let taken = sql
            .exec("SELECT nonce AS value FROM oidc_requests WHERE nonce=?", Some(vec![format!("{}:{}", request.subject, request.nonce).into()]))?
            .to_array::<TextRow>()?;
        if !taken.is_empty() {
            return Response::error("request replayed", 409);
        }
        sql.exec(
            "INSERT INTO oidc_requests(nonce, expires) VALUES(?, ?)",
            Some(vec![format!("{}:{}", request.subject, request.nonce).into(), (request.expires as f64).into()]),
        )?;
        let id = grant.id().map_err(fault)?;
        let existing = self.oidc_use(&id)?;
        let row = if request.operation == "oidc-begin" {
            if existing.is_some() {
                return Response::error("this grant was already begun", 409);
            }
            crate::oidc::Use::begin(&grant, now)
        } else {
            let Some(mut row) = existing else {
                return Response::error("this grant was never begun", 404);
            };
            if let Err(e) = row.end(&grant) {
                return Response::error(e, 403);
            }
            row
        };
        self.oidc_put(&id, &row)?;
        Response::from_json(&request.operation)
    }
    async fn register(&self, request: &ClientRequest) -> Result<Envelope> {
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        request.verify(&config.control.fleet, now).map_err(fault)?;
        let signer = self.signer()?;
        let mut engine = self.load(&config, now)?;
        let reply = engine
            .register(&config, request, now, &signer)
            .map_err(fault)?;
        self.save(&engine)?;
        Ok(reply)
    }
    async fn resource_admin(&self, request: &ClientRequest) -> Result<Envelope> {
        let config = self.config()?;
        let (accounts, count) = self.accounts().await?;
        let signer = self.signer()?;
        let now = Date::now().as_millis() / 1000;
        let mut current = self.load(&config, now)?;
        let reply = current
            .resource_admin(&config.control, request, &accounts, count, now, &signer)
            .map_err(fault)?;
        self.save(&current)?;
        Ok(reply)
    }
    /// A joined box's own tunnel, made here and not by hand: one tunnel per
    /// box (`commonty-box-<20 hex>`), its one route `box-<20 hex>.<domain>`
    /// to the box's front door for public sites, the name in DNS, and the tunnel's token
    /// for the box alone (it runs cloudflared with it). Made again as it was
    /// when asked twice. Pinned boxes have the admin's tunnels.
    async fn box_tunnel(&self, request: &ClientRequest) -> Result<Response> {
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        request.verify(&config.control.fleet, now).map_err(fault)?;
        if request.operation != "box-tunnel" {
            return Response::error("wrong operation", 400);
        }
        let signer = self.signer()?;
        let mut engine = self.load(&config, now)?;
        if !engine.fleet.participating(&request.subject) || engine.pinned.contains(&request.subject) {
            return Response::error("no tunnel for this box", 403);
        }
        engine
            .transaction(|e| e.challenges.consume(&request.subject, &request.nonce, now))
            .map_err(fault)?;
        self.save(&engine)?;
        let tunnels = config.tunnels.clone().ok_or_else(|| fault("box tunnels are not configured"))?;
        let domain = config.box_domain.clone().ok_or_else(|| fault("no box domain"))?;
        let host = crate::enrollment::box_host(&request.subject, &domain).map_err(fault)?;
        let token = self.env.secret("TUNNEL_TOKEN")?.to_string();
        let account = format!("accounts/{}/cfd_tunnel", tunnels.account);
        let name = format!("commonty-box-{}", &request.subject[..20]);
        let found = cf(&token, Method::Get, &format!("{account}?name={name}&is_deleted=false"), None).await?;
        let id = match found.as_array().and_then(|a| a.first()).and_then(|t| t["id"].as_str()) {
            Some(id) => id.to_string(),
            None => cf(&token, Method::Post, &account, Some(serde_json::json!({ "name": name, "config_src": "cloudflare" })))
                .await?["id"]
                .as_str()
                .ok_or_else(|| fault("a tunnel without an id"))?
                .to_string(),
        };
        set_ingress(&token, &account, &id, &host, crate::enrollment::tunnel_port(&engine, &request.subject)).await?;
        let target = format!("{id}.cfargotunnel.com");
        let records = cf(&token, Method::Get, &format!("zones/{}/dns_records?name={host}", tunnels.zone), None).await?;
        match records.as_array().map(Vec::as_slice) {
            Some([]) | None => {
                cf(&token, Method::Post, &format!("zones/{}/dns_records", tunnels.zone),
                    Some(serde_json::json!({ "type": "CNAME", "name": host, "content": target, "proxied": true }))).await?;
            }
            Some([one]) if one["type"] == "CNAME" && one["content"] == target.as_str() => {}
            Some(_) => return Response::error("that name is in use for something else", 409),
        }
        let tunnel_token = cf(&token, Method::Get, &format!("{account}/{id}/token"), None).await?;
        let tunnel_token = tunnel_token.as_str().ok_or_else(|| fault("no tunnel token"))?;
        let mut engine = self.load(&config, Date::now().as_millis() / 1000)?;
        let reply = engine
            .reply(&config.control, request.subject.clone(), "client-v2".into(),
                serde_json::json!({ "host": host, "token": tunnel_token }).to_string(), now, &signer)
            .map_err(fault)?;
        self.save(&engine)?;
        Response::from_json(&reply)
    }
    /// A joined box's tunnel, if it has one, pointed at the port its release
    /// serves public sites on (enrollment.rs, tunnel_port)
    async fn point_tunnel(&self, box_key: &str) -> Result<()> {
        let config = self.config()?;
        let engine = self.load(&config, Date::now().as_millis() / 1000)?;
        let (Some(tunnels), Some(domain)) = (config.tunnels.clone(), config.box_domain.clone()) else {
            return Ok(());
        };
        if !engine.fleet.participating(box_key) || engine.pinned.contains(box_key) {
            return Ok(());
        }
        let host = crate::enrollment::box_host(box_key, &domain).map_err(fault)?;
        let token = self.env.secret("TUNNEL_TOKEN")?.to_string();
        let account = format!("accounts/{}/cfd_tunnel", tunnels.account);
        let found = cf(&token, Method::Get, &format!("{account}?name=commonty-box-{}&is_deleted=false", &box_key[..20]), None).await?;
        let Some(id) = found.as_array().and_then(|a| a.first()).and_then(|t| t["id"].as_str()) else {
            return Ok(());
        };
        set_ingress(&token, &account, id, &host, crate::enrollment::tunnel_port(&engine, box_key)).await
    }
    /// A door's tunnels for members' sites and their keys (doors.rs). That a
    /// box was given a key is saved before it gets it.
    async fn sites_door(&self, request: &ClientRequest) -> Result<Response> {
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        request.verify(&config.control.fleet, now).map_err(fault)?;
        let ask: crate::doors::Ask = serde_json::from_str(&request.payload).map_err(fault)?;
        let signer = self.signer()?;
        let mut engine = self.load(&config, now)?;
        // a paused or retired box is told to leave, not refused: a refused one
        // stays on the tunnels it is on
        if !engine.fleet.boxes.contains_key(&request.subject) && !engine.state.nodes.values().any(|n| n.key == request.subject) {
            return Response::error("not a box of this fleet", 403);
        }
        engine
            .transaction(|e| e.challenges.consume(&request.subject, &request.nonce, now))
            .map_err(fault)?;
        let open = config.sites_under.is_some() && crate::doors::wanted(&engine, now).contains(&request.subject);
        let given = if open { engine.doors.give(&request.subject) } else { Vec::new() };
        self.save(&engine)?;
        let mut answer = crate::doors::Answer::default();
        for (n, id) in given {
            let key = if ask.have.contains(&n) {
                None
            } else {
                let tunnels = config.tunnels.as_ref().ok_or_else(|| fault("tunnels are not configured"))?;
                let token = self.env.secret("TUNNEL_TOKEN")?.to_string();
                let key = cf(&token, Method::Get, &format!("accounts/{}/cfd_tunnel/{id}/token", tunnels.account), None).await?;
                Some(key.as_str().ok_or_else(|| fault("no tunnel token"))?.to_string())
            };
            answer.tunnels.insert(n, key);
        }
        let mut engine = self.load(&config, Date::now().as_millis() / 1000)?;
        let reply = engine
            .reply(&config.control, request.subject.clone(), "client-v2".into(),
                serde_json::to_string(&answer).map_err(fault)?, now, &signer)
            .map_err(fault)?;
        self.save(&engine)?;
        Response::from_json(&reply)
    }
    /// The next step of the sites' tunnels, if one is due (doors.rs), and a
    /// hint to every door when what it should be connected to changed
    async fn sites_step(&self) -> Result<()> {
        use crate::doors::{trusted, wanted, Did, Step};
        let config = self.config()?;
        let (Some(sites), Some(tunnels)) = (config.sites_under.clone(), config.tunnels.clone()) else {
            return Ok(());
        };
        sites.check(config.box_domain.as_deref()).map_err(fault)?;
        let Some(engine) = self.current()? else { return Ok(()) };
        let now = Date::now().as_millis() / 1000;
        let doors = wanted(&engine, now);
        let Some(mut step) = engine.doors.due(&doors, |k| trusted(&engine, k), now) else {
            return Ok(());
        };
        drop(engine);
        let api = CfApi { token: self.env.secret("TUNNEL_TOKEN")?.to_string(), tunnels };
        // a count that allows it is followed at once by the name going over
        for _ in 0..2 {
            let did = match &step {
                Step::Make(n) => Did::Made(api.sites_make(*n, &sites).await?),
                Step::Count(_, id) => Did::Counted(api.sites_count(id).await?),
                Step::Point(_, id) => {
                    api.sites_point(id, &sites).await?;
                    Did::Done
                }
                Step::Drop(_, id) => {
                    api.sites_drop(id).await?;
                    Did::Done
                }
            };
            // read again: it may have changed while Cloudflare answered
            let now = Date::now().as_millis() / 1000;
            let mut engine = self.load(&config, now)?;
            let next = engine.doors.did(&step, did, doors.len(), now);
            self.save(&engine)?;
            if matches!(step, Step::Make(_) | Step::Drop(..)) {
                self.hints_restore()?;
                for door in &doors {
                    let send = self.pace.borrow_mut().hint(door, crate::doors::HINT, now);
                    self.send_hints(&engine, door, &send);
                }
                self.hints_store()?;
            }
            match next {
                Some(n) => step = n,
                None => break,
            }
        }
        Ok(())
    }
    /// What is due of members' own domains (domains.rs), a few steps at a time
    async fn domains_step(&self) -> Result<()> {
        use crate::domains::{Did, Step};
        let config = self.config()?;
        let (Some(sites), Some(tunnels)) = (config.sites_under.clone(), config.tunnels.clone()) else {
            return Ok(());
        };
        let Some(limits) = sites.own.clone() else { return Ok(()) };
        // with nobody's domain there is nothing to read
        if self.current()?.is_none_or(|e| e.domains.is_empty()) {
            return Ok(());
        }
        // without the names log nobody loses a domain
        let members = self.accounts().await.ok();
        let api = CfApi { token: self.env.secret("TUNNEL_TOKEN")?.to_string(), tunnels };
        for _ in 0..DOMAIN_STEPS {
            let now = Date::now().as_millis() / 1000;
            let mut engine = self.load(&config, now)?;
            let before = engine.domains.clone();
            if let Some((state, _)) = &members {
                let member = |a: &str| crate::authority::key(a).is_ok_and(|k| state.access(&k, commonty_accounts_core::policy::Purpose::ReadExisting, now));
                engine.domains.tidy(member, now);
            }
            let step = engine.domains.due(&limits, now);
            if engine.domains != before {
                self.save(&engine)?;
            }
            // names lead to the tunnel, so there must be one
            let Some(step) = step.filter(|_| engine.doors.live != 0) else { break };
            let live = engine.doors.tunnels.get(&engine.doors.live).map(|t| t.id.clone()).unwrap_or_default();
            drop(engine);
            let failed = |e: worker::Error| Did::Failed(e.to_string());
            let did = match &step {
                Step::Open => api.domains_open(&live, &sites).await.map_or_else(failed, |()| Did::Done),
                Step::Look { base, hosts } => Did::Saw(api.domains_look(base, hosts, &sites).await),
                Step::Add { host, .. } => api.domains_add(host, &sites).await.map_or_else(failed, Did::Added),
                Step::Check { id, .. } => api.domains_check(id, &sites).await.map_or_else(failed, |()| Did::Done),
                Step::Drop { id } => api.domains_drop(id, &sites).await.map_or_else(failed, |()| Did::Done),
            };
            // read again: it may have changed while the others answered
            let now = Date::now().as_millis() / 1000;
            let mut engine = self.load(&config, now)?;
            engine.domains.did(&step, did, now);
            self.save(&engine)?;
        }
        Ok(())
    }
    /// Deletes the tunnels and DNS names of joined boxes that no longer take
    /// part (retired, removed, banned): their routes go with the tunnel, and
    /// its token stops working. Declared state wins: anything of the
    /// controller's making that no taking-part box has goes.
    async fn sweep_tunnels(&self) -> Result<()> {
        let config = self.config()?;
        let (Some(tunnels), Some(domain)) = (config.tunnels.clone(), config.box_domain.clone()) else {
            return Ok(());
        };
        let engine = self.load(&config, Date::now().as_millis() / 1000)?;
        let keep = crate::enrollment::tunnel_keep(&engine);
        let mut api = CfApi { token: self.env.secret("TUNNEL_TOKEN")?.to_string(), tunnels };
        let done = crate::enrollment::sweep(&mut api, &keep, &domain).await;
        for f in &done.failed {
            console_log!("box tunnels: {f}");
        }
        Ok(())
    }
    /// A box reads the signed release published for it, or one by digest:
    /// only boxes the controller knows ask, with a signed request.
    fn release_for(&self, request: &ClientRequest) -> Result<Response> {
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        request.verify(&config.control.fleet, now).map_err(fault)?;
        let engine = self.load(&config, now)?;
        if !engine.state.nodes.values().any(|n| n.key == request.subject)
            && !engine.fleet.boxes.contains_key(&request.subject)
        {
            return Response::error("not a box of this fleet", 403);
        }
        let ask: String = serde_json::from_str(&request.payload).map_err(fault)?;
        if request.operation == "installed" {
            return match config.installed.get(&ask) {
                Some(installed) => Response::from_json(&installed.signed),
                None => Response::error("box release not published", 404),
            };
        }
        match engine.releases.history.values().find(|r| crate::wire::digest(r.signed.message.as_bytes()) == ask) {
            Some(release) => Response::from_json(&release.signed),
            None => Response::error("unknown admitted release", 404),
        }
    }
    /// The ready flags of placed public services, probed (at most eight a
    /// round), on the engine the alarm holds
    /// Probes up to eight ready-checked instances (concurrent and bounded:
    /// untrusted response delays do not serialize)
    async fn probe_ready(engine: &Engine) -> Vec<(u64, u64, bool)> {
        let mut candidates: Vec<_> = engine
            .state
            .assignments
            .values()
            .filter(|a| a.desired && a.applied && a.job.is_none())
            .filter_map(|a| {
                let origin = engine.state.nodes.get(&a.box_id)?.origins.get(&a.service)?.clone();
                let readiness = engine.state.services.get(&a.service)?.contract.readiness.clone();
                Some((a.id, a.generation, origin, readiness))
            })
            .collect();
        candidates.sort_by_key(|a| (a.0 <= engine.probe_cursor, a.0));
        candidates.truncate(8);
        futures_util::future::join_all(candidates.iter().map(
            |(id, generation, origin, readiness)| async move {
                (*id, *generation, probe(origin, readiness).await)
            },
        ))
        .await
    }
    /// The front doors of boxes that place their own copies, probed at each
    /// public service's readiness path: a tunnel still pointing at the
    /// service's own port, on a box without a copy, does not answer and is
    /// not used
    async fn probe_fronts(engine: &Engine) -> std::collections::BTreeSet<(u64, u64)> {
        let mut doors: Vec<_> = engine
            .state
            .services
            .values()
            .filter(|s| s.contract.data == crate::contracts::DataClass::PublicVerified)
            .flat_map(|s| {
                let readiness = &s.contract.readiness;
                engine.fronts(s.contract.id).into_iter().filter(|f| f.1.is_none()).map(move |(b, _, origin)| (s.contract.id, b, origin, readiness.clone()))
            })
            .collect();
        // the fewest a site needs, at most eight probes a round; a visit
        // probes any other itself
        doors.sort_by_key(|d| (d.0, d.1));
        doors.truncate(8);
        futures_util::future::join_all(doors.iter().map(|(service, b, origin, readiness)| async move {
            probe(origin, readiness).await.then_some((*service, *b))
        }))
        .await
        .into_iter()
        .flatten()
        .collect()
    }
    /// The origins of a public service, those found ready first
    fn origins_of(&self, engine: &Engine, service: u64) -> Vec<(bool, String)> {
        let known = self.fronts.borrow();
        let mut list: Vec<(bool, String)> = engine
            .fronts(service)
            .into_iter()
            .map(|(b, placed, origin)| (placed.map_or_else(|| known.contains(&(service, b)), |a| a.ready), origin))
            .collect();
        list.sort_by_key(|c| !c.0);
        list
    }
    /// The probes' answers, for assignments still at the generation probed
    fn apply_probes(engine: &mut Engine, results: Vec<(u64, u64, bool)>) {
        for (id, generation, ready) in results {
            engine.probe_cursor = id;
            if let Some(a) = engine.state.assignments.get_mut(&id) {
                if a.desired && a.generation == generation {
                    a.ready = ready;
                }
            }
        }
    }
    /// A public site's instances for the Worker to route by, a minute at a
    /// time, with the visits it routed since it last asked (demand)
    fn routes(&self, service: &str, req: &Request) -> Result<Response> {
        let service: u64 = service.parse().map_err(fault)?;
        let served: u64 = req
            .url()?
            .query_pairs()
            .find(|(k, _)| k == "served")
            .and_then(|(_, v)| v.parse().ok())
            .unwrap_or(0)
            .min(100_000);
        let config = self.config()?;
        let engine = self.load(&config, Date::now().as_millis() / 1000)?;
        let Some(s) = engine.state.services.get(&service) else {
            return Response::error("unknown service", 404);
        };
        if s.contract.mode == crate::contracts::Mode::Job || s.contract.data == crate::contracts::DataClass::OwnerHardware {
            return Response::error("no public route", 404);
        }
        if s.contract.scaling.trusted_ingress {
            let mut traffic = self.traffic.borrow_mut();
            let n = traffic.entry(service).or_insert(0);
            *n = n.saturating_add(served).min(100_000);
        }
        // every healthy box that places its own copies is a front door
        // (docs/design/addresses.md, Copies across homes): it forwards to a
        // box holding a copy over the transport, so the list says nothing of
        // where copies are. A box of an older release is listed where the
        // controller placed the service. A box excluded, removed or banned is
        // gone from the next answer, and so within a minute from the Worker
        let now = Date::now().as_millis() / 1000;
        let list = self.origins_of(&engine, service);
        // they stand until the controller's next reconcile (its alarm, every
        // 30 seconds), read at this state epoch
        Response::from_json(&serde_json::json!({
            "list": list,
            "readiness": s.contract.readiness,
            "expires": now.saturating_add(30),
            "epoch": engine.state.authority_revision.max(engine.state.generation),
        }))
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
        let engine = self.load(&config, now)?;
        let contract = match engine.state.services.get(&service) {
            Some(s) => s.contract.clone(),
            None => return Response::error("unknown service", 404),
        };
        if contract.mode == crate::contracts::Mode::Job
            || contract.data == crate::contracts::DataClass::OwnerHardware
        {
            return Response::error("no public route", 404);
        }
        // the ones the alarm's probes found ready first, spread by the clock
        let mut candidates = self.origins_of(&engine, service);
        let ready = candidates.iter().filter(|c| c.0).count();
        if ready > 1 {
            let turn = (Date::now().as_millis() as usize) % ready;
            candidates[..ready].rotate_left(turn);
        }
        // Only Cloudflare ingress measures demand. A host's claimed load never
        // asks the fleet to run unbounded replicas. Counted in memory and
        // written by the alarm: a visitor never costs a state save.
        if contract.scaling.trusted_ingress {
            let mut traffic = self.traffic.borrow_mut();
            let n = traffic.entry(service).or_insert(0);
            *n = n.saturating_add(1).min(100_000);
        }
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
        for (ready, origin) in candidates {
            // readiness is recorded by the alarm's probes; one not found
            // ready yet is asked first
            if !ready && !probe(&origin, &contract.readiness).await {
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
/// One call to Cloudflare's API with the Worker's TUNNEL_TOKEN: its result
async fn cf(token: &str, method: Method, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value> {
    Ok(cf_whole(token, method, path, body).await?["result"].clone())
}
/// The whole answer (result and result_info), refused unless it succeeded
async fn cf_whole(token: &str, method: Method, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let headers = Headers::new();
    headers.set("Authorization", &format!("Bearer {token}"))?;
    headers.set("content-type", "application/json")?;
    let mut init = RequestInit::new();
    init.with_method(method).with_headers(headers);
    if let Some(b) = body {
        init.with_body(Some(worker::wasm_bindgen::JsValue::from_str(&b.to_string())));
    }
    let request = Request::new_with_init(&format!("https://api.cloudflare.com/client/v4/{path}"), &init)?;
    let mut response = bounded_fetch(request, 20).await?;
    let v: serde_json::Value = serde_json::from_slice(&bounded_body(&mut response, 256 * 1024).await?).map_err(fault)?;
    if v["success"] != serde_json::Value::Bool(true) {
        return Err(fault(format!("Cloudflare refused {path}")));
    }
    Ok(v)
}
/// Cloudflare's lists a page at a time, and deletes, for the sweep
struct CfApi {
    token: String,
    tunnels: crate::deployment::Tunnels,
}
/// At most so many steps of members' domains in one alarm
const DOMAIN_STEPS: usize = 8;
/// How a name's certificate is got: Cloudflare answers its authority's
/// question itself, once the name leads here
fn certificate() -> serde_json::Value {
    serde_json::json!({ "ssl": { "method": "http", "type": "dv", "settings": { "min_tls_version": "1.2" } } })
}
/// One DNS question, over HTTPS: its answer in the JSON form
async fn dns(name: &str, kind: &str) -> Option<serde_json::Value> {
    let headers = Headers::new();
    headers.set("accept", "application/dns-json").ok()?;
    let mut init = RequestInit::new();
    init.with_headers(headers);
    let request = Request::new_with_init(&format!("https://cloudflare-dns.com/dns-query?name={name}&type={kind}"), &init).ok()?;
    let mut response = bounded_fetch(request, 10).await.ok()?;
    serde_json::from_slice(&bounded_body(&mut response, 64 * 1024).await.ok()?).ok()
}
/// Members' own domains (domains.rs), as Cloudflare's custom hostnames
impl CfApi {
    fn hostnames(sites: &crate::doors::Sites) -> String {
        format!("zones/{}/custom_hostnames", sites.zone)
    }
    async fn domains_open(&self, live: &str, sites: &crate::doors::Sites) -> Result<()> {
        self.lead(&sites.target(), live, sites).await?;
        cf(&self.token, Method::Put, &format!("{}/fallback_origin", Self::hostnames(sites)), Some(serde_json::json!({ "origin": sites.target() }))).await?;
        Ok(())
    }
    async fn domains_look(&self, base: &str, hosts: &std::collections::BTreeMap<String, Option<String>>, sites: &crate::doors::Sites) -> crate::domains::Seen {
        use crate::domains::{at, records, At, Seen, A, CNAME, NS, TXT};
        let proof = commonty_site_names::proof_at(base);
        let (txt, ns) = futures_util::future::join(dns(&proof, "TXT"), dns(base, "NS")).await;
        let mut seen = Seen {
            proofs: txt.and_then(|v| records(&v, &proof, TXT)),
            apex: ns.and_then(|v| records(&v, base, NS)).map(|n| !n.is_empty()),
            hosts: Default::default(),
        };
        let target = sites.target();
        for (host, id) in hosts {
            let alias = dns(host, "CNAME").await.and_then(|v| records(&v, host, CNAME));
            let points = match alias {
                Some(a) if a.contains(&target) => Some(true),
                // a zone's own name leads here by the addresses it was given
                Some(a) if a.is_empty() => {
                    let (one, ours) = futures_util::future::join(dns(host, "A"), dns(&target, "A")).await;
                    let one = one.and_then(|v| records(&v, host, A));
                    let ours = ours.and_then(|v| records(&v, &target, A));
                    one.zip(ours).map(|(a, b)| a.intersection(&b).next().is_some())
                }
                Some(_) => Some(false),
                None => None,
            };
            let kept = match id {
                None => None,
                Some(id) => match cf(&self.token, Method::Get, &format!("{}/{id}", Self::hostnames(sites)), None).await {
                    Ok(v) => Some(at(&v)),
                    // refused also when it is not there: the list says which
                    Err(_) => self.domain_id(host, sites).await.ok().filter(Option::is_none).map(|_| At::None),
                },
            };
            seen.hosts.insert(host.clone(), (points, kept));
        }
        seen
    }
    async fn domain_id(&self, host: &str, sites: &crate::doors::Sites) -> Result<Option<String>> {
        let found = cf(&self.token, Method::Get, &format!("{}?hostname={host}", Self::hostnames(sites)), None).await?;
        // the filter also finds longer names
        let one = found.as_array().into_iter().flatten().find(|h| h["hostname"] == host);
        Ok(one.and_then(|h| h["id"].as_str()).map(str::to_string))
    }
    async fn domains_add(&self, host: &str, sites: &crate::doors::Sites) -> Result<String> {
        // there already: one whose adding was not written down
        if let Some(id) = self.domain_id(host, sites).await? {
            return Ok(id);
        }
        let mut body = certificate();
        body["hostname"] = host.into();
        let made = cf(&self.token, Method::Post, &Self::hostnames(sites), Some(body)).await?;
        Ok(made["id"].as_str().ok_or_else(|| fault("a name without an id"))?.to_string())
    }
    async fn domains_check(&self, id: &str, sites: &crate::doors::Sites) -> Result<()> {
        // sent as it is, it asks for the check to be made again
        cf(&self.token, Method::Patch, &format!("{}/{id}", Self::hostnames(sites)), Some(certificate())).await?;
        Ok(())
    }
    async fn domains_drop(&self, id: &str, sites: &crate::doors::Sites) -> Result<()> {
        let at = format!("{}/{id}", Self::hostnames(sites));
        match cf(&self.token, Method::Delete, &at, None).await {
            Ok(_) => Ok(()),
            // gone already?
            Err(e) => {
                let mut page = 1;
                loop {
                    let v = cf_whole(&self.token, Method::Get, &format!("{}?per_page=50&page={page}", Self::hostnames(sites)), None).await?;
                    if v["result"].as_array().into_iter().flatten().any(|h| h["id"] == id) {
                        return Err(e);
                    }
                    if page >= v["result_info"]["total_pages"].as_u64().unwrap_or(1) {
                        return Ok(());
                    }
                    page += 1;
                }
            }
        }
    }
}
/// The sites' tunnels (doors.rs)
impl CfApi {
    fn account(&self) -> String {
        format!("accounts/{}/cfd_tunnel", self.tunnels.account)
    }
    /// A tunnel nobody has the key of: one of that name left by an attempt
    /// that was not written down is deleted, never taken up
    async fn sites_make(&self, n: u64, sites: &crate::doors::Sites) -> Result<String> {
        let (account, name) = (self.account(), format!("commonty-sites-{n}"));
        let found = cf(&self.token, Method::Get, &format!("{account}?name={name}&is_deleted=false"), None).await?;
        for t in found.as_array().into_iter().flatten().filter(|t| t["name"] == name.as_str()) {
            if let Some(id) = t["id"].as_str() {
                self.sites_drop(id).await?;
            }
        }
        let made = cf(&self.token, Method::Post, &account, Some(serde_json::json!({ "name": name, "config_src": "cloudflare" }))).await?;
        let id = made["id"].as_str().ok_or_else(|| fault("a tunnel without an id"))?.to_string();
        // whatever name it comes by: a member's own domain is not under the
        // sites', and the box knows which there are
        cf(&self.token, Method::Put, &format!("{account}/{id}/configurations"), Some(serde_json::json!({ "config": { "ingress": [
            { "service": format!("http://127.0.0.1:{}", crate::doors::PORT) },
        ] } }))).await?;
        Ok(id)
    }
    async fn sites_count(&self, id: &str) -> Result<usize> {
        let on = cf(&self.token, Method::Get, &format!("{}/{id}/connections", self.account()), None).await?;
        Ok(on.as_array().map_or(0, Vec::len))
    }
    async fn sites_point(&self, id: &str, sites: &crate::doors::Sites) -> Result<()> {
        // members' domains go over with the sites' own name
        if sites.own.is_some() {
            self.lead(&sites.target(), id, sites).await?;
        }
        self.lead(&sites.name(), id, sites).await
    }
    async fn lead(&self, name: &str, id: &str, sites: &crate::doors::Sites) -> Result<()> {
        let records = format!("zones/{}/dns_records", sites.zone);
        let body = serde_json::json!({ "type": "CNAME", "name": name, "content": format!("{id}.cfargotunnel.com"), "proxied": true });
        let found = cf(&self.token, Method::Get, &format!("{records}?name={name}"), None).await?;
        match found.as_array().map(Vec::as_slice) {
            Some([]) | None => cf(&self.token, Method::Post, &records, Some(body)).await?,
            Some([one]) if one["type"] == "CNAME" && one["content"].as_str().is_some_and(|c| c.ends_with(".cfargotunnel.com")) => {
                let record = one["id"].as_str().ok_or_else(|| fault("a record without an id"))?;
                cf(&self.token, Method::Put, &format!("{records}/{record}"), Some(body)).await?
            }
            Some(_) => return Err(fault("the sites' name is in use for something else")),
        };
        Ok(())
    }
    async fn sites_drop(&self, id: &str) -> Result<()> {
        let account = self.account();
        // its connections first: a tunnel still connected is not deleted
        let _ = cf(&self.token, Method::Delete, &format!("{account}/{id}/connections"), None).await;
        cf(&self.token, Method::Delete, &format!("{account}/{id}"), None).await?;
        Ok(())
    }
}
impl crate::enrollment::Cloudflare for CfApi {
    async fn page(&mut self, what: crate::enrollment::Listing, page: u64) -> std::result::Result<(Vec<(String, String)>, u64), String> {
        let per = crate::enrollment::PER_PAGE;
        let path = match what {
            crate::enrollment::Listing::Tunnels => format!("accounts/{}/cfd_tunnel?is_deleted=false&per_page={per}&page={page}", self.tunnels.account),
            crate::enrollment::Listing::Records => format!("zones/{}/dns_records?type=CNAME&per_page={per}&page={page}", self.tunnels.zone),
        };
        let v = cf_whole(&self.token, Method::Get, &path, None).await.map_err(|e| e.to_string())?;
        let items = v["result"].as_array().into_iter().flatten()
            .filter_map(|t| Some((t["id"].as_str()?.to_string(), t["name"].as_str()?.to_string())))
            .collect();
        Ok((items, v["result_info"]["total_pages"].as_u64().unwrap_or(1)))
    }
    async fn delete(&mut self, what: crate::enrollment::Listing, id: &str) -> std::result::Result<(), String> {
        match what {
            crate::enrollment::Listing::Records => {
                cf(&self.token, Method::Delete, &format!("zones/{}/dns_records/{id}", self.tunnels.zone), None).await
            }
            crate::enrollment::Listing::Tunnels => {
                let account = format!("accounts/{}/cfd_tunnel", self.tunnels.account);
                // its connections first: a tunnel still connected is not deleted
                let _ = cf(&self.token, Method::Delete, &format!("{account}/{id}/connections"), None).await;
                cf(&self.token, Method::Delete, &format!("{account}/{id}"), None).await
            }
        }
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}
/// A box's tunnel to one port of the box
async fn set_ingress(token: &str, account: &str, id: &str, host: &str, port: u16) -> Result<()> {
    cf(token, Method::Put, &format!("{account}/{id}/configurations"), Some(serde_json::json!({ "config": { "ingress": [
        { "hostname": host, "service": format!("http://127.0.0.1:{port}") },
        { "service": "http_status:404" },
    ] } }))).await?;
    Ok(())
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
impl DurableObject for Controller {
    fn new(state: State, env: Env) -> Self {
        Self {
            state,
            env,
            accounts: std::cell::RefCell::new(None),
            traffic: std::cell::RefCell::new(Default::default()),
            swept: std::cell::Cell::new(0),
            snapshot: std::cell::RefCell::new(None),
            collected: std::cell::Cell::new(0),
            accounts_read: std::cell::Cell::new(0),
            kept: std::cell::RefCell::new(None),
            stored: std::cell::RefCell::new(None),
            slow_until: std::cell::Cell::new(0),
            slow_told: std::cell::RefCell::new(Default::default()),
            pace: std::cell::RefCell::new(Default::default()),
            hints_read: std::cell::Cell::new(false),
            fronts: Default::default(),
        }
    }
    async fn fetch(&self, mut req: Request) -> Result<Response> {
        if req.path().starts_with("/v2/route/") {
            return self.route(req).await;
        }
        if let Some(service) = req.path().strip_prefix("/v2/routes/") {
            return self.routes(service, &req);
        }
        if req.path() == "/v2/oidc/token" && req.method() == Method::Get {
            return self.oidc_token(&req).await;
        }
        if req.path() == "/v2/oidc/change" && req.method() == Method::Post {
            return self.oidc_change(req).await;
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
                quiet: None,
            })?;
            self.state.accept_websocket_with_tags(&pair.server, &[&tag]);
            self.slow_told.borrow_mut().insert(envelope.sender);
            pair.server.send(&reply)?;
            self.arm().await?;
            return Response::from_websocket(pair.client);
        }
        if req.path() == "/v2/version" {
            // the upload this Durable Object runs, as the deploy named it
            // (deploy.sh waits until it answers the new one)
            let version = self.env.var("VERSION").map(|v| v.to_string()).unwrap_or_default();
            return Response::ok(version);
        }
        if req.path() == "/v2/maintenance" {
            // Only the internal scheduled event reaches this path (outer fetch
            // rejects it); it repairs alarm exhaustion without host authority,
            // and carries the brake's flag
            let slow = req.url()?.query_pairs().find(|(k, _)| k == "slow").and_then(|(_, v)| v.parse::<u64>().ok()).unwrap_or(0);
            self.brake(slow)?;
            // an alarm still set (not overdue) does the work itself: each run
            // here read the whole state and renewed the names log window
            // every five minutes, alarm or not
            let now_ms = Date::now().as_millis() as i64;
            if self.state.storage().get_alarm().await?.is_some_and(|at| at > now_ms - 60_000) {
                return Response::ok("ok");
            }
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
                // no home is kept for a box: the boxes work homes out among
                // themselves (docs/design/addresses.md, Homes)
                let reply = self.register(&request).await?;
                self.arm().await?;
                // its tunnel follows the release it just named, forward or
                // back; one not moved now is moved when it next registers,
                // and is not routed to meanwhile unless it answers
                if let Err(e) = self.point_tunnel(&request.subject).await {
                    console_log!("box tunnel not pointed: {e}");
                }
                return Response::from_json(&reply);
            }
            if request.operation == "box-tunnel" {
                return self.box_tunnel(&request).await;
            }
            if request.operation == "sites-door" {
                return self.sites_door(&request).await;
            }
            if request.operation == "box-release" {
                let config = self.config()?;
                let now = Date::now().as_millis() / 1000;
                let signer = self.signer()?;
                let mut engine = self.load(&config, now)?;
                let reply = engine
                    .box_release(&config, &request, now, &signer)
                    .map_err(fault)?;
                self.save(&engine)?;
                self.arm().await?;
                return Response::from_json(&reply);
            }
            if matches!(request.operation.as_str(), "installed" | "release") {
                return self.release_for(&request);
            }
            if request.operation == "resource-admin" {
                let reply = self.resource_admin(&request).await?;
                self.arm().await?;
                return Response::from_json(&reply);
            }
            let config = self.config()?;
            if request.verify(&config.control.fleet, Date::now().as_millis() / 1000).is_err() {
                return Response::error("bad-request: unsigned, expired or for another fleet", 401);
            }
            // whoever asks past the pace's ceiling waits out the minute
            if let Err(wait) = self.pace.borrow_mut().ask(&request.subject, Date::now().as_millis() / 1000) {
                let headers = Headers::new();
                headers.set("Retry-After", &wait.to_string())?;
                return Ok(Response::error(format!("slow-down: asked too often; again in {wait} s"), 429)?.with_headers(headers));
            }
            // members' and admins' requests are checked against the names log
            let accounts = if matches!(
                request.operation.as_str(),
                "submit" | "renew" | "prepare" | "start" | "commit" | "approve" | "pair-lookup" | "pair-claim" | "admin-key" | "admin-boxes" | "admin" | "allowance"
                    | "box-status" | "box-owner" | "box-seal" | "job-send" | "job-stop" | "job-status" | "job-public" | "pin-unowned" | "pin-claim"
                    | "ticket-offer" | "ticket-pending" | "ticket-claim" | "runner-owner" | "git-placement"
                    | "computer-create" | "computer-change" | "computers" | "image-builds" | "game-create" | "game-change" | "game-chip-in" | "games"
                    | "job-placed" | "inspect-effect" | "target" | "inspect" | "cancel"
                    | "site-domain-add" | "site-domain-remove" | "site-domains"
            ) {
                match self.accounts().await {
                    Ok(a) => Some(a),
                    // an admin order is refused for it in words (503), not as a fault
                    Err(_) if matches!(request.operation.as_str(), "admin" | "box-status" | "box-owner" | "box-seal" | "job-send" | "job-stop" | "job-status" | "pin-unowned" | "pin-claim" | "ticket-offer" | "ticket-pending" | "ticket-claim" | "runner-owner" | "git-placement" | "computer-create" | "computer-change" | "computers" | "image-builds" | "game-create" | "game-change" | "game-chip-in" | "games"
                        | "job-placed" | "inspect-effect" | "target" | "inspect" | "cancel" | "site-domain-add" | "site-domain-remove" | "site-domains") => None,
                    Err(e) => return Err(e),
                }
            } else {
                None
            };
            let signer = self.signer()?;
            // the network a request comes from (address and network, keyed):
            // join codes and challenges are shared out by it
            let home = observed_source(&req, &signer)?;
            let now = Date::now().as_millis() / 1000;
            let mut engine = self.load(&config, now)?;
            let hinted = hint_target(&request);
            let reply = match engine.client(&config.control, &request, accounts.as_ref().map(|(s, c)| (s, *c)), &home, now, &signer) {
                Ok(reply) => reply,
                // a refusal is the asker's to read (4xx, or 503 to try
                // again), with its reason code; anything else is a fault
                Err(e) => match crate::admin::refusal(&e) {
                    Some((status, reason)) => return Response::error(reason, status),
                    None => return Err(fault(e)),
                },
            };
            // what changed is taken before the save: the save keeps a copy of
            // the engine in memory for the next request, and a copy still
            // naming a box would hint it again on every request after, each
            // hint making the box ask, which hints it again (2026-12-12)
            let net_changed = std::mem::take(&mut engine.net.changed);
            let compute_changed = std::mem::take(&mut engine.compute.changed);
            self.save(&engine)?;
            // a domain just asked for is looked at within seconds, while the
            // member is making its records
            if matches!(request.operation.as_str(), "site-domain-add" | "site-domain-remove") {
                self.arm_in(2).await?;
            }
            // boxes whose things moved on the private networks, or with new
            // orders for their computers, ask again now: a box hinted at most
            // once a minute, what is paced kept and sent by the alarm
            // (pace.rs), never dropped
            let hints: Vec<(String, &'static str)> = net_changed.into_iter().map(|k| (k, "net-v2"))
                .chain(compute_changed.into_iter().map(|k| (k, "compute-v1"))).collect();
            if !hints.is_empty() {
                self.hints_restore()?;
            }
            for (box_key, what) in hints {
                let send = self.pace.borrow_mut().hint(&box_key, what, now);
                self.send_hints(&engine, &box_key, &send);
            }
            // a hint kept is in storage before the alarm that sends it is set
            self.hints_store()?;
            if self.pace.borrow().waiting() {
                self.arm_in(30).await?;
            }
            // the box it concerns hears at once: a job for it waits, or its
            // owner changed (agents poll no more than every ten minutes)
            if let Some((box_key, what)) = hinted {
                if let Some(n) = engine.state.nodes.values().find(|n| n.key == box_key) {
                    for socket in self.state.get_websockets_with_tag(&format!("box/{}", n.id)) {
                        let _ = socket.send_with_str(what);
                    }
                }
            }
            reply
        };
        self.arm().await?;
        Response::from_json(&reply)
    }
    async fn alarm(&self) -> Result<Response> {
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        // hints paced this minute go now their boxes may be hinted again,
        // with any an object before this one kept in storage
        self.hints_restore()?;
        let due = self.pace.borrow_mut().due(now);
        if !due.is_empty() {
            if let Some(engine) = self.current()? {
                for (box_key, what) in &due {
                    self.send_hints(&engine, box_key, what);
                }
            }
        }
        self.hints_store()?;
        if self.pace.borrow().waiting() {
            self.arm_in(30).await?;
        }
        // the names log only when placement's window nears its end: a
        // users Worker outage never stops this, placement pauses at its window
        let stored = self.current()?;
        let due = stored.as_ref().is_none_or(|e| e.state.authority_until <= now.saturating_add(ACCOUNTS_WINDOW - ACCOUNTS_RENEW));
        if due {
            let _ = self.accounts().await;
        }
        // every hour: a box that left loses its tunnel and its name (a box
        // removed is refused at once anyway; this only tidies Cloudflare)
        if now >= self.swept.get().saturating_add(3600) {
            self.swept.set(now);
            if let Err(e) = self.sweep_tunnels().await {
                console_log!("box tunnels not swept: {e}");
            }
        }
        if let Err(e) = self.sites_step().await {
            console_log!("sites' tunnel: {e}");
        }
        if let Err(e) = self.domains_step().await {
            console_log!("sites' domains: {e}");
        }
        let stored = self.current()?;
        // readiness probes on what was read: they await the network, and
        // nothing may await between the read below and its save (a report
        // saved in between would be overwritten: its reply sequence reused,
        // the box refusing every later plan as stale)
        let probes = match stored.as_ref() {
            Some(e) => {
                let (probes, fronts) = futures_util::future::join(Self::probe_ready(e), Self::probe_fronts(e)).await;
                *self.fronts.borrow_mut() = fronts;
                probes
            }
            None => Vec::new(),
        };
        let now = Date::now().as_millis() / 1000;
        let stored = self.current()?;
        let mut engine = match stored.clone() {
            Some(e) => {
                if e.state.epoch != config.control.epoch {
                    return Err(fault("explicit authenticated epoch recovery required"));
                }
                e
            }
            None => config.initialize(now).map_err(fault)?,
        };
        config.pin(&mut engine, now).map_err(fault)?;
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
        Self::apply_probes(&mut engine, probes);
        for (service, n) in std::mem::take(&mut *self.traffic.borrow_mut()) {
            if engine.state.services.contains_key(&service) {
                for _ in 0..n.min(10_000) {
                    engine.state.traffic(service, now).map_err(fault)?;
                }
            }
        }
        engine.reconcile(now).map_err(fault)?;
        // what the Worker routes public sites by when this object is away
        let snapshot = crate::fallback::Snapshot::of(&engine, now);
        // boxes on a live socket keep seen/sequence there, and the clock is
        // written hourly (Engine::persisted_form): an idle alarm writes nothing
        self.save(&engine)?;
        // after the save: the KV write awaits
        // the last one written is kept in this object's own storage (strongly
        // consistent), never read back from KV (eventually consistent)
        let mut kept = self.snapshot.borrow().clone();
        if kept.is_none() {
            kept = self.routes_written();
            *self.snapshot.borrow_mut() = kept.clone();
        }
        let mut deferred = None;
        let slow = engine.slow(now);
        let decision = if slow { snapshot.decide_slow(kept.as_ref()) } else { snapshot.decide(kept.as_ref()) };
        match decision {
            crate::fallback::Write::Now => {
                if let Ok(kv) = self.env.kv("ROUTES") {
                    // as a JSON string: a value handed over as it is goes through
                    // JavaScript, where a map with number keys is written as {}
                    let text = serde_json::to_string(&snapshot).map_err(fault)?;
                    if let Ok(put) = kv.put(crate::fallback::KEY, text.clone()) {
                        if put.execute().await.is_ok() {
                            self.state.storage().sql().exec(
                                "INSERT INTO routes_written(id,value) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET value=excluded.value",
                                Some(vec![text.into()]),
                            )?;
                            *self.snapshot.borrow_mut() = Some(snapshot);
                        }
                    }
                }
            }
            // held by the minute's gap: the alarm comes back when it ends
            crate::fallback::Write::At(at) => deferred = Some(at.saturating_sub(now).max(1)),
            crate::fallback::Write::No => {}
        }
        // A wakeup is only a hint. The box sends a fresh signed report before
        // receiving a plan; hibernation attachments carry no authority.
        // Only boxes with something to hear are asked: every box asked on
        // every alarm made each alarm a report from each (live 2026-12-09).
        for socket in self.state.get_websockets() {
            let Ok(Some(c)) = socket.deserialize_attachment::<Connection>() else { continue };
            if engine.has_work_for(c.box_id) {
                let _ = socket.send_with_str("report-v2");
            }
        }
        // soon while there is work or a box may be going; otherwise rarely,
        // with jitter (requests a react; the budget is quiet-time alarms)
        let reason = engine.busy_reason(Date::now().as_millis() / 1000);
        if let Some(reason) = reason {
            if reason == "an event unacknowledged" {
                console_log!("busy: {reason}: {}", engine.unacknowledged());
            } else if reason == "recovery" {
                let seen: Vec<String> = engine.state.nodes.values().filter(|n| n.seen != 0).map(|n| format!("{} {:?} {}", n.id, n.lifecycle, n.seen)).collect();
                console_log!("busy: recovery until {} now {} clock {} seen [{}]", engine.state.recovery_until, Date::now().as_millis() / 1000, engine.state.last_clock, seen.join(", "));
            } else {
                console_log!("busy: {reason}");
            }
        }
        // slow mode: four times as long while busy
        let wait = if reason.is_some() { if slow { 120 } else { 30 } } else { 600 + (Date::now().as_millis() / 1000) % 300 };
        let wait = deferred.map_or(wait, |d| wait.min(d));
        // a change of the sites' tunnel under way goes on within the minute
        let wait = if engine.doors.busy() { wait.min(30) } else { wait };
        // a domain is looked at when it is due, never more than twice a minute
        let domain = engine.sites_under.as_ref().and_then(|s| s.own.as_ref()).and_then(|_| engine.domains.next(Date::now().as_millis() / 1000));
        let wait = domain.map_or(wait, |d| wait.min(d.max(30)));
        // a hint paced and kept goes within a minute (pace.rs)
        let wait = if self.pace.borrow().waiting() { wait.min(30) } else { wait };
        self.state.storage().set_alarm(std::time::Duration::from_secs(wait)).await?;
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
                if self.kept.borrow().is_none() {
                    if let Some((key, root, payload)) = connection.quiet.clone() {
                        let store = SqlStore::new(&self.state);
                        let slow = self.state.storage().sql().exec("SELECT value FROM slow WHERE id=1", None)?.to_array::<TextRow>()?;
                        let slow = slow.first().and_then(|r| r.value.parse::<u64>().ok()).unwrap_or(0).max(self.slow_until.get());
                        if slow <= now
                            && store.root().map_err(fault)?.is_some_and(|r| crate::wire::digest(r.as_bytes()) == root)
                            && crate::wire::digest(req.payload.as_bytes()) == payload
                            && req.sender == connection.box_id
                            && req.epoch == connection.epoch
                            && req.sequence >= connection.sequence
                            && req.operation == "report-v2"
                            && req.verify(&key, &config.control.fleet, "control-v2", now).is_ok()
                        {
                            connection.sequence = req.sequence;
                            connection.seen = now;
                            socket.serialize_attachment(connection)?;
                            return socket.send_with_str("alive-v2");
                        }
                    }
                }
                let engine = self.load(&config, now)?;
                // in slow mode a box not yet told hears it in a plan
                let untold = engine.slow(now) && !self.slow_told.borrow().contains(&connection.box_id);
                if let Some(node) = engine.state.nodes.get(&connection.box_id).filter(|_| !untold) {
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
                        connection.quiet = self.stored.borrow().as_ref().and_then(|(_, m)| serde_json::to_string(m).ok()).map(|root| {
                            (node.key.clone(), crate::wire::digest(root.as_bytes()), crate::wire::digest(req.payload.as_bytes()))
                        });
                        socket.serialize_attachment(connection)?;
                        return socket.send_with_str("alive-v2");
                    }
                }
            }
        }
        // a report this socket already carried (the box sent it again before
        // its reply came): the reply is on its way on the same socket, and a
        // second copy would only be refused by the box as stale
        if let Ok(req) = serde_json::from_slice::<Envelope>(&bytes) {
            if connection.sequence > 0 && req.sender == connection.box_id && req.sequence == connection.sequence {
                return Ok(());
            }
        }
        match self
            .report(&bytes, Some((connection.box_id, connection.epoch)))
            .await
        {
            Ok(reply) => {
                let req: Envelope = serde_json::from_slice(&bytes).map_err(fault)?;
                self.slow_told.borrow_mut().insert(connection.box_id);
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
        self.persist_attachment(&socket)?;
        // a box went: look again when it would count as lost
        self.arm_in(150).await?;
        socket.close(Some(if code == 1000 { 1000 } else { 1001 }), Some("closed"))
    }
    async fn websocket_error(&self, socket: WebSocket, _error: Error) -> Result<()> {
        self.persist_attachment(&socket)?;
        socket.close(Some(1011), Some("connection error"))
    }
}

/// Which box a client request concerns, and what to tell it: a job sent to
/// it, or its owner changed. Read from the request before the engine takes
/// it; the hint carries no authority (the box asks the controller).
fn hint_target(request: &ClientRequest) -> Option<(String, &'static str)> {
    let v: serde_json::Value = serde_json::from_str(&request.payload).ok()?;
    let body = |v: &serde_json::Value| -> Option<serde_json::Value> {
        v.get("body").and_then(|b| b.as_str()).and_then(|b| serde_json::from_str(b).ok())
    };
    let key = |v: &serde_json::Value| v.get("box_key").and_then(|k| k.as_str()).map(str::to_string);
    match request.operation.as_str() {
        "job-send" => body(&v).as_ref().and_then(key).map(|k| (k, "job-v2")),
        "job-stop" => body(&v).as_ref().and_then(|b| b.get(0)).and_then(|k| k.as_str()).map(|k| (k.to_string(), "job-v2")),
        "job-public" => key(&v).map(|k| (k, "job-v2")),
        "box-owner" | "box-seal" => body(&v).as_ref().and_then(key).map(|k| (k, "owner-v2")),
        "pin-claim" | "ticket-claim" => key(&v).map(|k| (k, "owner-v2")),
        _ => None,
    }
}

/// Where a join code is asked from, as "address/network": an IPv4 address and
/// its /24, or an IPv6 /64 and its /48, each keyed so no address is stored.
/// Empty when Cloudflare names none.
fn observed_source(req: &Request, signer: &ed25519_dalek::SigningKey) -> Result<String> {
    use ed25519_dalek::Signer;
    let ip = req
        .headers()
        .get("CF-Connecting-IP")?
        .and_then(|s| s.parse::<std::net::IpAddr>().ok());
    let (fine, coarse) = match ip {
        Some(std::net::IpAddr::V4(ip)) => ([vec![4], ip.octets().to_vec()].concat(), [vec![4], ip.octets()[..3].to_vec()].concat()),
        Some(std::net::IpAddr::V6(ip)) => ([vec![6], ip.octets()[..8].to_vec()].concat(), [vec![6], ip.octets()[..6].to_vec()].concat()),
        None => return Ok(String::new()),
    };
    let keyed = |what: &[u8], bytes: Vec<u8>| {
        let mut message = b"commonty observed network source v1\0".to_vec();
        message.extend_from_slice(what);
        message.extend(bytes);
        crate::wire::digest(&signer.sign(&message).to_bytes())
    };
    Ok(format!("{}/{}", keyed(b"fine", fine), keyed(b"coarse", coarse)))
}
