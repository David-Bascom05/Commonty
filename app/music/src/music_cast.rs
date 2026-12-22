//! The network side of casting to UPnP and Sonos renderers (music.md,
//! Casting and speakers), on `commonty-music-cast`'s rules: the SSDP search
//! over UDP and the SOAP call over HTTP. Only addresses of this network are
//! asked; a reply or a control that is not is dropped before anything is sent.
// not called from the window yet: the output picker and the LAN address that serves the audio are the next step
#![allow(dead_code)]
use commonty_music_cast::found::{self, Renderer};
use commonty_music_cast::soap::Call;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// Most renderers one search keeps.
pub const MOST_RENDERERS: usize = 64;
const MOST_ANSWER: u64 = 256 * 1024;

fn get(url: &str, limit: Duration) -> Result<String, String> {
    let (host, port, path) = found::split_http(url).ok_or("not an address")?;
    let ip: IpAddr = host.parse().map_err(|_| "a name, not an address")?;
    let mut s = TcpStream::connect_timeout(&SocketAddr::new(ip, port), limit).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(limit)).and_then(|_| s.set_write_timeout(Some(limit))).map_err(|e| e.to_string())?;
    write!(s, "GET {path} HTTP/1.0\r\nHost: {host}:{port}\r\nUser-Agent: Commonty\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    read_body(s)
}

fn read_body(mut s: TcpStream) -> Result<String, String> {
    let mut raw = Vec::new();
    (&mut s).take(MOST_ANSWER).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").ok_or("an answer without a head")?;
    let status: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or("an answer without a status")?;
    if !(200..300).contains(&status) && status != 500 { return Err(format!("the renderer answered {status}")); }
    Ok(body.to_string())
}

/// A SOAP call to a renderer's control address (one that `read_description`
/// gave: on the renderer's own host). A 500 carries a SOAP fault, read by the caller.
pub fn send(control: &str, call: &Call, limit: Duration, loopback_ok: bool) -> Result<String, String> {
    let (host, port, path) = found::split_http(control).ok_or("not an address")?;
    let ip: IpAddr = host.parse().map_err(|_| "a name, not an address")?;
    if !(found::on_this_network(ip) || loopback_ok && ip.is_loopback()) { return Err("not an address of this network".into()); }
    let mut s = TcpStream::connect_timeout(&SocketAddr::new(ip, port), limit).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(limit)).and_then(|_| s.set_write_timeout(Some(limit))).map_err(|e| e.to_string())?;
    write!(s, "POST {path} HTTP/1.0\r\nHost: {host}:{port}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nSOAPACTION: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        call.action, call.body.len(), call.body).map_err(|e| e.to_string())?;
    read_body(s)
}

