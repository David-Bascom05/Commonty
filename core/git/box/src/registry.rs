// Public packages for stock clients (docs/design/ci.md, Packages), read-only
// and anonymous, from the repository's signed package records: npm's
// registry, PyPI's simple index (PEP 503 and 691), cargo's sparse index and
// the OCI distribution API's pulls. Files are the repository's Git LFS
// objects, served by `lfs_object` once this box has checked them; a file it
// has not is left out. Publishing is never here: it is the owner's device's
// (commonty git package-publish).
//
//   npm      <site>/api/packages/<owner>/<repo>/npm/
//   pypi     <site>/api/packages/<owner>/<repo>/pypi/simple/
//   cargo    sparse+<site>/api/packages/<owner>/<repo>/cargo/
//   oci      <host>/<owner>/<repo>/<image>:<tag>

use crate::scan::{Entry, Shared};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use commonty_git::packages::{self, File};
use serde_json::{json, Value};
use std::sync::Arc;

type App = Arc<Shared>;

pub fn routes(r: Router<App>) -> Router<App> {
    let mut r = r
        .route("/api/v1/repos/{owner}/{repo}/packages", get(list))
        // a name, a scoped name, a tarball, a scoped tarball
        .route("/api/packages/{owner}/{repo}/npm/{a}", get(npm))
        .route("/api/packages/{owner}/{repo}/npm/{a}/{b}", get(npm_scoped))
        .route("/api/packages/{owner}/{repo}/npm/{a}/{b}/{c}", get(npm_tarball))
        .route("/api/packages/{owner}/{repo}/npm/{a}/{b}/{c}/{d}", get(npm_scoped_tarball))
        .route("/api/packages/{owner}/{repo}/pypi/simple", get(pypi_root))
        .route("/api/packages/{owner}/{repo}/pypi/simple/", get(pypi_root))
        .route("/api/packages/{owner}/{repo}/pypi/simple/{project}", get(pypi_project))
        .route("/api/packages/{owner}/{repo}/pypi/simple/{project}/", get(pypi_project))
        .route("/api/packages/{owner}/{repo}/pypi/files/{oid}/{file}", get(pypi_file))
        .route("/api/packages/{owner}/{repo}/cargo/config.json", get(cargo_config))
        .route("/api/packages/{owner}/{repo}/cargo/{*path}", get(cargo_index))
        .route("/v2/", get(oci_base));
    // an image's name of 1 to 4 parts, each route its own: a catch-all under
    // /v2/ would take a member named v2's repositories' git routes, which
    // these leave to backtrack to
    for depth in 1..=4 {
        let image: String = (0..depth).map(|i| format!("/{{n{i}}}")).collect();
        for tail in ["manifests/{reference}", "blobs/{reference}", "tags/list"] {
            r = r.route(&format!("/v2/{{owner}}/{{repo}}{image}/{tail}"), get(oci));
        }
    }
    r
}

fn entry(app: &App, o: &str, r: &str) -> Option<Entry> {
    app.entry(o, r.strip_suffix(".git").unwrap_or(r))
}

fn base(app: &App, e: &Entry) -> String {
    format!("{}/{}/{}.git/info/lfs/objects", app.public_url, e.card.owner, e.card.name)
}

// a file's address, once this box holds it whole
fn url<'a>(app: &'a App, e: &'a Entry) -> impl Fn(&File) -> Option<String> + 'a {
    let b = base(app, e);
    move |f: &File| e.lfs.contains_key(&f.oid).then(|| format!("{b}/{}", f.oid))
}

fn out(code: StatusCode, kind: &'static str, body: impl Into<Body>) -> Response {
    let mut r = Response::new(body.into());
    *r.status_mut() = code;
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    // never kept by a cache in front: a repository gone private serves
    // nothing more of it
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
    r
}

fn json_out(code: StatusCode, v: Value) -> Response {
    out(code, "application/json", v.to_string())
}

fn missing() -> Response {
    json_out(StatusCode::NOT_FOUND, json!({ "error": "Not found" }))
}

