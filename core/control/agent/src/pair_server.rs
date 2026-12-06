//! Loopback-only physical pairing endpoint, exposed through this box's tunnel.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use commonty_control_agent::v2::Config;
use commonty_control_worker::pairing::{PairCode, PairRequest, PairState};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
struct Service {
    config: Config,
    journal: PathBuf,
    authority: String,
    signer: ed25519_dalek::SigningKey,
    serial: tokio::sync::Mutex<()>,
    budget: Arc<tokio::sync::Semaphore>,
}
async fn limit(
    State(service): State<Arc<Service>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let Ok(_permit) = service.budget.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    match tokio::time::timeout(Duration::from_secs(15), next.run(request)).await {
        Ok(reply) => reply,
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}
async fn enroll(State(service): State<Arc<Service>>, Json(request): Json<PairRequest>) -> Response {
    let Ok(_guard) = service.serial.try_lock() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let outcome = (|| -> Result<_, String> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(service.journal.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| e.to_string())?;
        let mut state: PairState =
            serde_json::from_slice(&fs::read(&service.journal).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let reply = state.cosign(&request, &service.authority, &service.signer, super::now()?)?;
        // Commit before returning the signature. A crash during/after fsync
        // yields either refusal or the exact cached response on retry.
        commonty_control_agent::save_value(&service.journal, &state)?;
        Ok(reply)
    })();
    match outcome {
        Ok(reply) => Json(reply).into_response(),
        Err(_) => StatusCode::FORBIDDEN.into_response(),
    }
}
// No command, filename, destination, or shell expression comes from the
// caller. The fixed executable verifies job signatures and sealed deliveries.
// Both input and output are bounded; dropping this future kills the child.
async fn executor(
    command: &'static str,
    input: &[u8],
    output_limit: usize,
) -> Result<Vec<u8>, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut child = tokio::process::Command::new("/run/current-system/sw/bin/commonty-ci-executor")
        .arg(command)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "executor unavailable")?;
    let mut stdin = child.stdin.take().ok_or("executor input")?;
    let stdout = child.stdout.take().ok_or("executor output")?;
    let write = async {
        stdin.write_all(input).await?;
        stdin.shutdown().await
    };
    let read = async {
        let mut bytes = Vec::new();
        stdout
            .take(output_limit as u64 + 1)
            .read_to_end(&mut bytes)
            .await?;
        Ok::<_, std::io::Error>(bytes)
    };
    let (_, bytes) = tokio::try_join!(write, read).map_err(|_| "executor IO")?;
    if bytes.len() > output_limit {
        return Err("executor output bounds".into());
    }
    if !child.wait().await.map_err(|_| "executor status")?.success() {
        return Err("executor rejected request".into());
    }
    // Only validated JSON is reflected; never stderr or child diagnostics.
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .map_err(|_| "executor response encoding")?;
    Ok(bytes)
}
async fn transport(State(service): State<Arc<Service>>) -> Response {
    use ed25519_dalek::Signer;
    let result = async {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Public {
            encryption_key: String,
            protocol: u32,
        }
        let public: Public = serde_json::from_slice(&executor("transport-info", &[], 1024).await?)
            .map_err(|_| "transport encoding")?;
        let journal_path = service.journal.with_file_name("journal.json");
        let journal: commonty_control_agent::v2::Journal =
            serde_json::from_slice(&fs::read(journal_path).map_err(|_| "journal unavailable")?)
                .map_err(|_| "journal encoding")?;
        let installed = journal
            .releases
            .admitted
            .get(&service.config.box_name)
            .ok_or("installed descriptor absent")?;
        if fs::canonicalize("/run/current-system").map_err(|_| "running system")?
            != std::path::Path::new(&installed.system)
        {
            return Err("installed release changed".into());
        }
        let mut info = commonty_control_worker::protocol::BoxTransport {
            fleet: service.config.fleet.clone(),
            box_key: hex::encode(service.signer.verifying_key().to_bytes()),
            box_epoch: service.config.box_epoch,
            release: installed.release.clone(),
            encryption_key: public.encryption_key,
            protocol: public.protocol,
            signature: String::new(),
        };
        info.signature = hex::encode(service.signer.sign(&info.bytes()?).to_bytes());
        info.verify(
            &service.config.fleet,
            &info.box_key,
            service.config.box_epoch,
            &installed.release,
        )?;
        Ok::<_, String>(info)
    }
    .await;
    match result {
        Ok(info) => Json(info).into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}
async fn forward(command: &'static str, bytes: axum::body::Bytes) -> Response {
    match executor(command, &bytes, 512 * 1024).await {
        Ok(reply) => (
            [
                (axum::http::header::CONTENT_TYPE, "application/json"),
                (axum::http::header::CACHE_CONTROL, "no-store"),
            ],
            reply,
        )
            .into_response(),
        Err(_) => StatusCode::FORBIDDEN.into_response(),
    }
}
async fn stage(bytes: axum::body::Bytes) -> Response {
    forward("secure-stage", bytes).await
}
async fn store(bytes: axum::body::Bytes) -> Response {
    forward("blob-store", bytes).await
}
async fn read(bytes: axum::body::Bytes) -> Response {
    forward("blob-read", bytes).await
}
pub fn run(args: &[String], config: &Config) -> Result<(), String> {
    let signer = ed25519_dalek::SigningKey::from_bytes(&commonty_control_worker::authority::key(
        fs::read_to_string(&args[4])
            .map_err(|e| e.to_string())?
            .trim(),
    )?);
    let journal = PathBuf::from(&args[3]);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(journal.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    // Cross-process coordination protects console rotation against a request
    // being consumed by a concurrently running server.
    if args[1] == "pair-console" {
        lock.lock().map_err(|e| e.to_string())?;
        if let Ok(bytes) = fs::read(&journal) {
            let state: PairState = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if state.used.is_some() {
                return Err("pairing already consumed; ownership recovery requires its enrolled owner/admin".into());
            }
        }
        let mut seed = [0; 32];
        File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut seed))
            .map_err(|e| e.to_string())?;
        let code = PairCode {
            version: 1,
            endpoint: config
                .pair_endpoint
                .clone()
                .ok_or("pairing endpoint not installed")?,
            fleet: config.fleet.clone(),
            box_key: hex::encode(signer.verifying_key().to_bytes()),
            box_epoch: 1,
            expires: super::now()?.checked_add(300).ok_or("clock exhausted")?,
            secret: hex::encode(seed),
        };
        commonty_control_agent::save_value(&journal, &code.state()?)?;
        // Never stdout, journald, an HTTP response, or a named account session.
        let mut console = OpenOptions::new()
            .write(true)
            .open("/dev/console")
            .map_err(|e| e.to_string())?;
        console
            .write_all(b"\nCommonty one-time physical pairing code (expires in five minutes):\n")
            .map_err(|e| e.to_string())?;
        let encoded = serde_json::to_vec(&code).map_err(|e| e.to_string())?;
        console.write_all(&encoded).map_err(|e| e.to_string())?;
        let mut qr = std::process::Command::new("qrencode")
            .args(["-t", "ANSIUTF8", "-m", "1"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::from(
                console.try_clone().map_err(|e| e.to_string())?,
            ))
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        qr.stdin
            .take()
            .ok_or("QR stdin")?
            .write_all(&encoded)
            .map_err(|e| e.to_string())?;
        if !qr.wait().map_err(|e| e.to_string())?.success() {
            return Err("console QR rendering failed".into());
        }
        console.write_all(b"\n").map_err(|e| e.to_string())?;
        console.flush().map_err(|e| e.to_string())?;
        return Ok(());
    }
    // The server opens the same lock for every request, rather than holding it
    // while idle, so console provisioning remains possible during service life.
    drop(lock);
    let service = Arc::new(Service {
        config: config.clone(),
        journal,
        authority: config.authority_key.clone(),
        signer,
        serial: tokio::sync::Mutex::new(()),
        budget: Arc::new(tokio::sync::Semaphore::new(2)),
    });
    let mut app = Router::new().route(
        "/v1/enroll",
        post(enroll).layer(DefaultBodyLimit::max(600000)),
    );
    if config
        .contracts
        .iter()
        .any(|c| c.adapter == commonty_control_worker::contracts::Adapter::Ci)
    {
        app = app
            .route("/v1/ci/transport", get(transport))
            .route(
                "/v1/ci/stage",
                post(stage).layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
            )
            .route(
                "/v1/ci/blob-store",
                post(store).layer(DefaultBodyLimit::max(360000)),
            )
            .route(
                "/v1/ci/blob-read",
                post(read).layer(DefaultBodyLimit::max(2048)),
            );
    }
    let app = app
        .layer(middleware::from_fn_with_state(service.clone(), limit))
        .with_state(service);
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:9142")
                .await
                .map_err(|e| e.to_string())?;
            axum::serve(listener, app).await.map_err(|e| e.to_string())
        })
}
