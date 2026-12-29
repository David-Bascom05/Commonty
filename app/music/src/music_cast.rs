//! The network side of casting to UPnP and Sonos renderers (music.md,
//! Casting and speakers), on `commonty-music-cast`'s rules: the SSDP search
//! over UDP and the SOAP call over HTTP. Only addresses of this network are
//! asked; a reply or a control that is not is dropped before anything is sent.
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


/// Where a speaker is: its state, position and length.
pub struct Where { pub state: Option<String>, pub ms: Option<u64>, pub length: Option<u64> }

/// A cast going on: the speaker, the address serving it, the song's look.
pub struct Cast {
    pub renderer: Renderer,
    serve: crate::music_cast_serve::Serve,
    loopback_ok: bool,
}

const CALL: Duration = Duration::from_secs(4);

fn mime_of(t: &commonty_music_core::entry::Track) -> &'static str {
    use commonty_music_core::tags::Container as C;
    if t.codec == commonty_music_core::tags::Codec::Aac && t.container == C::Unknown { return "audio/aac"; }
    match t.container { C::Mp3 => "audio/mpeg", C::Mp4 => "audio/mp4", C::Flac => "audio/flac", C::Ogg => "audio/ogg", C::Wav | C::Aiff => "audio/wav", C::Unknown => "audio/mpeg" }
}

