use commonty_music_cast::didl::{self, Item};
use commonty_music_cast::found::*;
use commonty_music_cast::session::*;
use commonty_music_cast::soap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

fn ip(s: &str) -> IpAddr { s.parse().unwrap() }

const REPLY: &str = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLOCATION: http://192.168.1.40:1400/xml/device_description.xml\r\nST: urn:schemas-upnp-org:service:AVTransport:1\r\nUSN: uuid:RINCON_ABC::urn:schemas-upnp-org:service:AVTransport:1\r\nSERVER: Linux UPnP/1.0 Sonos/80.1\r\n\r\n";

#[test]
fn the_search_asks_for_av_transports_and_a_reply_is_believed_only_from_the_host_it_names() {
    let s = search_request();
    assert!(s.starts_with("M-SEARCH * HTTP/1.1\r\n") && s.contains("ST: urn:schemas-upnp-org:service:AVTransport:1") && s.ends_with("\r\n\r\n"));
    let r = read_reply(REPLY, ip("192.168.1.40")).unwrap();
    assert_eq!(r.location, "http://192.168.1.40:1400/xml/device_description.xml");
    assert!(r.usn.contains("RINCON_ABC"));
    // a reply from another host than its LOCATION names: refused
    assert!(read_reply(REPLY, ip("192.168.1.99")).is_none());
    // a reply from outside this network, whatever it says
    assert!(read_reply(&REPLY.replace("192.168.1.40", "8.8.8.8"), ip("8.8.8.8")).is_none());
    // a reply from this computer itself
    assert!(read_reply(&REPLY.replace("192.168.1.40", "127.0.0.1"), ip("127.0.0.1")).is_none());
    // not a 200, not an AV transport, a LOCATION with a name or a login
    assert!(read_reply(&REPLY.replace("200 OK", "404 Not Found"), ip("192.168.1.40")).is_none());
    assert!(read_reply(&REPLY.replace("AVTransport:1\r\nUSN", "ContentDirectory:1\r\nUSN"), ip("192.168.1.40")).is_none());
    assert!(read_reply(&REPLY.replace("192.168.1.40:1400", "printer.local:1400"), ip("192.168.1.40")).is_none());
    assert!(read_reply(&REPLY.replace("http://192.168.1.40", "http://x@192.168.1.40"), ip("192.168.1.40")).is_none());
    assert!(read_reply(&"x".repeat(5000), ip("192.168.1.40")).is_none());
    assert!(on_this_network(ip("10.1.2.3")) && on_this_network(ip("fe80::1")) && on_this_network(ip("fd12::1")) && !on_this_network(ip("1.1.1.1")) && !on_this_network(ip("::1")));
}

const DESC: &str = r#"<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device>
<friendlyName>Kitchen &amp; Hall</friendlyName><manufacturer>Sonos, Inc.</manufacturer><modelName>Sonos One</modelName><UDN>uuid:RINCON_ABC1400</UDN>
<serviceList>
 <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/MediaRenderer/RenderingControl/Control</controlURL></service>
 <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/MediaRenderer/AVTransport/Control</controlURL></service>
</serviceList></device></root>"#;

#[test]
fn a_description_gives_the_renderer_and_its_controls_only_on_its_own_host() {
    let loc = "http://192.168.1.40:1400/xml/device_description.xml";
    let r = read_description(DESC, loc).unwrap();
    assert_eq!((r.name.as_str(), r.model.as_str(), r.id.as_str(), r.sonos), ("Kitchen & Hall", "Sonos One", "uuid:RINCON_ABC1400", true));
    assert_eq!(r.transport, "http://192.168.1.40:1400/MediaRenderer/AVTransport/Control");
    assert_eq!(r.rendering.as_deref(), Some("http://192.168.1.40:1400/MediaRenderer/RenderingControl/Control"));
    // a control that points at another host is not taken: no transport, no renderer
    let evil = DESC.replace("<controlURL>/MediaRenderer/AVTransport/Control", "<controlURL>http://169.254.169.254/latest/meta");
    assert!(read_description(&evil, loc).is_none());
    // no AV transport at all
    assert!(read_description(&DESC.replace("AVTransport:1", "Other:1"), loc).is_none());
    assert!(read_description(DESC, "https://192.168.1.40/x").is_none());
    assert!(read_description(&" ".repeat(300_000), loc).is_none());
    // what a renderer calls itself is shown as text only: controls dropped, cut
    let odd = DESC.replace("Kitchen &amp; Hall", &format!("A\u{7}B{}", "x".repeat(500)));
    assert!(read_description(&odd, loc).unwrap().name.len() <= 120);
}

#[test]
fn what_is_said_to_a_renderer_is_escaped_text_in_a_soap_envelope() {
    let d = didl::item(&Item { title: "Rope & <Rail>", artist: "The \"Low\" Tide", album: "Night Ferry", mime: "audio/flac", length_ms: Some(232_400), uri: "http://192.168.1.2:5000/cast/abc/audio" });
    assert!(d.contains("<dc:title>Rope &amp; &lt;Rail&gt;</dc:title>") && d.contains("http-get:*:audio/flac:*") && d.contains("duration=\"0:03:52.400\""));
    let c = soap::set_uri("http://192.168.1.2:5000/cast/abc/audio", &d);
    assert_eq!(c.action, "\"urn:schemas-upnp-org:service:AVTransport:1#SetAVTransportURI\"");
    // the metadata is text inside the envelope: its tags escaped, never part of the envelope
    assert!(c.body.contains("&lt;DIDL-Lite") && !c.body.contains("<DIDL-Lite") && c.body.contains("<CurrentURI>http://192.168.1.2:5000/cast/abc/audio</CurrentURI>"));
    assert!(soap::play().body.contains("<Speed>1</Speed>") && soap::stop().action.ends_with("#Stop\""));
    assert!(soap::seek(61_500).body.contains("<Target>0:01:01.500</Target>"));
    assert_eq!(didl::protocol_info("audio/x-whatever"), "http-get:*:audio/mpeg:*");
}

