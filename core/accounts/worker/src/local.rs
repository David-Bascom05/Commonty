// The Worker's logic behind plain HTTP on this machine: for the end-to-end
// test, and for trying the app and the command against a users service that
// is not deployed. One request at a time, as the Durable Object takes them;
// what it would store is kept in memory.

use crate::service::Service;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// what the Durable Object would have stored, for answers that ask to read
// it (`need`, `list`)
type Kept = Mutex<std::collections::BTreeMap<String, String>>;

fn one(stream: TcpStream, service: &Mutex<Service>, ahead: &AtomicU64, kept: &Kept) -> std::io::Result<()> {
    // the peer as the Worker's CF-Connecting-IP names it
    let source = stream.peer_addr().ok().map(|a| a.ip().to_string());
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let mut length = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                length = v.trim().parse().unwrap_or(0);
            }
        }
    }
    if length > 1 << 20 {
        return Ok(());
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (target.clone(), None),
    };
    let reply = {
        let mut s = service.lock().unwrap_or_else(|e| e.into_inner());
        let t = now() + ahead.load(Ordering::SeqCst);
        // closed accounts whose time is up expire first, on their own (closing.rs)
        let expired = s.expire_due(t);
        {
            let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
            for (k, v) in &expired.put {
                kept.insert(k.clone(), v.clone());
            }
            for k in &expired.delete {
                kept.remove(k);
            }
        }
        // an allowance check needs the storage Worker's current boxes list
        if let Some(url) = s.allowance_boxes_due(&path, t) {
            if let Some(text) = crate::allowance::fetch_boxes(&url) {
                s.set_allowance_boxes(&text, t);
            }
        }
        let mut reply = s.handle_from(source.as_deref(), &method, &path, query.as_deref(), &body, t, &mut rand_core::OsRng);
        // as the glue does: what a cold start does not load is read, handed
        // over, and the request asked again
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..3 {
            if reply.need.is_empty() && reply.list.is_none() {
                break;
            }
            for k in std::mem::take(&mut reply.need) {
                s.supply(&k, kept.get(&k).cloned());
            }
            if let Some(p) = reply.list.take() {
                let keys = kept.keys().filter(|k| k.starts_with(&p)).cloned().collect();
                s.supply_list(&p, keys);
            }
            reply = s.handle(&method, &path, query.as_deref(), &body, t, &mut rand_core::OsRng);
        }
        for (k, v) in &reply.writes.put {
            kept.insert(k.clone(), v.clone());
        }
        for k in &reply.writes.delete {
            kept.remove(k);
        }
        reply
    };
    let mut out = stream;
    let headers: String = if path == crate::held::PAGE_PATH {
        crate::held::PAGE_HEADERS.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect()
    } else {
        "content-type: application/json\r\n".into()
    };
    write!(
        out,
        "HTTP/1.1 {} X\r\n{}content-length: {}\r\nconnection: close\r\n\r\n",
        reply.status,
        headers,
        reply.body.len()
    )?;
    out.write_all(reply.body.as_bytes())?;
    out.flush()
}

// serve on 127.0.0.1 (a free port); the address and the service, to look into
pub fn serve(service: Service) -> std::io::Result<(SocketAddr, Arc<Mutex<Service>>)> {
    let service = Arc::new(Mutex::new(service));
    let addr = serve_at("127.0.0.1:0", service.clone())?;
    Ok((addr, service))
}

// serve with a clock the test moves on: the seconds in `ahead` are added to
// every request's time (a week's wait, without the week)
pub fn serve_ahead(service: Service) -> std::io::Result<(SocketAddr, Arc<Mutex<Service>>, Arc<AtomicU64>)> {
    let service = Arc::new(Mutex::new(service));
    let ahead = Arc::new(AtomicU64::new(0));
    let addr = serve_with(TcpListener::bind("127.0.0.1:0")?, service.clone(), ahead.clone())?;
    Ok((addr, service, ahead))
}

// the same on a given address (tests across machines: tests/storage)
pub fn serve_at(listen: &str, service: Arc<Mutex<Service>>) -> std::io::Result<SocketAddr> {
    serve_with(TcpListener::bind(listen)?, service, Arc::new(AtomicU64::new(0)))
}

fn serve_with(listener: TcpListener, service: Arc<Mutex<Service>>, ahead: Arc<AtomicU64>) -> std::io::Result<SocketAddr> {
    let addr = listener.local_addr()?;
    std::thread::spawn(move || {
        let kept = Kept::default();
        for stream in listener.incoming().flatten() {
            if let Err(e) = one(stream, &service, &ahead, &kept) {
                eprintln!("users (local): {e}");
            }
        }
    });
    Ok(addr)
}

// What is due for the mail Worker at `now`, sent to it at `mail` (its base
// URL) and the answers taken in: what the Durable Object does after each
// request and at its alarm. How many requests were sent.
pub fn pump(service: &Mutex<Service>, mail: &str, now: u64) -> usize {
    let due = service
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .mail_due(now, self::now(), &mut rand_core::OsRng);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .build()
        .into();
    let n = due.len();
    for r in due {
        let status = agent
            .post(&format!("{}{}", mail.trim_end_matches('/'), r.path))
            .header("content-type", "application/json")
            .send(r.body.as_bytes())
            .map(|a| a.status().as_u16())
            .unwrap_or(0);
        service
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mail_answered(r.target, status, now);
    }
    n
}

// the same every second, on the clock, for a service tried by hand
pub fn pump_forever(service: Arc<Mutex<Service>>, mail: String) {
    std::thread::spawn(move || loop {
        pump(&service, &mail, now());
        std::thread::sleep(std::time::Duration::from_secs(1));
    });
}