/// This computer's address as the speaker sees it: the one a route to it leaves by.
fn my_address_towards(ip: IpAddr) -> std::io::Result<IpAddr> {
    let s = UdpSocket::bind(if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
    s.connect((ip, 9))?;
    Ok(s.local_addr()?.ip())
}

fn ok(answer: Result<String, String>) -> Result<(), String> {
    let a = answer?;
    match commonty_music_cast::soap::fault(&a) { Some((code, why)) => Err(format!("the speaker refused ({code}) {why}")), None => Ok(()) }
}

impl Cast {
    /// Send `item` to `renderer`: serve its audio to that speaker only, tell the speaker where to fetch it, play.
    pub fn start(renderer: Renderer, item: &commonty_music_play::Item, loopback_ok: bool) -> Result<Cast, String> {
        use commonty_music_cast::{didl, soap};
        let (host, _, _) = found::split_http(&renderer.transport).ok_or("not an address")?;
        let ip: IpAddr = host.parse().map_err(|_| "a name, not an address")?;
        if !(found::on_this_network(ip) || loopback_ok && ip.is_loopback()) { return Err("not an address of this network".into()); }
        let source = item.original.open().map_err(|e| e.to_string())?;
        let mine = my_address_towards(ip).map_err(|e| e.to_string())?;
        let token = commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?;
        let mime = mime_of(&item.track);
        let serve = crate::music_cast_serve::Serve::start(source, mime, ip, mine, token).map_err(|e| e.to_string())?;
        let t = &item.track;
        let tags = t.tags();
        let artist = tags.artists.join(", ");
        let meta = didl::item(&didl::Item { title: tags.title.as_deref().unwrap_or(""), artist: &artist, album: tags.album.as_deref().unwrap_or(""), mime, length_ms: t.length_ms, uri: &serve.url() });
        let cast = Cast { renderer, serve, loopback_ok };
        let go = (|| { ok(send(&cast.renderer.transport, &soap::set_uri(&cast.serve.url(), &meta), CALL, loopback_ok))?; ok(send(&cast.renderer.transport, &soap::play(), CALL, loopback_ok)) })();
        match go { Ok(()) => Ok(cast), Err(e) => { cast.serve.end(); Err(e) } }
    }

    pub fn play(&self) -> Result<(), String> { ok(send(&self.renderer.transport, &commonty_music_cast::soap::play(), CALL, self.loopback_ok)) }
    pub fn pause(&self) -> Result<(), String> { ok(send(&self.renderer.transport, &commonty_music_cast::soap::pause(), CALL, self.loopback_ok)) }
    pub fn seek(&self, ms: u64) -> Result<(), String> { ok(send(&self.renderer.transport, &commonty_music_cast::soap::seek(ms), CALL, self.loopback_ok)) }
    /// Where the speaker is: (state, position ms, length ms).
    pub fn status(&self) -> Result<Where, String> {
        use commonty_music_cast::soap;
        let st = soap::read_state(&send(&self.renderer.transport, &soap::state(), CALL, self.loopback_ok)?);
        let p = soap::read_position(&send(&self.renderer.transport, &soap::position(), CALL, self.loopback_ok)?);
        Ok(Where { state: st, ms: p.as_ref().and_then(|p| p.at_ms), length: p.and_then(|p| p.length_ms) })
    }
    /// Commonty locked: what is cast stops and its address ends, so no
    /// song is given to the speaker after it (none of it is kept)
    pub fn lock(slot: &mut Option<Cast>) {
        if let Some(c) = slot.take() { c.stop(); }
    }
    /// Stop the speaker and end the address.
    pub fn stop(self) { let _ = send(&self.renderer.transport, &commonty_music_cast::soap::stop(), CALL, self.loopback_ok); self.serve.end(); }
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
    fn a_song_is_cast_served_to_the_speaker_by_its_address_and_stopped() {
        use commonty_music_core::entry::{Track, TrackRef};
        use commonty_music_core::tags::{Codec, Container, Read as Rd, Tags};
        let (port, log) = renderer();
        let found = Renderer { name: "T".into(), maker: String::new(), model: String::new(), id: "uuid:T".into(), transport: format!("http://127.0.0.1:{port}/ctl"), rendering: None, sonos: false };
        let bytes: Vec<u8> = (0..5000u32).map(|i| (i % 7) as u8).collect();
        struct H(Vec<u8>);
        impl commonty_music_play::FileHandle for H { fn open(&self) -> std::io::Result<Arc<dyn commonty_music_play::RangeSource>> { Ok(Arc::new(self.0.clone())) } }
        let read = Rd { container: Container::Flac, codec: Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(1000), bitrate: None, delay: 0, padding: 0,
            tags: Tags { title: Some("Rope & Rail".into()), artists: vec!["Low Tide".into()], album: Some("Ferry".into()), ..Default::default() }, pictures: vec![], lyrics: Default::default() };
        let item = commonty_music_play::Item { track_ref: TrackRef::new("x", "t1"), original: Arc::new(H(bytes.clone())), small: None, track: Track::from_read("t1", "00000000000000000000000000000000", 5000, &read, 0) };
        let cast = Cast::start(found, &item, true).unwrap();
        // the speaker was told where to fetch and to play; the address gives the song to it
        let uri = {
            let l = log.lock().unwrap();
            assert!(l[0].0.contains("setavtransporturi") && l[1].0.contains("#play"), "{l:?}");
            assert!(l[0].1.contains("Rope &amp;amp; Rail"), "title escaped twice: once in the DIDL, once as its text");
            let b = &l[0].1;
            let i = b.find("<CurrentURI>").unwrap() + 12;
            b[i..b[i..].find("</CurrentURI>").unwrap() + i].to_string()
        };
        let (hostport, path) = uri.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut c = TcpStream::connect(hostport).unwrap();
        write!(c, "GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut raw = Vec::new();
        c.read_to_end(&mut raw).unwrap();
        assert!(raw.starts_with(b"HTTP/1.1 200") && raw.ends_with(&bytes));
        assert!(cast.pause().is_ok() && cast.seek(1500).is_ok());
        cast.stop();
        let l = log.lock().unwrap();
        assert!(l.iter().any(|(a, b)| a.contains("#seek") && b.contains("0:00:01.500")) && l.last().unwrap().0.contains("#stop"), "{l:?}");
        // a speaker that is not on this network is not cast to
        let far = Renderer { transport: "http://8.8.8.8/ctl".into(), ..Renderer { name: String::new(), maker: String::new(), model: String::new(), id: String::new(), transport: String::new(), rendering: None, sonos: false } };
        assert!(Cast::start(far, &item, false).is_err());
    }

    #[test]
    fn a_lock_stops_the_cast_and_its_address_gives_no_more_of_the_song() {
        use commonty_music_core::entry::{Track, TrackRef};
        use commonty_music_core::tags::{Codec, Container, Read as Rd, Tags};
        let (port, log) = renderer();
        let found = Renderer { name: "T".into(), maker: String::new(), model: String::new(), id: "uuid:T".into(), transport: format!("http://127.0.0.1:{port}/ctl"), rendering: None, sonos: false };
        let bytes: Vec<u8> = (0..3000u32).map(|i| (i % 5) as u8).collect();
        struct H(Vec<u8>);
        impl commonty_music_play::FileHandle for H { fn open(&self) -> std::io::Result<Arc<dyn commonty_music_play::RangeSource>> { Ok(Arc::new(self.0.clone())) } }
        let read = Rd { container: Container::Flac, codec: Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(1000), bitrate: None, delay: 0, padding: 0,
            tags: Tags { title: Some("T".into()), ..Default::default() }, pictures: vec![], lyrics: Default::default() };
        let item = commonty_music_play::Item { track_ref: TrackRef::new("x", "t1"), original: Arc::new(H(bytes.clone())), small: None, track: Track::from_read("t1", "00000000000000000000000000000000", 3000, &read, 0) };
        let mut slot = Some(Cast::start(found, &item, true).unwrap());
        let uri = { let l = log.lock().unwrap(); let b = &l[0].1; let i = b.find("<CurrentURI>").unwrap() + 12; b[i..b[i..].find("</CurrentURI>").unwrap() + i].to_string() };
        let (hostport, path) = uri.strip_prefix("http://").unwrap().split_once('/').unwrap();
        // after the lock the connection may be refused or reset: that is no song either
        let get = || { let mut raw = Vec::new(); if let Ok(mut c) = TcpStream::connect(hostport) { let _ = write!(c, "GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n"); let _ = c.read_to_end(&mut raw); } raw };
        assert!(get().ends_with(&bytes), "before the lock it gives the song");
        Cast::lock(&mut slot);
        assert!(slot.is_none(), "nothing is cast after a lock");
        assert!(!get().ends_with(&bytes), "the address gives no more of the song");
        assert!(log.lock().unwrap().last().unwrap().0.contains("#stop"), "the speaker is told to stop");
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
