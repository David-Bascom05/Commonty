//! Asking a site's server for what no file of the site answers
//! (docs/design/sites.md, A site with a server). One connection a request, so
//! nothing of one visitor's is left in another's; the box reads no body, and
//! keeps none.

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::Response;
use axum::Router;
use commonty_buckets::public::{self, Answer, Chunks};
use commonty_sites::pass::{answered, asked, not_running, Passed};
use commonty_sites::serve::{router, says, too_much, Sites};
use http_body_util::{BodyExt, Limited};
use hyper_util::rt::TokioIo;
use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The most a visitor may send at once: the tunnel carries 100 MB.
pub const MOST_SENT: usize = 100 << 20;
/// Requests one site's server answers at the same time on this box, and all
/// sites' together.
pub const AT_ONCE: usize = 128;
pub const ALL_AT_ONCE: usize = 1_024;
/// How long a server may take to begin its answer. The tunnel waits 100 s.
pub const BEGINS: Duration = Duration::from_secs(60);

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

pub type Connecting = Pin<Box<dyn Future<Output = io::Result<Box<dyn Stream>>> + Send>>;

/// The servers running on this box.
pub trait Servers: Send + Sync {
    /// A new connection to the server of one deployment.
    fn connect(&self, to: &Passed) -> Connecting;
}

struct Forward {
    sites: Arc<Sites>,
    servers: Arc<dyn Servers>,
    begins: Duration,
    all: Arc<Semaphore>,
    /// By site; one nobody asks for now is forgotten.
    each: Mutex<HashMap<String, Weak<Semaphore>>>,
}

/// The sites, and their servers for what no file answers. Serve it as
/// [`router`]'s.
pub fn with_servers(sites: Arc<Sites>, chunks: Arc<dyn Chunks>, servers: Arc<dyn Servers>, begins: Duration) -> Router {
    let forward = Forward { sites: sites.clone(), servers, begins, all: Arc::new(Semaphore::new(ALL_AT_ONCE)), each: Mutex::default() };
    router(sites, chunks).layer(from_fn_with_state(Arc::new(forward), pass))
}

fn pairs(h: &HeaderMap) -> Vec<(String, String)> {
    h.iter().map(|(n, v)| (n.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect()
}

fn write(to: &mut HeaderMap, headers: Vec<(String, String)>) {
    to.clear();
    for (n, v) in headers {
        // added, not set: an answer has a line for each cookie
        if let (Ok(n), Ok(v)) = (HeaderName::try_from(n), HeaderValue::from_bytes(v.as_bytes())) {
            to.append(n, v);
        }
    }
}

fn own(a: Answer) -> Response {
    let bytes = if let public::Body::Bytes(b) = a.body { b } else { Vec::new() };
    let mut r = Response::new(Body::from(bytes));
    *r.status_mut() = axum::http::StatusCode::from_u16(a.status).unwrap_or(axum::http::StatusCode::BAD_GATEWAY);
    write(r.headers_mut(), a.headers);
    r
}

impl Forward {
    fn permit(&self, label: &str) -> Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)> {
        let one = {
            let mut each = self.each.lock().unwrap_or_else(PoisonError::into_inner);
            match each.get(label).and_then(Weak::upgrade) {
                Some(s) => s,
                None => {
                    each.retain(|_, s| s.strong_count() > 0);
                    let s = Arc::new(Semaphore::new(AT_ONCE));
                    each.insert(label.into(), Arc::downgrade(&s));
                    s
                }
            }
        };
        // the site's first: one that is full takes none of the others' places
        Some((one.try_acquire_owned().ok()?, self.all.clone().try_acquire_owned().ok()?))
    }

    async fn ask(&self, to: &Passed, request: Request) -> Result<Response, Answer> {
        let failed = |e: String| {
            eprintln!("commonty-site-box: the server of {}: {e}", to.label);
            says(502, "This site's server did not answer")
        };
        let stream = self.servers.connect(to).await.map_err(|_| not_running())?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.map_err(|e| failed(e.to_string()))?;
        tokio::spawn(connection);
        let answer = sender.send_request(request).await.map_err(|e| failed(e.to_string()))?;
        Ok(answer.map(Body::new))
    }
}

async fn pass(State(f): State<Arc<Forward>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, request: Request, next: Next) -> Response {
    let (mut head, body) = request.into_parts();
    let headers = pairs(&head.headers);
    let uri = head.uri.clone();
    let method = head.method.clone();
    let req = public::Request {
        method: method.as_str(),
        host: headers.iter().find(|(n, _)| n == "host").map_or("", |(_, v)| v.as_str()),
        path: uri.path(),
        query: uri.query().unwrap_or(""),
        headers: &headers,
        address: peer.ip(),
    };
    let Some(to) = f.sites.passes(&req) else { return next.run(Request::from_parts(head, body)).await };
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let Some(who) = f.sites.take(&to.label, &req, 0, time) else { return own(too_much()) };
    let long = req.header("content-length").and_then(|l| l.trim().parse::<u64>().ok()).is_some_and(|l| l > MOST_SENT as u64);
    if long {
        return own(says(413, "At most 100 MiB can be sent at once"));
    }
    let Some(permit) = f.permit(&to.label) else { return own(too_much()) };
    write(&mut head.headers, asked(&req));
    head.uri = uri.path_and_query().map_or_else(|| "/".parse(), |p| p.as_str().parse()).unwrap_or_default();
    head.version = axum::http::Version::HTTP_11;
    head.extensions.clear();
    let request = Request::from_parts(head, Body::new(Limited::new(body, MOST_SENT)));
    let mut answer = match tokio::time::timeout(f.begins, f.ask(&to, request)).await {
        Ok(Ok(a)) => a,
        Ok(Err(a)) => return own(a),
        Err(_) => return own(says(504, "This site's server took too long")),
    };
    f.sites.opened(&to.label, to.preview, &req, answer.status().as_u16(), time);
    let headers = answered(&to, &pairs(answer.headers()));
    write(answer.headers_mut(), headers);
    answer.extensions_mut().clear();
    answer.map(|b| {
        // the place is given back once the answer is sent, or its visitor gone
        Body::new(b.map_frame(move |frame| {
            let _held = &permit;
            f.sites.sent(&to.label, who, frame.data_ref().map_or(0, |d| d.len() as u64));
            frame
        }))
    })
}
