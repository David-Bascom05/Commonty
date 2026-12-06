//! SQLite DO serialization: there is no await between reading the snapshot and
//! committing it. One SQL write commits reservations, sequence journal and
//! signed replies together; output gates prevent replies before durable commit.
use crate::{
    service::{self, Config, State as Snapshot},
    wire::{Envelope, MAX_WIRE},
};
use futures_util::StreamExt;
use worker::*;
fn fault(e: impl ToString) -> Error {
    Error::RustError(e.to_string())
}
#[event(fetch)]
async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    if req.path().starts_with("/v2/")
        && !matches!(
            req.path().as_str(),
            "/v2/maintenance" | "/v2/authority-changed"
        )
    {
        return env
            .durable_object("CONTROL_V2")?
            .get_by_name("fleet")?
            .fetch_with_request(req)
            .await;
    }
    if req.path() != "/exchange" || req.method() != Method::Post {
        return Response::error("not found", 404);
    }
    env.durable_object("CONTROL")?
        .get_by_name("fleet")?
        .fetch_with_request(req)
        .await
}
#[durable_object]
pub struct Control {
    state: State,
    env: Env,
}
#[derive(serde::Deserialize)]
struct Row {
    snapshot: String,
}
impl Control {
    fn config(&self) -> Result<Config> {
        let config: Config =
            serde_json::from_str(&self.env.var("PINNED_CONFIG")?.to_string()).map_err(fault)?;
        config.validate().map_err(fault)?;
        Ok(config)
    }
    fn load(&self, config: &Config, now: u64) -> Result<Snapshot> {
        let sql = self.state.storage().sql();
        sql.exec("CREATE TABLE IF NOT EXISTS control_state (id INTEGER PRIMARY KEY CHECK(id=1), snapshot TEXT NOT NULL)",None)?;
        let rows = sql
            .exec("SELECT snapshot FROM control_state WHERE id=1", None)?
            .to_array::<Row>()?;
        match rows.first() {
            Some(row) => serde_json::from_str(&row.snapshot).map_err(fault),
            None => Snapshot::new(config, now).map_err(fault),
        }
    }
    fn save(&self, snapshot: &Snapshot) -> Result<()> {
        let data = serde_json::to_string(snapshot).map_err(fault)?;
        // Bound the initial snapshot adapter below SQLite's 2 MB row limit.
        // Exhaustion fails before emitting a new plan. Normalize tables before
        // raising this cap; never drop replay/fencing state to make room.
        if data.len() > 1024 * 1024 {
            return Err(fault("durable state budget exhausted"));
        }
        self.state.storage().sql().exec("INSERT INTO control_state(id,snapshot) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET snapshot=excluded.snapshot",Some(vec![data.into()]))?;
        Ok(())
    }
}
impl DurableObject for Control {
    fn new(state: State, env: Env) -> Self {
        Self { state, env }
    }
    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let length = req
            .headers()
            .get("content-length")?
            .and_then(|s| s.parse::<usize>().ok());
        if !matches!(length,Some(n) if n<=MAX_WIRE) {
            return Response::error("bounded content-length required", 413);
        }
        let mut stream = req.stream()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            if chunk.len() > MAX_WIRE.saturating_sub(bytes.len()) {
                return Response::error("too large", 413);
            }
            bytes.extend_from_slice(&chunk);
        }
        let request: Envelope = match serde_json::from_slice(&bytes) {
            Ok(x) => x,
            Err(_) => return Response::error("invalid envelope", 400),
        };
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        let mut snapshot = self.load(&config, now)?;
        let seed: [u8; 32] = hex::decode(self.env.secret("CONTROLLER_SEED")?.to_string())
            .map_err(fault)?
            .try_into()
            .map_err(|_| fault("controller key length"))?;
        let key = ed25519_dalek::SigningKey::from_bytes(&seed);
        let reply = match service::exchange(&config, &mut snapshot, &request, now, &key) {
            Ok(r) => r,
            Err(_) => return Response::error("request refused", 403),
        };
        self.save(&snapshot)?;
        // Every successful request rearms maintenance. Alarm retry exhaustion is
        // also repaired by this path, without using a box as authority.
        self.state
            .storage()
            .set_alarm(std::time::Duration::from_secs(30))
            .await?;
        Response::from_json(&reply)
    }
    async fn alarm(&self) -> Result<Response> {
        let config = self.config()?;
        let now = Date::now().as_millis() / 1000;
        let mut snapshot = self.load(&config, now)?;
        service::reconcile(&config, &mut snapshot, now).map_err(fault)?;
        self.save(&snapshot)?;
        self.state
            .storage()
            .set_alarm(std::time::Duration::from_secs(30))
            .await?;
        Response::ok("ok")
    }
}

#[event(scheduled)]
async fn watchdog(_event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    if let Ok(namespace) = env.durable_object("CONTROL_V2") {
        if let Ok(stub) = namespace.get_by_name("fleet") {
            let _ = stub.fetch_with_str("https://internal/v2/maintenance").await;
        }
    }
}