#[test]
fn a_renderers_answers_are_read_only_as_what_they_must_be() {
    let pos = "<s:Envelope><s:Body><u:GetPositionInfoResponse><Track>1</Track><TrackDuration>0:03:52</TrackDuration><TrackURI>http://192.168.1.2:5000/cast/abc/audio</TrackURI><RelTime>0:01:02.500</RelTime></u:GetPositionInfoResponse></s:Body></s:Envelope>";
    let p = soap::read_position(pos).unwrap();
    assert_eq!((p.at_ms, p.length_ms), (Some(62_500), Some(232_000)));
    let none = pos.replace("0:01:02.500", "NOT_IMPLEMENTED");
    assert_eq!(soap::read_position(&none).unwrap().at_ms, None);
    assert_eq!(soap::read_state("<CurrentTransportState>PLAYING</CurrentTransportState>").as_deref(), Some("PLAYING"));
    assert!(soap::read_state("<CurrentTransportState>playing; rm -rf</CurrentTransportState>").is_none());
    let fault = "<s:Envelope><s:Body><s:Fault><faultcode>s:Client</faultcode><detail><UPnPError><errorCode>701</errorCode><errorDescription>Transition not available</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>";
    assert_eq!(soap::fault(fault), Some((701, "Transition not available".to_string())));
    assert!(soap::read_position(fault).is_none() && soap::read_state(fault).is_none());
    assert_eq!(soap::clock(3_723_004), "1:02:03.004");
    assert_eq!(soap::parse_clock("1:02:03.004"), Some(3_723_004));
    assert_eq!(soap::parse_clock("0:00:05"), Some(5000));
    assert_eq!(soap::parse_clock("garbage"), None);
}

#[test]
fn the_audio_address_is_for_one_renderer_one_token_and_ten_quiet_minutes() {
    let t0 = Instant::now();
    let tok = token([7u8; 16]);
    assert_eq!(tok.len(), 32);
    let mut s = Session::new(tok.clone(), ip("192.168.1.40"), t0);
    assert_eq!(s.path(), format!("/cast/{tok}/audio"));
    assert_eq!(s.admit(ip("192.168.1.40"), &s.path(), t0 + Duration::from_secs(5)), Ok(()));
    assert_eq!(s.admit(ip("192.168.1.41"), &s.path(), t0 + Duration::from_secs(6)), Err(Refused::Peer), "another computer on the network");
    assert_eq!(s.admit(ip("192.168.1.40"), "/cast/0000/audio", t0 + Duration::from_secs(6)), Err(Refused::Token));
    assert_eq!(s.admit(ip("192.168.1.40"), "/other", t0 + Duration::from_secs(6)), Err(Refused::Token));
    // asking keeps it alive; a refused ask does not
    assert_eq!(s.admit(ip("192.168.1.40"), &s.path(), t0 + Duration::from_secs(5 * 60 + 5)), Ok(()));
    let _ = s.admit(ip("192.168.1.99"), &s.path(), t0 + Duration::from_secs(9 * 60));
    assert!(!s.is_over(t0 + Duration::from_secs(5 * 60 + 5 + 9 * 60)));
    // ten minutes of nothing: over, and over for good
    let late = t0 + Duration::from_secs(5 * 60 + 5 + 10 * 60);
    assert_eq!(s.admit(ip("192.168.1.40"), &s.path(), late), Err(Refused::Over));
    assert_eq!(s.admit(ip("192.168.1.40"), &s.path(), late + Duration::from_secs(1)), Err(Refused::Over));
    // ended by the cast stopping
    let mut e = Session::new(tok, ip("192.168.1.40"), t0);
    e.end();
    assert_eq!(e.admit(ip("192.168.1.40"), &e.path(), t0), Err(Refused::Over));
}

#[test]
fn a_range_header_is_read_as_one_range_inside_the_file_or_refused() {
    use commonty_music_cast::session::{read_range, Asked};
    assert_eq!(read_range(None, 1000), Asked::All);
    assert_eq!(read_range(Some("bytes=0-99"), 1000), Asked::Part(0, 99));
    assert_eq!(read_range(Some("bytes=900-"), 1000), Asked::Part(900, 999));
    assert_eq!(read_range(Some("bytes=-100"), 1000), Asked::Part(900, 999));
    assert_eq!(read_range(Some("bytes=-5000"), 1000), Asked::Part(0, 999), "a suffix longer than the file is the file");
    assert_eq!(read_range(Some("bytes=990-5000"), 1000), Asked::Part(990, 999), "an end past the file is cut to it");
    for bad in ["bytes=1000-", "bytes=5-2", "bytes=0-1,5-6", "items=0-1", "bytes=a-b", "bytes=-0", "bytes=", "bytes=-"] {
        assert_eq!(read_range(Some(bad), 1000), Asked::Unsatisfiable, "{bad}");
    }
    assert_eq!(read_range(Some("bytes=0-1"), 0), Asked::Unsatisfiable);
}
