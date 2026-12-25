//! A deployment opened on the member's own device, for a browser there and
//! nobody else (docs/design/sites.md, Previews only for members). No box is
//! told of it and nothing here leaves the device.

use crate::record::{Deployment, Live, Record};
use crate::serve::{Sites, Taken};
use commonty_buckets::http::answering;
use commonty_buckets::public::{Answer, Chunks, Request};
use ed25519_dalek::SigningKey;
use std::future::pending;
use std::io::{Error, Result};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One nobody looked at for so long is closed.
pub const UNUSED: Duration = Duration::from_secs(3600);

/// Serves `d` until `stands` says no or nobody asked for `unused`, and gives
/// its address. `secret` is random and used once: the address follows from
/// it, so only who was given the address gets an answer. Another account of
/// this computer, or a page open in the same browser, can reach the port but
/// not name the site.
pub fn open(d: Deployment, chunks: Arc<dyn Chunks>, secret: &[u8; 32], unused: Duration, stands: impl Fn() -> bool + Send + 'static) -> Result<String> {
    // signed by a key that is gone after this, never by the device's: a
    // record that names a members' preview must be worth nothing to a box
    let key = SigningKey::from_bytes(secret);
    let by = key.verifying_key().to_bytes();
    let domain = format!("{}.localhost", hex::encode(&by[..16]));
    let site = d.site.clone();
    let deployment = d.sign(&key);
    let live = Live { site: site.clone(), number: 1, production: Some(deployment.id()), recent: vec![deployment.id()], ..Live::default() };
    let sites = Sites::new(&domain, vec![]);
    sites.add(&site, by, vec![by]);
    if sites.switch(&site, &live.sign(&key), &mut |_| Some(deployment.clone())) != Taken::Yes {
        return Err(Error::other("not a deployment that can be shown"));
    }

    let (four, six) = listen()?;
    let port = four.local_addr()?.port();
    let began = Instant::now();
    let last = Arc::new(AtomicU64::new(0));
    let asked = last.clone();
    let app = answering(
        move |req: &Request, _| {
            asked.store(began.elapsed().as_millis() as u64, Ordering::Relaxed);
            private(sites.serve(req))
        },
        chunks,
    );
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    std::thread::Builder::new().name("site-preview".into()).spawn(move || {
        rt.block_on(async {
            let on = |l: Option<TcpListener>| {
                let app = app.clone().into_make_service_with_connect_info::<SocketAddr>();
                async move {
                    if let Some(l) = l.and_then(|l| tokio::net::TcpListener::from_std(l).ok()) {
                        let _ = axum::serve(l, app).await;
                    }
                    pending::<()>().await
                }
            };
            let over = async {
                while stands() && began.elapsed().saturating_sub(Duration::from_millis(last.load(Ordering::Relaxed))) < unused {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            };
            tokio::select! {
                () = on(Some(four)) => {}
                () = on(six) => {}
                () = over => {}
            }
        });
        // and with it every connection still open
        rt.shutdown_background();
    })?;
    Ok(format!("http://{site}.{domain}:{port}/"))
}

/// The same port on both loopback addresses: a browser may try either, and
/// one left free could be taken by another account of this computer.
fn listen() -> Result<(TcpListener, Option<TcpListener>)> {
    let mut why = Error::other("no free port");
    for _ in 0..20 {
        let four = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let six = match TcpListener::bind((Ipv6Addr::LOCALHOST, four.local_addr()?.port())) {
            Ok(l) => Some(l),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                why = e;
                continue;
            }
            // a computer without IPv6
            Err(_) => None,
        };
        for l in std::iter::once(&four).chain(&six) {
            l.set_nonblocking(true)?;
        }
        return Ok((four, six));
    }
    Err(why)
}

/// Not kept by the browser, not told to the sites it links to, and of no use
/// to another page; over the member's own headers.
fn private(mut a: Answer) -> Answer {
    for (name, value) in [("cache-control", "no-store"), ("referrer-policy", "same-origin"), ("cross-origin-resource-policy", "same-origin")] {
        a.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        a.headers.push((name.into(), value.into()));
    }
    // a member's CORS header would let any page that has the address read it
    a.headers.retain(|(n, _)| !n.to_ascii_lowercase().starts_with("access-control-"));
    a
}
