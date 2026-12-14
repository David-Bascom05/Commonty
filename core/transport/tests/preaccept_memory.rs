// What a box holds for handshakes not yet accepted, with iroh's default QUIC
// limits (no patch, no endpoint-level override: iroh has no public one). Real
// Initial packets are queued at an endpoint that never accepts, the heap they
// hold is measured, and the defaults' worst case for MTU-sized first datagrams
// must fit the piece server's memory at the 2 GiB floor. Larger first
// datagrams arrive fragmented and are dropped by the box's firewall
// (core/transport/firewall.nft).

use iroh::endpoint::presets;
use iroh::RelayMode;
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        LIVE.fetch_add(new as isize - l.size() as isize, Ordering::Relaxed);
        unsafe { System.realloc(p, l, new) }
    }
}
#[global_allocator]
static A: Counting = Counting;

const ALPN: &[u8] = b"commonty/test/1";
const ATTEMPTS: usize = 2048;
// the piece server's MemoryMax, 25% (os/services/storage/default.nix), on the
// smallest box that stores: 2 GiB, which the kernel reports as about 1,927 MiB
const CAP: u64 = (1927u64 << 20) / 4;
// The box firewall: fragmented datagrams to the transport port are dropped,
// so none is larger than the link MTU. Its length cannot be capped by rule:
// UDP GRO merges datagrams before netfilter sees them.
const FIREWALL: &str = include_str!("../firewall.nft");
// storage's link::PORT, where boxes bind the transport
const PORT: u16 = 7481;
const LINK_MTU: u64 = 1500;
// the largest first datagram through that firewall: the MTU less IPv4 and
// UDP headers
const MTU_DATAGRAM: u64 = LINK_MTU - 20 - 8;

#[test]
fn the_firewall_drops_fragments_and_limits_initials_on_the_transport_port() {
    let rules: Vec<&str> = FIREWALL.lines().map(str::trim).collect();
    for rule in [
        format!("ip frag-off & 0x2000 != 0 udp dport {PORT} drop"),
        format!("exthdr frag exists udp dport {PORT} drop"),
    ] {
        assert!(rules.contains(&rule.as_str()), "firewall.nft lacks `{rule}`");
    }
    for family in ["ip saddr", "ip6 saddr"] {
        assert!(
            rules.iter().any(|r| r.contains(&format!("udp dport {PORT} @th,64,8 & 0xf0 == 0xc0")) && r.contains(&format!("{{ {family} limit rate over"))),
            "firewall.nft lacks the per-source Initial limit for {family}"
        );
    }
}

#[derive(Debug)]
struct AnyServer;
impl rustls::client::danger::ServerCertVerifier for AnyServer {
    fn verify_server_cert(
        &self,
        _: &rustls_pki_types::CertificateDer<'_>,
        _: &[rustls_pki_types::CertificateDer<'_>],
        _: &rustls_pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls_pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Err(rustls::Error::General("handshakes here never finish".into()))
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &rustls_pki_types::CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("handshakes here never finish".into()))
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &rustls_pki_types::CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("handshakes here never finish".into()))
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        vec![rustls::SignatureScheme::ED25519]
    }
}

fn setting(effective: &str, name: &str) -> u64 {
    let field = effective
        .split([',', '{', '}'])
        .map(str::trim)
        .find_map(|f| f.strip_prefix(&format!("{name}: ")))
        .unwrap_or_else(|| panic!("no {name} in {effective}"));
    field.parse().unwrap()
}

// first datagrams of `n` real client handshakes, sent to a plain socket and
// kept; the client is gone before anything is measured
async fn initials(n: usize) -> Vec<Vec<u8>> {
    let capture = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    capture.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    // the transport's own ring; these handshakes never get past the first packet
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let mut crypto = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyServer))
        .with_no_client_auth();
    crypto.alpn_protocols = vec![ALPN.to_vec()];
    let config = noq::ClientConfig::new(Arc::new(noq::crypto::rustls::QuicClientConfig::try_from(crypto).unwrap()));
    let client = noq::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let mut pending = Vec::new();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut buf = vec![0u8; 65536];
    while out.len() < n {
        while pending.len() < out.len() + 64 && pending.len() < n {
            pending.push(client.connect_with(config.clone(), capture.local_addr().unwrap(), "box").unwrap());
        }
        let len = tokio::task::block_in_place(|| capture.recv(&mut buf)).unwrap();
        let d = &buf[..len];
        // long header: flags, version, then the destination connection ID
        assert_eq!(d[0] & 0xf0, 0xc0, "not an Initial");
        let dcid = d[6..6 + d[5] as usize].to_vec();
        if seen.insert(dcid) {
            out.push(d.to_vec());
        }
    }
    drop(pending);
    client.close(0u32.into(), b"");
    client.wait_idle().await;
    drop(client);
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn preaccept_memory_with_iroh_defaults_stays_under_the_storage_cap() {
    let packets = initials(ATTEMPTS).await;
    let ep = iroh::Endpoint::builder(presets::Minimal)
        .secret_key(iroh::SecretKey::from_bytes(&[7; 32]))
        .alpns(vec![ALPN.to_vec()])
        .relay_mode(RelayMode::Disabled)
        .clear_address_lookup()
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0".parse::<std::net::SocketAddr>().unwrap())
        .unwrap()
        .bind()
        .await
        .unwrap();
    let effective = format!("{:?}", ep.create_server_config_builder(vec![ALPN.to_vec()]).build());
    let max_incoming = setting(&effective, "max_incoming");
    let buffered_total = setting(&effective, "incoming_buffer_size_total");
    let to = ep.bound_sockets()[0];

    let sender = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = LIVE.load(Ordering::Relaxed);
    for chunk in packets.chunks(32) {
        for p in chunk {
            sender.send_to(p, to).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let held = (LIVE.load(Ordering::Relaxed) - before).max(0) as u64;

    // nothing accepted them: they are all still queued
    let mut queued = 0u64;
    while let Ok(Some(incoming)) = tokio::time::timeout(Duration::from_millis(300), ep.accept()).await {
        queued += 1;
        incoming.refuse();
    }
    assert!(queued as usize >= ATTEMPTS * 9 / 10, "only {queued} of {ATTEMPTS} handshakes were queued");
    let each = held.div_ceil(queued);
    let first = packets.iter().map(|p| p.len() as u64).max().unwrap();
    let worst = max_incoming * (each + MTU_DATAGRAM.saturating_sub(first)) + buffered_total;
    eprintln!(
        "max_incoming {max_incoming}, buffered total {buffered_total}, {queued} queued held {held} bytes ({each} each, first datagram {first}); worst case {} MiB of {} MiB",
        worst >> 20,
        CAP >> 20
    );
    assert!(each >= first, "the measurement missed the queued datagrams ({each} < {first})");
    assert!(worst < CAP, "pre-accept worst case {} MiB is over the cap {} MiB", worst >> 20, CAP >> 20);
    ep.close().await;
}