/// Renderers on this network: the search sent to the multicast group (and
/// `also`, an address to ask directly), replies collected for `wait`, each
/// described by what it serves at its LOCATION, refused unless it is a renderer.
pub fn discover(also: Option<SocketAddr>, wait: Duration, loopback_ok: bool) -> Vec<Renderer> {
    let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return Vec::new() };
    let _ = sock.set_multicast_ttl_v4(2);
    let req = found::search_request();
    let _ = sock.send_to(req.as_bytes(), (found::SSDP_GROUP, found::SSDP_PORT));
    if let Some(a) = also { let _ = sock.send_to(req.as_bytes(), a); }
    let until = Instant::now() + wait;
    let mut seen: Vec<found::Reply> = Vec::new();
    let mut buf = [0u8; 4096];
    while Instant::now() < until && seen.len() < MOST_RENDERERS {
        let _ = sock.set_read_timeout(Some(until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1))));
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
        let reply = if loopback_ok && from.ip().is_loopback() { found::read_reply_from(&text, from.ip(), true) } else { found::read_reply(&text, from.ip()) };
        if let Some(r) = reply { if !seen.iter().any(|s| s.location == r.location) { seen.push(r); } }
    }
    seen.iter().filter_map(|r| {
        let desc = get(&r.location, Duration::from_secs(3)).ok()?;
        found::read_description(&desc, &r.location)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_music_cast::soap;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    // a renderer on loopback: a description at /desc.xml, a transport control that answers SOAP and logs what it is sent
    // what the renderer was sent: the SOAP action and the body
    type Sent = Arc<Mutex<Vec<(String, String)>>>;
    fn renderer() -> (u16, Sent) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let seen = seen.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut first = String::new();
                    r.read_line(&mut first).unwrap();
                    let (mut action, mut len) = (String::new(), 0usize);
                    loop {
                        let mut l = String::new();
                        if r.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" { break; }
                        let low = l.to_lowercase();
                        if let Some(v) = low.strip_prefix("soapaction:") { action = v.trim().to_string(); }
                        if let Some(v) = low.strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
                    }
                    let mut body = vec![0u8; len];
                    let _ = r.read_exact(&mut body);
                    let mut c = c;
                    if first.starts_with("GET /desc.xml") {
                        let d = String::from("<root><device><friendlyName>Test renderer</friendlyName><manufacturer>Acme</manufacturer><modelName>R1</modelName><UDN>uuid:T1</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/ctl</controlURL></service></serviceList></device></root>");
                        let _ = write!(c, "HTTP/1.0 200 OK\r\ncontent-length: {}\r\n\r\n{d}", d.len());
                    } else if first.starts_with("POST /ctl") {
                        seen.lock().unwrap().push((action, String::from_utf8_lossy(&body).into_owned()));
                        let b = "<s:Envelope><s:Body><u:PlayResponse/></s:Body></s:Envelope>";
                        let _ = write!(c, "HTTP/1.0 200 OK\r\ncontent-length: {}\r\n\r\n{b}", b.len());
                    } else { let _ = write!(c, "HTTP/1.0 404 Not Found\r\n\r\n"); }
                });
            }
        });
        (port, log)
    }

    #[test]
    fn a_renderer_that_answers_the_search_is_found_described_and_told_what_to_play() {
        let (port, log) = renderer();
        // the renderer's SSDP answer, from a socket of its own to the one that searched
        let ssdp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let ssdp_addr = ssdp.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            if let Ok((_, from)) = ssdp.recv_from(&mut buf) {
                let reply = format!("HTTP/1.1 200 OK\r\nLOCATION: http://127.0.0.1:{port}/desc.xml\r\nST: urn:schemas-upnp-org:service:AVTransport:1\r\nUSN: uuid:T1::x\r\n\r\n");
                let _ = ssdp.send_to(reply.as_bytes(), from);
            }
        });
        let found = discover(Some(ssdp_addr), Duration::from_millis(800), true);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].name.as_str(), found[0].id.as_str()), ("Test renderer", "uuid:T1"));
        assert_eq!(found[0].transport, format!("http://127.0.0.1:{port}/ctl"));
        // told what to play and to play it
        let uri = "http://192.168.1.2:5000/cast/abc/audio";
        send(&found[0].transport, &soap::set_uri(uri, "<DIDL-Lite/>"), Duration::from_secs(2), true).unwrap();
        let ans = send(&found[0].transport, &soap::play(), Duration::from_secs(2), true).unwrap();
        assert!(ans.contains("PlayResponse"));
        let l = log.lock().unwrap();
        assert!(l[0].0.contains("setavtransporturi") && l[0].1.contains(uri) && l[0].1.contains("&lt;DIDL-Lite/&gt;"), "{l:?}");
        assert!(l[1].0.contains("#play"));
    }

    #[test]
    fn a_control_that_is_not_on_this_network_is_not_called_and_nothing_found_is_none() {
        let quick = Duration::from_millis(200);
        assert!(send("http://8.8.8.8/ctl", &soap::play(), quick, false).is_err());
        assert!(send("http://printer.local/ctl", &soap::play(), quick, false).is_err());
        assert!(send("https://192.168.1.2/ctl", &soap::play(), quick, false).is_err());
        // loopback is this computer, not the network: refused unless a test says so
        let (port, log) = renderer();
        assert_eq!(send(&format!("http://127.0.0.1:{port}/ctl"), &soap::play(), quick, false), Err("not an address of this network".to_string()));
        assert!(log.lock().unwrap().is_empty(), "nothing was sent");
        // a search that nothing answers finds nothing
        assert!(discover(None, Duration::from_millis(100), false).is_empty());
    }
}