// The repository's packages for its page: every version, its files' addresses
async fn list(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    let Some(e) = entry(&app, &o, &r) else { return missing() };
    let u = url(&app, &e);
    let all: Vec<Value> = e
        .packages
        .iter()
        .map(|p| {
            json!({
                "kind": p.kind, "name": p.name, "version": p.version, "published": p.published,
                "files": p.files.iter().map(|f| json!({ "name": f.name, "oid": f.oid, "size": f.size, "url": u(f) })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json_out(StatusCode::OK, json!({ "schema": 1, "packages": all }))
}

async fn npm(State(app): State<App>, Path((o, r, name)): Path<(String, String, String)>) -> Response {
    packument(&app, &o, &r, &name)
}

async fn npm_scoped(State(app): State<App>, Path((o, r, scope, name)): Path<(String, String, String, String)>) -> Response {
    packument(&app, &o, &r, &format!("{scope}/{name}"))
}

fn packument(app: &App, o: &str, r: &str, name: &str) -> Response {
    let Some(e) = entry(app, o, r) else { return missing() };
    // the tarball under the registry's own address, as npm wants it
    let registry = format!("{}/api/packages/{}/{}/npm", app.public_url, e.card.owner, e.card.name);
    let v = packages::npm_packument(&e.packages, name, &|f: &File| e.lfs.contains_key(&f.oid).then(|| format!("{registry}/{name}/-/{}", f.name)));
    match v {
        Some(v) => json_out(StatusCode::OK, v),
        None => missing(),
    }
}

async fn npm_tarball(State(app): State<App>, Path((o, r, name, dash, file)): Path<(String, String, String, String, String)>) -> Response {
    tarball(&app, &o, &r, &name, &dash, &file)
}

async fn npm_scoped_tarball(State(app): State<App>, Path((o, r, scope, name, dash, file)): Path<(String, String, String, String, String, String)>) -> Response {
    tarball(&app, &o, &r, &format!("{scope}/{name}"), &dash, &file)
}

// a tarball's bytes are the repository's Git LFS object
fn tarball(app: &App, o: &str, r: &str, name: &str, dash: &str, file: &str) -> Response {
    let Some(e) = entry(app, o, r) else { return missing() };
    let f = e.packages.iter().filter(|p| dash == "-" && p.kind == "npm" && p.name == name).flat_map(|p| p.files.iter()).find(|f| f.name == file);
    match f.and_then(|f| url(app, &e)(f)) {
        Some(u) => (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, u)]).into_response(),
        None => missing(),
    }
}

const PYPI_JSON: &str = "application/vnd.pypi.simple.v1+json";

fn wants_json(h: &HeaderMap) -> bool {
    h.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|a| a.contains(PYPI_JSON))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

async fn pypi_root(State(app): State<App>, Path((o, r)): Path<(String, String)>, h: HeaderMap) -> Response {
    let Some(e) = entry(&app, &o, &r) else { return missing() };
    let names = packages::pypi_projects(&e.packages);
    if wants_json(&h) {
        let projects: Vec<Value> = names.iter().map(|n| json!({ "name": n })).collect();
        return out(StatusCode::OK, PYPI_JSON, json!({ "meta": { "api-version": "1.1" }, "projects": projects }).to_string());
    }
    let mut html = String::from("<!DOCTYPE html>\n<html><head><meta name=\"pypi:repository-version\" content=\"1.1\"><title>Simple index</title></head><body>\n");
    for n in names {
        html.push_str(&format!("<a href=\"{0}/\">{0}</a>\n", esc(&n)));
    }
    html.push_str("</body></html>\n");
    out(StatusCode::OK, "text/html; charset=utf-8", html)
}

async fn pypi_project(State(app): State<App>, Path((o, r, project)): Path<(String, String, String)>, h: HeaderMap) -> Response {
    let Some(e) = entry(&app, &o, &r) else { return missing() };
    // pip reads a file's name from its address's last part
    let files = format!("{}/api/packages/{}/{}/pypi/files", app.public_url, e.card.owner, e.card.name);
    let v = packages::pypi_project(&e.packages, &project, &|f: &File| e.lfs.contains_key(&f.oid).then(|| format!("{files}/{}/{}", f.oid, f.name)));
    let Some(v) = v else { return missing() };
    if wants_json(&h) {
        return out(StatusCode::OK, PYPI_JSON, v.to_string());
    }
    let mut html = format!(
        "<!DOCTYPE html>\n<html><head><meta name=\"pypi:repository-version\" content=\"1.1\"><title>Links for {0}</title></head><body>\n<h1>Links for {0}</h1>\n",
        esc(v["name"].as_str().unwrap_or_default())
    );
    for f in v["files"].as_array().into_iter().flatten() {
        let rp = f["requires-python"].as_str().map(|r| format!(" data-requires-python=\"{}\"", esc(r))).unwrap_or_default();
        html.push_str(&format!(
            "<a href=\"{}#sha256={}\"{rp}>{}</a><br>\n",
            esc(f["url"].as_str().unwrap_or_default()),
            esc(f["hashes"]["sha256"].as_str().unwrap_or_default()),
            esc(f["filename"].as_str().unwrap_or_default())
        ));
    }
    html.push_str("</body></html>\n");
    out(StatusCode::OK, "text/html; charset=utf-8", html)
}

async fn pypi_file(State(app): State<App>, Path((o, r, oid, file)): Path<(String, String, String, String)>) -> Response {
    let Some(e) = entry(&app, &o, &r) else { return missing() };
    let f = e.packages.iter().filter(|p| p.kind == "pypi").flat_map(|p| p.files.iter()).find(|f| f.oid == oid && f.name == file);
    match f.and_then(|f| url(&app, &e)(f)) {
        Some(u) => (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, u)]).into_response(),
        None => missing(),
    }
}

// cargo reads each .crate at the repository's Git LFS object of its checksum
async fn cargo_config(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    let Some(e) = entry(&app, &o, &r) else { return missing() };
    json_out(StatusCode::OK, json!({ "dl": format!("{}/{{sha256-checksum}}", base(&app, &e)) }))
}

async fn cargo_index(State(app): State<App>, Path((o, r, path)): Path<(String, String, String)>) -> Response {
    let Some(e) = entry(&app, &o, &r) else { return missing() };
    let name = path.rsplit('/').next().unwrap_or_default();
    if name.is_empty() || packages::cargo_index_path(name) != path.to_ascii_lowercase() {
        return missing();
    }
    match packages::cargo_index(&e.packages, name, &|f| e.lfs.contains_key(&f.oid)) {
        Some(lines) => out(StatusCode::OK, "text/plain; charset=utf-8", lines),
        None => missing(),
    }
}

fn oci_err(code: StatusCode, what: &str, why: &str) -> Response {
    let mut r = json_out(code, json!({ "errors": [{ "code": what, "message": why }] }));
    r.headers_mut().insert("docker-distribution-api-version", HeaderValue::from_static("registry/2.0"));
    r
}

async fn oci_base() -> Response {
    let mut r = json_out(StatusCode::OK, json!({}));
    r.headers_mut().insert("docker-distribution-api-version", HeaderValue::from_static("registry/2.0"));
    r
}

// <owner>/<repo>/<image...>/manifests/<ref>, /blobs/<digest>, /tags/list
async fn oci(State(app): State<App>, Path(params): Path<Vec<(String, String)>>, uri: axum::http::Uri) -> Response {
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let (Some(o), Some(r)) = (get("owner"), get("repo")) else {
        return oci_err(StatusCode::NOT_FOUND, "NAME_UNKNOWN", "an image is <owner>/<repo>/<name>");
    };
    let image: Vec<&str> = (0..4).filter_map(|i| get(&format!("n{i}"))).collect();
    let image = image.join("/");
    let reference = get("reference").unwrap_or_default();
    let what = if uri.path().ends_with("/tags/list") {
        "tags"
    } else if uri.path().contains("/manifests/") {
        "manifests"
    } else {
        "blobs"
    };
    let image = image.as_str();
    let Some(e) = entry(&app, o, r) else {
        return oci_err(StatusCode::NOT_FOUND, "NAME_UNKNOWN", "no such public repository");
    };
    match what {
        "manifests" => match packages::oci_manifest(&e.packages, image, reference) {
            // a manifest is served only when every blob it names is here
            Some((media, body, digest)) if manifest_whole(&e, image, body) => {
                let mut resp = Response::new(Body::from(body.to_string()));
                let h = resp.headers_mut();
                for (k, v) in [("content-type", media), ("docker-content-digest", digest), ("docker-distribution-api-version", "registry/2.0")] {
                    if let Ok(v) = HeaderValue::from_str(v) {
                        h.insert(k, v);
                    }
                }
                h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
                h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
                resp
            }
            _ => oci_err(StatusCode::NOT_FOUND, "MANIFEST_UNKNOWN", "no such manifest"),
        },
        "blobs" => match packages::oci_blob(&e.packages, image, reference).and_then(|f| url(&app, &e)(f)) {
            Some(u) => (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, u)]).into_response(),
            None => oci_err(StatusCode::NOT_FOUND, "BLOB_UNKNOWN", "no such blob"),
        },
        _ => {
            let tags: Vec<&str> = e.packages.iter().filter(|p| p.kind == "oci" && p.name == image).map(|p| p.version.as_str()).collect();
            if tags.is_empty() {
                return oci_err(StatusCode::NOT_FOUND, "NAME_UNKNOWN", "no such image");
            }
            let mut r = json_out(StatusCode::OK, json!({ "name": format!("{o}/{r}/{image}"), "tags": tags }));
            r.headers_mut().insert("docker-distribution-api-version", HeaderValue::from_static("registry/2.0"));
            r
        }
    }
}

fn manifest_whole(e: &Entry, image: &str, body: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(body) else { return false };
    std::iter::once(&v["config"])
        .chain(v["layers"].as_array().into_iter().flatten())
        .filter_map(|d| d["digest"].as_str())
        .all(|d| packages::oci_blob(&e.packages, image, d).is_some_and(|f| e.lfs.contains_key(&f.oid)))
}
