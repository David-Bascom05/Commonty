//! Finding a renderer: the SSDP search sent, a reply read, the device's
//! description read. Each address a renderer gives (where its description
//! is, where its controls are) must be on its own host and on this
//! network's private range: a renderer that points elsewhere is refused.

use crate::xml;
use std::net::{IpAddr, Ipv4Addr};

pub const AV_TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:1";
pub const RENDERING_CONTROL: &str = "urn:schemas-upnp-org:service:RenderingControl:1";
const MOST_DESCRIPTION: usize = 256 * 1024;

/// The multicast search for media renderers.
pub fn search_request() -> String {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {AV_TRANSPORT}\r\nUSER-AGENT: Commonty\r\n\r\n")
}

pub const SSDP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
pub const SSDP_PORT: u16 = 1900;

/// Whether an address is one of this network's own: private, link-local or unique-local, never loopback.
pub fn on_this_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_link_local(),
        IpAddr::V6(a) => (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// What a search reply says: where the device describes itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub location: String,
    pub usn: String,
}

/// `host` and `port` of an http address, and its path.
pub fn split_http(url: &str) -> Option<(String, u16, String)> {
    let rest = url.strip_prefix("http://")?;
    let (hostport, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    if hostport.contains('@') || url.chars().any(|c| c.is_control() || c == ' ') || url.len() > 1024 { return None; }
    let (host, port) = match hostport.strip_prefix('[') {
        Some(v6) => { let (h, p) = v6.split_once(']')?; (h.to_string(), p.strip_prefix(':').map_or(Some(80), |p| p.parse().ok())?) }
        None => match hostport.rsplit_once(':') { Some((h, p)) => (h.to_string(), p.parse().ok()?), None => (hostport.to_string(), 80) },
    };
    (!host.is_empty() && port != 0).then(|| (host, port, format!("/{path}")))
}

/// A search reply from `from`: only one that names an AV transport, whose
/// description is an http address on the very host that answered, on this network.
pub fn read_reply(text: &str, from: IpAddr) -> Option<Reply> { read_reply_from(text, from, false) }

/// `read_reply`, where `loopback_ok` lets a renderer on this very computer
/// answer: for tests and for a renderer program run here, never for a search
/// of the network.
pub fn read_reply_from(text: &str, from: IpAddr, loopback_ok: bool) -> Option<Reply> {
    if text.len() > 4096 || !(on_this_network(from) || loopback_ok && from.is_loopback()) { return None; }
    let mut lines = text.lines();
    if !lines.next()?.starts_with("HTTP/1.1 200") { return None; }
    let header = |name: &str| text.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
    let st = header("ST")?;
    if !(st.contains("AVTransport") || st.contains("MediaRenderer")) { return None; }
    let location = header("LOCATION")?;
    let (host, _, _) = split_http(&location)?;
    if host.parse::<IpAddr>().ok()? != from { return None; }
    Some(Reply { location, usn: header("USN").unwrap_or_default().chars().filter(|c| !c.is_control()).take(256).collect() })
}

/// A renderer as its description tells (shown to the person, never run).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renderer {
    pub name: String,
    pub maker: String,
    pub model: String,
    /// its id (`UDN`): Sonos's are remembered by it
    pub id: String,
    /// the address of its AVTransport control, absolute
    pub transport: String,
    pub rendering: Option<String>,
    pub sonos: bool,
}

fn absolute(base: &str, control: &str, host: &str) -> Option<String> {
    let url = if control.starts_with("http://") { control.to_string() } else {
        let (h, p, _) = split_http(base)?;
        let path = if control.starts_with('/') { control.to_string() } else { format!("/{control}") };
        if h.contains(':') { format!("http://[{h}]:{p}{path}") } else { format!("http://{h}:{p}{path}") }
    };
    let (h, _, _) = split_http(&url)?;
    (h == host).then_some(url)
}

/// The renderer a description at `location` describes: refused unless it has
/// an AV transport whose control is on the description's own host.
pub fn read_description(xml_text: &str, location: &str) -> Option<Renderer> {
    if xml_text.len() > MOST_DESCRIPTION { return None; }
    let (host, _, _) = split_http(location)?;
    let device = xml::text(xml_text, "device").or_else(|| Some(xml_text.to_string()))?;
    let clean = |s: Option<String>| s.unwrap_or_default().chars().filter(|c| !c.is_control()).take(120).collect::<String>();
    let mut transport = None;
    let mut rendering = None;
    for s in xml::each(xml_text, "service") {
        let (Some(kind), Some(control)) = (xml::text(s, "serviceType"), xml::text(s, "controlURL")) else { continue };
        if kind == AV_TRANSPORT && transport.is_none() { transport = absolute(location, &control, &host); }
        if kind == RENDERING_CONTROL && rendering.is_none() { rendering = absolute(location, &control, &host); }
    }
    let _ = device;
    let maker = clean(xml::text(xml_text, "manufacturer"));
    let name = clean(xml::text(xml_text, "friendlyName"));
    Some(Renderer {
        name: if name.is_empty() { host.clone() } else { name },
        sonos: maker.to_lowercase().contains("sonos"),
        maker, model: clean(xml::text(xml_text, "modelName")),
        id: clean(xml::text(xml_text, "UDN")), transport: transport?, rendering,
    })
}
