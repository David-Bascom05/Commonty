//! What commonty-git-box promises: read-only and anonymous, never a push; only
//! repositories it has found served, under a name in any case; JSON any page
//! may read; not ready until a first scan; and send limits that end slow
//! readers and count one IPv6 site as one client.

use commonty_git_box::http::{client_key, keeps_up, router, send_deadline};
use commonty_git_box::names::{File, Names};
use commonty_git_box::scan::Shared;
use commonty_git_box::Config;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn temp(tag: &str) -> tempfile::TempDir {
    tempfile::Builder::new().prefix(tag).tempdir().unwrap()
}

fn serve(shared: Arc<Shared>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            axum::serve(l, router(shared)).await.unwrap();
        });
    });
    format!("http://{addr}")
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

#[test]
fn a_config_needs_only_its_folders_and_address() {
    let c: Config = serde_json::from_str(r#"{"data":"/d","state":"/s","listen":"127.0.0.1:1"}"#).unwrap();
    assert_eq!(c.public_url, "https://git.commonty.org");
    assert_eq!(c.every, 30);
    assert!(c.admin_keys.is_empty());
    // no way to know whose names are whose is an error, not a guess
    assert!(c.names().is_err());
    let bad: Config = serde_json::from_str(r#"{"data":"/d","state":"/s","listen":"x","users_url":"http://127.0.0.1:1","users_owner":"zz"}"#).unwrap();
    assert!(bad.names().is_err());
}

#[test]
fn a_names_file_maps_usernames_to_keys_and_skips_junk() {
    let dir = temp("names");
    let p = dir.path().join("names");
    std::fs::write(&p, format!("ann {}\nbroken line\nbob nothex\n", "ab".repeat(32))).unwrap();
    let mut f = File::new(p);
    assert_eq!(f.root_of("ann"), None);
    f.refresh();
    assert_eq!(f.root_of("ann"), Some([0xab; 32]));
    assert_eq!(f.root_of("bob"), None);
    assert_eq!(f.root_of("broken"), None);
}

#[test]
fn sends_end_for_readers_that_fall_behind() {
    assert_eq!(send_deadline(0), Duration::from_secs(10));
    assert_eq!(send_deadline(100 << 20), Duration::from_secs(110));
    assert!(keeps_up(10, 0));
    assert!(keeps_up(20, 10 << 20));
    assert!(!keeps_up(20, (10 << 20) - 1));
    assert!(keeps_up(u64::MAX, u64::MAX));
}

#[test]
fn one_ipv6_site_is_one_client() {
    assert_eq!(client_key("203.0.113.7"), "203.0.113.7");
    assert_eq!(client_key("2001:db8:1:2::1"), client_key("2001:db8:1:ffff::9"));
    assert_eq!(client_key("2001:db8:1:2::1"), "2001:db8:1::/48");
    assert_ne!(client_key("2001:db8:1::1"), client_key("2001:db8:2::1"));
    assert_eq!(client_key("not an ip"), "");
}

#[test]
fn nothing_is_ready_until_the_first_scan() {
    let state = temp("box-state");
    let shared = Arc::new(Shared::new(state.path(), "https://git.example.org/"));
    assert_eq!(shared.public_url, "https://git.example.org");
    let url = serve(shared.clone());
    let a = agent();
    assert_eq!(a.get(format!("{url}/api/v1/health")).call().unwrap().status().as_u16(), 503);
    shared.scanned.store(true, Ordering::Release);
    let mut r = a.get(format!("{url}/api/v1/health")).call().unwrap();
    assert_eq!(r.status().as_u16(), 200);
    let v: serde_json::Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
    assert_eq!(v["ready"], true);
}

#[test]
fn only_found_repositories_are_served_and_never_pushed_to() {
    let state = temp("box-state");
    let shared = Arc::new(Shared::new(state.path(), "https://git.example.org"));
    assert!(shared.entry("ann", "demo").is_none());
    let url = serve(shared);
    let a = agent();

    let r = a.get(format!("{url}/api/v1/repos/ann/demo")).call().unwrap();
    assert_eq!(r.status().as_u16(), 404);
    // JSON for any page: no cookies, any origin
    assert_eq!(r.headers().get("access-control-allow-origin").unwrap(), "*");
    assert!(r.headers().keys().all(|k| !k.as_str().contains("cookie")));
    let r = a.get(format!("{url}/ann/demo.git/info/refs?service=git-upload-pack")).call().unwrap();
    assert_eq!(r.status().as_u16(), 404);

    let r = a.post(format!("{url}/ann/demo.git/git-receive-pack")).send("").unwrap();
    assert_eq!(r.status().as_u16(), 403);

    // the site's files: never outside the site, and none without one
    assert_eq!(a.get(format!("{url}/_/..%2f..%2fetc%2fpasswd")).call().unwrap().status().as_u16(), 404);
    assert_eq!(a.get(format!("{url}/_/app.js")).call().unwrap().status().as_u16(), 404);
}

#[test]
fn search_answers_empty_and_refuses_long_queries() {
    let state = temp("box-state");
    let url = serve(Arc::new(Shared::new(state.path(), "https://git.example.org")));
    let a = agent();
    let mut r = a.get(format!("{url}/api/v1/search/repos?q=anything")).call().unwrap();
    assert_eq!(r.status().as_u16(), 200);
    let v: serde_json::Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
    assert_eq!(v["total"], 0);
    let long = "a".repeat(300);
    assert_eq!(a.get(format!("{url}/api/v1/search/repos?q={long}")).call().unwrap().status().as_u16(), 400);
    assert_eq!(a.get(format!("{url}/api/v1/search/code?q={long}")).call().unwrap().status().as_u16(), 400);
}
