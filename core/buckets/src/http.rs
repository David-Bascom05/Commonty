//! The HTTP front. It serves what it is bound to: the app binds loopback only.

use crate::s3::{Error, Reply, Server, MAX_BODY};
use crate::sigv4::Raw;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use axum::Router;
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

async fn handle(State(server): State<Arc<Server>>, request: Request) -> Response {
    let (head, body) = request.into_parts();
    let headers: Vec<(String, String)> = head
        .headers
        .iter()
        .map(|(n, v)| (n.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let Ok(body) = axum::body::to_bytes(body, MAX_BODY).await else {
        return answer(Error(400, "EntityTooLarge", "A request's body is at most 128 MiB: upload in parts").reply());
    };
    let reply = tokio::task::spawn_blocking(move || {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let raw = Raw {
            method: head.method.as_str(),
            path: head.uri.path(),
            query: head.uri.query().unwrap_or(""),
            headers: &headers,
        };
        server.respond(&raw, body.to_vec(), time)
    })
    .await;
    match reply {
        Ok(r) => answer(r),
        Err(_) => answer(Error(500, "InternalError", "The request failed").reply()),
    }
}

pub fn router(server: Arc<Server>) -> Router {
    Router::new().fallback(handle).with_state(server)
}
