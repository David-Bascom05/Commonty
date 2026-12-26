//! The HTTP front. It serves what it is bound to: the app binds loopback only.

use crate::public::{self, Chunks, Public};
use crate::s3::{Error, Reply, Server, MAX_BODY};
use crate::sigv4::Raw;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use axum::Router;
use futures_util::StreamExt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn answer(reply: Reply) -> Response {
    let mut r = Response::new(Body::from(reply.body));
    *r.status_mut() = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (n, v) in reply.headers {
        if let (Ok(n), Ok(v)) = (HeaderName::try_from(n), HeaderValue::from_str(&v)) {
            r.headers_mut().insert(n, v);
        }
    }
    r
}

fn raw<'a>(head: &'a axum::http::request::Parts, headers: &'a [(String, String)]) -> Raw<'a> {
    Raw { method: head.method.as_str(), path: head.uri.path(), query: head.uri.query().unwrap_or(""), headers }
}

async fn handle(State(server): State<Arc<Server>>, request: Request) -> Response {
    let (head, body) = request.into_parts();
    let headers: Vec<(String, String)> = head
        .headers
        .iter()
        .map(|(n, v)| (n.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let time = now();
    let (checking, head, headers) = (server.clone(), Arc::new(head), Arc::new(headers));
    let asked = (head.clone(), headers.clone());
    let admitted = tokio::task::spawn_blocking(move || checking.admits(&raw(&asked.0, &asked.1), time)).await;
    match admitted {
        Ok(Ok(())) => {}
        Ok(Err(refused)) => return answer(refused),
        Err(_) => return answer(Error(500, "InternalError", "The request failed").reply()),
    }
    let Ok(body) = axum::body::to_bytes(body, MAX_BODY).await else {
        return answer(Error(400, "EntityTooLarge", "A request's body is at most 128 MiB: upload in parts").reply());
    };
    let reply = tokio::task::spawn_blocking(move || server.respond(&raw(&head, &headers), body.to_vec(), time)).await;
    match reply {
        Ok(r) => answer(r),
        Err(_) => answer(Error(500, "InternalError", "The request failed").reply()),
    }
}

pub fn router(server: Arc<Server>) -> Router {
    Router::new().fallback(handle).with_state(server)
}

type Answers = dyn Fn(&public::Request, u64) -> public::Answer + Send + Sync;

struct Served {
    answers: Box<Answers>,
    chunks: Arc<dyn Chunks>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

async fn serve(State(served): State<Arc<Served>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, request: Request) -> Response {
    let (head, _) = request.into_parts();
    let headers: Vec<(String, String)> = head
        .headers
        .iter()
        .map(|(n, v)| (n.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let answering = served.clone();
    let reply = tokio::task::spawn_blocking(move || {
        let host = headers.iter().find(|(n, _)| n == "host").map_or("", |(_, v)| v.as_str());
        let req = public::Request {
            method: head.method.as_str(),
            host,
            path: head.uri.path(),
            query: head.uri.query().unwrap_or(""),
            headers: &headers,
            address: peer.ip(),
        };
        (answering.answers)(&req, now())
    })
    .await;
    let Ok(reply) = reply else {
        return answer(Error(500, "InternalError", "The request failed").reply());
    };
    let body = match reply.body {
        public::Body::Bytes(b) => Body::from(b),
        public::Body::Chunks(parts) => {
            let chunks = served.chunks.clone();
            // a chunk that is not what the list says ends the answer short of
            // its length, which every client takes as a failure
            let parts = futures_util::stream::iter(parts).then(move |(chunk, from, to)| {
                let chunks = chunks.clone();
                async move {
                    tokio::task::spawn_blocking(move || public::checked(&*chunks, &chunk, from, to))
                        .await
                        .ok()
                        .flatten()
                        .ok_or_else(|| std::io::Error::other("a chunk is missing or altered"))
                }
            });
            Body::from_stream(parts)
        }
    };
    let mut r = Response::new(body);
    *r.status_mut() = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (n, v) in reply.headers {
        if let (Ok(n), Ok(v)) = (HeaderName::try_from(n), HeaderValue::from_str(&v)) {
            r.headers_mut().insert(n, v);
        }
    }
    r
}

/// Serve with `into_make_service_with_connect_info::<SocketAddr>()`: the
/// address is counted in memory against abuse, and kept nowhere.
pub fn public_router(public: Arc<Public>, chunks: Arc<dyn Chunks>) -> Router {
    answering(move |req, time| public.serve(req, time), chunks)
}

/// The same for anything that answers with chunks (commonty-sites).
pub fn answering(
    answers: impl Fn(&public::Request, u64) -> public::Answer + Send + Sync + 'static,
    chunks: Arc<dyn Chunks>,
) -> Router {
    Router::new().fallback(serve).with_state(Arc::new(Served { answers: Box::new(answers), chunks }))
}
