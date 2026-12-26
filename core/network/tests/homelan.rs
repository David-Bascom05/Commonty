// The program that looks at a box's home, against made-up devices on this
// machine's loopback and tables written by the test: no real network is
// looked at. What the kernel's own tables do is tried in
// tests/network/home-lan.py, in namespaces.
#![cfg(target_os = "linux")]

use commonty_network::homelan::*;
use std::net::Ipv4Addr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

const ROUTES: &str = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n\
tailscale0\t00004064\t00000000\t0001\t0\t0\t0\t0000C0FF\t0\t0\t0\n\
eth0\t00000000\t0100A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
eth0\t0000A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n\
wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";

#[test]
fn the_home_is_the_default_routes_private_network() {
    assert_eq!(lan_of(ROUTES), Some(("eth0".into(), Ipv4Addr::new(192, 168, 0, 1), Ipv4Addr::new(192, 168, 0, 0), 0xffff_ff00)));
    // a box straight on the internet has no home to look at
    let public = ROUTES.replace("0100A8C0", "01710000").replace("0000A8C0", "00710000");
    assert_eq!(lan_of(&public), None);
    assert_eq!(lan_of(""), None);
}

fn arp(rows: &[(&str, &str, &str)]) -> String {
    let mut s = String::from("IP address       HW type     Flags       HW address            Mask     Device\n");
    for (a, flags, mac) in rows {
        s += &format!("{a}      0x1         {flags}         {mac}     *        eth0\n");
    }
    s
}

#[test]
fn only_neighbours_heard_on_the_homes_interface_count() {
    let t = arp(&[("192.168.0.5", "0x2", "3C:2A:F4:00:00:01"), ("192.168.0.6", "0x0", "00:00:00:00:00:00"), ("192.168.0.7", "0x2", "ff:ff:ff:ff:ff:ff")]);
    let n = neighbours(&t, "eth0");
    assert_eq!(n.into_iter().collect::<Vec<_>>(), [(Ipv4Addr::new(192, 168, 0, 5), "3c:2a:f4:00:00:01".to_string())]);
    assert!(neighbours(&t, "wlan0").is_empty());
}

fn name(n: &str) -> Vec<u8> {
    n.split('.').flat_map(|l| std::iter::once(l.len() as u8).chain(l.bytes())).chain([0]).collect()
}

fn record(owner: &[u8], kind: u16, data: &[u8]) -> Vec<u8> {
    [owner, &kind.to_be_bytes(), &[0, 1, 0, 0, 0, 120], &(data.len() as u16).to_be_bytes(), data].concat()
}

fn answer(records: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, records.len() as u8, 0, 0, 0, 0];
    b.extend(records.concat());
    b
}

#[test]
fn a_printer_says_what_it_is() {
    let instance = name("HP LaserJet [A1]._ipp._tcp.local");
    let b = answer(&[
        record(&name("_ipp._tcp.local"), 12, &instance),
        record(&instance, 33, &[&[0, 0, 0, 0, 2, 119][..], &name("hp.local")].concat()),
        record(&instance, 16, b"\x12ty=HP LaserJet 400\x04rp=x"),
    ]);
    let mut said = Said::default();
    read_mdns(&b, &mut said).unwrap();
    assert_eq!((said.title.as_str(), said.ports.contains(&631)), ("HP LaserJet 400", true));
    assert_eq!(kind_of(false, &said, &About::default(), &[]), "printer");
    // the home's router is said to be one, whatever it offers
    assert_eq!(kind_of(true, &said, &About::default(), &[]), "router");
}

#[test]
fn a_hostile_answer_ends_and_is_only_words() {
    // a name that points at itself, and forward
    for at in [12u8, 200] {
        let mut b = answer(&[vec![]]);
        b.extend([0xc0, at]);
        assert!(read_mdns(&b, &mut Said::default()).is_none());
    }
    // cut anywhere it does not panic
    let instance = name("x._http._tcp.local");
    let whole = answer(&[record(&name("_http._tcp.local"), 12, &instance), record(&instance, 16, b"\x20fn=short")]);
    for n in 0..whole.len() {
        read_mdns(&whole[..n], &mut Said::default());
    }
    // a page it points at must be its own
    let here = Ipv4Addr::new(192, 168, 0, 5);
    assert!(described_at("HTTP/1.1 200 OK\r\nLOCATION: http://192.168.0.5:49152/d.xml\r\n", here).is_some());
    for at in ["http://192.168.0.1/d.xml", "http://127.0.0.1:80/", "https://192.168.0.5/", "http://192.168.0.5@evil.example/", "http://router/d.xml"] {
        assert!(described_at(&format!("HTTP/1.1 200 OK\r\nLOCATION: {at}\r\n"), here).is_none(), "{at}");
    }
    let about = read_about("<friendlyName>TV\u{202e}\n &amp; more</friendlyName><manufacturer>M</manufacturer>");
    assert_eq!(about.name, "TV & more");
}

// a home on loopback: this machine is its own neighbour there, so the
// tables are written by hand
fn tables(dir: &std::path::Path, rows: &[(&str, &str, &str)]) {
    // 127.0.0.0/8 is no private range; the program must refuse it as a home
    std::fs::write(dir.join("route"), ROUTES).unwrap();
    std::fs::write(dir.join("arp"), arp(rows)).unwrap();
}

#[tokio::test]
async fn off_a_home_network_nothing_is_looked_at_or_opened() {
    let d = tempfile::tempdir().unwrap();
    tables(d.path(), &[("192.168.0.5", "0x2", "3c:2a:f4:00:00:01")]);
    std::fs::write(d.path().join("route"), "").unwrap();
    let h = Home::with(None, d.path().into(), vec![80]);
    assert!(h.scan().await.is_err());
    assert!(h.open("3c:2a:f4:00:00:01", 80).await.is_err());
}

#[tokio::test]
async fn the_socket_takes_only_the_two_asks() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("route"), "").unwrap();
    let at = d.path().join("home.sock");
    tokio::spawn(Home::with(None, d.path().into(), vec![]).serve(UnixListener::bind(&at).unwrap()));
    for ask in ["{\"do\":\"open\",\"address\":\"192.168.0.1\",\"port\":80}\n", "{\"do\":\"exec\"}\n", "x\n"] {
        let mut s = UnixStream::connect(&at).await.unwrap();
        s.write_all(ask.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert_eq!(out, "{\"error\":\"not an ask\"}\n");
    }
    assert_eq!(dial(&at, "3c:2a:f4:00:00:01", 80).await.unwrap_err(), "this box is on no home network");
}
