//! What is said to a renderer's AVTransport and what is read of its answers:
//! SOAP envelopes for the few actions casting needs, built from escaped text.

use crate::found::AV_TRANSPORT;
use crate::xml;

/// A request: the SOAPACTION header and the body, for a control address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub action: String,
    pub body: String,
}

fn call(service: &str, name: &str, args: &[(&str, &str)]) -> Call {
    let inner: String = args.iter().map(|(k, v)| format!("<{k}>{}</{k}>", xml::escape(v))).collect();
    Call {
        action: format!("\"{service}#{name}\""),
        body: format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{name} xmlns:u=\"{service}\">{inner}</u:{name}></s:Body></s:Envelope>"),
    }
}

/// Set what plays: the address the renderer fetches, and its DIDL-Lite.
pub fn set_uri(uri: &str, didl: &str) -> Call { call(AV_TRANSPORT, "SetAVTransportURI", &[("InstanceID", "0"), ("CurrentURI", uri), ("CurrentURIMetaData", didl)]) }
/// Set what plays next, for a gapless change (where the renderer offers it).
pub fn set_next(uri: &str, didl: &str) -> Call { call(AV_TRANSPORT, "SetNextAVTransportURI", &[("InstanceID", "0"), ("NextURI", uri), ("NextURIMetaData", didl)]) }
pub fn play() -> Call { call(AV_TRANSPORT, "Play", &[("InstanceID", "0"), ("Speed", "1")]) }
pub fn pause() -> Call { call(AV_TRANSPORT, "Pause", &[("InstanceID", "0")]) }
pub fn stop() -> Call { call(AV_TRANSPORT, "Stop", &[("InstanceID", "0")]) }
pub fn position() -> Call { call(AV_TRANSPORT, "GetPositionInfo", &[("InstanceID", "0")]) }
pub fn state() -> Call { call(AV_TRANSPORT, "GetTransportInfo", &[("InstanceID", "0")]) }
/// Seek to a time in the track.
pub fn seek(ms: u64) -> Call { call(AV_TRANSPORT, "Seek", &[("InstanceID", "0"), ("Unit", "REL_TIME"), ("Target", &clock(ms))]) }

/// "h:mm:ss.mmm" as UPnP times are written.
pub fn clock(ms: u64) -> String { format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000) }

/// "h:mm:ss" (with or without a fraction) as milliseconds; None for NOT_IMPLEMENTED and the like.
pub fn parse_clock(s: &str) -> Option<u64> {
    let (hms, frac) = s.trim().split_once('.').unwrap_or((s.trim(), "0"));
    let p: Vec<u64> = hms.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [h, m, sec] = p[..] else { return None };
    let frac: String = frac.chars().take(3).collect();
    let ms = format!("{frac:0<3}").parse::<u64>().ok()?;
    Some(h * 3_600_000 + m * 60_000 + sec * 1000 + ms)
}

/// Where a renderer is, from GetPositionInfo's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    pub at_ms: Option<u64>,
    pub length_ms: Option<u64>,
    pub uri: String,
}

pub fn read_position(answer: &str) -> Option<Position> {
    if fault(answer).is_some() { return None; }
    Some(Position { at_ms: xml::text(answer, "RelTime").and_then(|t| parse_clock(&t)), length_ms: xml::text(answer, "TrackDuration").and_then(|t| parse_clock(&t)),
        uri: xml::text(answer, "TrackURI").unwrap_or_default().chars().take(1024).collect() })
}

/// PLAYING, PAUSED_PLAYBACK, STOPPED, TRANSITIONING, NO_MEDIA_PRESENT, from GetTransportInfo's answer.
pub fn read_state(answer: &str) -> Option<String> {
    if fault(answer).is_some() { return None; }
    xml::text(answer, "CurrentTransportState").filter(|s| s.len() <= 32 && s.chars().all(|c| c.is_ascii_uppercase() || c == '_'))
}

/// A SOAP fault: its UPnP error code and words.
pub fn fault(answer: &str) -> Option<(u32, String)> {
    xml::text(answer, "s:Fault").or_else(|| xml::text(answer, "Fault"))?;
    let code = xml::text(answer, "errorCode").and_then(|c| c.parse().ok()).unwrap_or(0);
    Some((code, xml::text(answer, "errorDescription").unwrap_or_default().chars().filter(|c| !c.is_control()).take(120).collect()))
}
