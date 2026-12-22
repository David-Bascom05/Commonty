//! Cast device authentication (docs/design/movies.md, Casting): a Chromecast
//! proves what it is before it is handed a film's link. Asked with a fresh
//! nonce, it answers with its device certificate chain, which must reach one
//! of Google's Cast roots pinned here, and its device key's signature over the
//! nonce and the certificate this very TLS connection was made with.
//! Following Chromium (cast_auth_util.cc, cast_cert_validator.cc), except that
//! the nonce must be echoed, SHA-256 is required, and no CRL is read.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use rustls::pki_types::{alg_id, AlgorithmIdentifier, CertificateDer, InvalidSignature, SignatureVerificationAlgorithm, UnixTime};
use std::time::Duration;

pub const NS_DEVICEAUTH: &str = "urn:x-cast:com.google.cast.tp.deviceauth";

/// Google's Cast root CAs, byte for byte as Chromium ships them (BSD licence,
/// cast_roots/LICENSE): components/media_router/common/providers/cast/
/// certificate/cast_root_ca_cert_der-inc.h and eureka_root_ca_der-inc.h,
/// copied 2026-12-10.
pub const CAST_ROOTS: &[&[u8]] = &[include_bytes!("cast_roots/cast_root_ca.der"), include_bytes!("cast_roots/eureka_root_ca.der")];

// ---- protobuf, by hand

pub enum Pb<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

pub fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 { out.push((v as u8) | 0x80); v >>= 7; }
    out.push(v as u8);
}

pub fn field_bytes(out: &mut Vec<u8>, n: u8, b: &[u8]) {
    out.push(n << 3 | 2);
    varint(out, b.len() as u64);
    out.extend_from_slice(b);
}

fn varint_at(m: &[u8], at: &mut usize) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let b = *m.get(*at)?;
        *at += 1;
        v |= u64::from(b & 0x7F) << shift;
        if b < 0x80 { return Some(v); }
        shift += 7;
        if shift > 63 { return None; }
    }
}

/// A protobuf message's fields in order (fixed-width ones skipped); None on bad bytes.
pub fn fields(m: &[u8]) -> Option<Vec<(u64, Pb<'_>)>> {
    let (mut out, mut at) = (Vec::new(), 0usize);
    while at < m.len() {
        let key = varint_at(m, &mut at)?;
        let v = match key & 7 {
            0 => Pb::Int(varint_at(m, &mut at)?),
            2 => {
                let n = usize::try_from(varint_at(m, &mut at)?).ok()?;
                let end = at.checked_add(n).filter(|e| *e <= m.len())?;
                let b = &m[at..end];
                at = end;
                Pb::Bytes(b)
            }
            1 | 5 => { at = at.checked_add(if key & 7 == 1 { 8 } else { 4 }).filter(|e| *e <= m.len())?; continue; }
            _ => return None,
        };
        out.push((key >> 3, v));
    }
    Some(out)
}

/// The DeviceAuthMessage asking for a proof: RSASSA-PKCS1-v1_5, SHA-256, our nonce.
pub fn challenge(nonce: &[u8; 16]) -> Vec<u8> {
    let mut c = vec![0x08, 0x01];
    field_bytes(&mut c, 2, nonce);
    c.extend_from_slice(&[0x18, 0x01]);
    let mut m = Vec::new();
    field_bytes(&mut m, 1, &c);
    m
}

// ---- certificates: the few facts webpki does not give out

struct Facts {
    not_before: i64,
    not_after: i64,
    digital_signature: bool,
}

// one DER element: (tag, contents, what follows)
fn der(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, b) = b.split_first()?;
    let (&l, mut b) = b.split_first()?;
    let len = if l < 0x80 { l as usize } else {
        let n = (l & 0x7F) as usize;
        if n == 0 || n > 4 || b.len() < n { return None; }
        let len = b[..n].iter().fold(0usize, |a, x| a << 8 | *x as usize);
        b = &b[n..];
        len
    };
    (b.len() >= len).then(|| (tag, &b[..len], &b[len..]))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

// UTCTime or GeneralizedTime, whole seconds in UTC, as unix seconds
fn der_time(tag: u8, s: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(s).ok()?;
    if !s.bytes().take(s.len().saturating_sub(1)).all(|c| c.is_ascii_digit()) { return None; }
    let (y, rest) = match tag {
        0x17 => { let yy: i64 = s.get(..2)?.parse().ok()?; (if yy < 50 { 2000 + yy } else { 1900 + yy }, s.get(2..)?) }
        0x18 => (s.get(..4)?.parse().ok()?, s.get(4..)?),
        _ => return None,
    };
    if rest.len() != 11 || !rest.ends_with('Z') { return None; }
    let n = |i: usize| rest.get(i..i + 2).and_then(|x| x.parse::<i64>().ok());
    let (mo, d, h, mi, se) = (n(0)?, n(2)?, n(4)?, n(6)?, n(8)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 { return None; }
    Some(days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se)
}

fn facts(cert: &[u8]) -> Option<Facts> {
    let (0x30, cert, _) = der(cert)? else { return None };
    let (0x30, mut tbs, _) = der(cert)? else { return None };
    if der(tbs)?.0 == 0xA0 { tbs = der(tbs)?.2; }
    // serial, signature algorithm, issuer
    for _ in 0..3 { tbs = der(tbs)?.2; }
    let (0x30, validity, rest) = der(tbs)? else { return None };
    let (t1, nb, v) = der(validity)?;
    let (t2, na, _) = der(v)?;
    // subject, key
    let mut rest = der(der(rest)?.2)?.2;
    let mut digital_signature = false;
    while let Some((tag, c, r)) = der(rest) {
        rest = r;
        if tag != 0xA3 { continue; }
        let (0x30, mut exts, _) = der(c)? else { return None };
        while let Some((_, ext, r)) = der(exts) {
            exts = r;
            let (0x06, oid, mut e) = der(ext)? else { return None };
            if oid != [0x55, 0x1D, 0x0F] { continue; }
            if der(e)?.0 == 0x01 { e = der(e)?.2; }
            let (0x04, ku, _) = der(e)? else { return None };
            let (0x03, bits, _) = der(ku)? else { return None };
            digital_signature = bits.get(1).is_some_and(|b| b & 0x80 != 0);
        }
    }
    Some(Facts { not_before: der_time(t1, nb)?, not_after: der_time(t2, na)?, digital_signature })
}

/// The time a chain is checked at (Chromium, b/416790717): when every
/// certificate is long-term (over five years) and the first of them to run
/// out ran out no more than fifteen years after the device's own, a week
/// before that one ran out; otherwise now. Chromecasts shipped with chains
/// that have since run out, and Google's own senders still take them.
fn checked_at(certs: &[Facts], now: i64) -> i64 {
    const DAY: i64 = 86400;
    let (Some(first_out), Some(shortest), Some(leaf)) = (certs.iter().map(|c| c.not_after).min(), certs.iter().map(|c| c.not_after - c.not_before).min(), certs.first())
    else { return now };
    if first_out <= now && now <= leaf.not_after + 15 * 365 * DAY && shortest > 5 * 365 * DAY { first_out - 7 * DAY } else { now }
}

// Cast chains are signed with SHA-1 (Chromium allows it for them alone)
#[derive(Debug)]
struct RsaSha1;
impl SignatureVerificationAlgorithm for RsaSha1 {
    fn verify_signature(&self, key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), InvalidSignature> {
        ring::signature::UnparsedPublicKey::new(&ring::signature::RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY, key).verify(message, signature).map_err(|_| InvalidSignature)
    }
    fn public_key_alg_id(&self) -> AlgorithmIdentifier { alg_id::RSA_ENCRYPTION }
    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        AlgorithmIdentifier::from_slice(&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x05, 0x05, 0x00])
    }
}

static CHAIN_ALGS: &[&dyn SignatureVerificationAlgorithm] = &[
    &RsaSha1,
    webpki::ring::RSA_PKCS1_2048_8192_SHA256,
    webpki::ring::RSA_PKCS1_2048_8192_SHA384,
    webpki::ring::RSA_PKCS1_2048_8192_SHA512,
    webpki::ring::RSA_PSS_2048_8192_SHA256_LEGACY_KEY,
    webpki::ring::RSA_PSS_2048_8192_SHA384_LEGACY_KEY,
    webpki::ring::RSA_PSS_2048_8192_SHA512_LEGACY_KEY,
    webpki::ring::ECDSA_P256_SHA256,
    webpki::ring::ECDSA_P256_SHA384,
    webpki::ring::ECDSA_P384_SHA256,
    webpki::ring::ECDSA_P384_SHA384,
];

/// Check a Chromecast's answer to `challenge(nonce)` on a TLS connection
/// whose peer certificate is `tls_cert`; `roots` are the pins. Why not, else.
pub fn check(reply: &[u8], nonce: &[u8; 16], tls_cert: &[u8], roots: &[&[u8]], now: i64) -> Result<(), &'static str> {
    let msg = fields(reply).ok_or("a damaged answer")?;
    if msg.iter().any(|(n, _)| *n == 3) { return Err("it answered with an error"); }
    let resp = msg.iter().find_map(|(n, v)| match v { Pb::Bytes(b) if *n == 2 => Some(*b), _ => None }).ok_or("no proof in its answer")?;
    let (mut sig, mut leaf, mut chain, mut sig_alg, mut echo, mut hash) = (None, None, Vec::new(), 1, None, 0);
    for (n, v) in fields(resp).ok_or("a damaged answer")? {
        match (n, v) {
            (1, Pb::Bytes(b)) => sig = Some(b),
            (2, Pb::Bytes(b)) => leaf = Some(b),
            (3, Pb::Bytes(b)) => chain.push(CertificateDer::from(b)),
            (4, Pb::Int(i)) => sig_alg = i,
            (5, Pb::Bytes(b)) => echo = Some(b),
            (6, Pb::Int(i)) => hash = i,
            _ => {}
        }
    }
    let (Some(sig), Some(leaf)) = (sig, leaf) else { return Err("no proof in its answer") };
    if echo != Some(&nonce[..]) { return Err("it did not answer our nonce"); }
    if sig_alg != 1 || hash != 1 { return Err("it did not sign with RSA and SHA-256"); }
    // the connection's own certificate: short-lived, and in date
    let tls = facts(tls_cert).ok_or("the connection's certificate does not parse")?;
    if tls.not_before > now || tls.not_after < now || tls.not_after > now + 4 * 86400 { return Err("the connection's certificate is out of date"); }
    let mut all = vec![facts(leaf).ok_or("its certificate does not parse")?];
    for c in &chain { all.push(facts(c).ok_or("its chain does not parse")?); }
    if !all[0].digital_signature { return Err("its certificate may not sign"); }
    let at = UnixTime::since_unix_epoch(Duration::from_secs(u64::try_from(checked_at(&all, now)).map_err(|_| "a date before 1970")?));
    let pins: Vec<CertificateDer<'_>> = roots.iter().map(|r| CertificateDer::from(*r)).collect();
    let anchors = pins.iter().map(webpki::anchor_from_trusted_cert).collect::<Result<Vec<_>, _>>().map_err(|_| "a pinned root does not parse")?;
    let leaf = CertificateDer::from(leaf);
    let ee = webpki::EndEntityCert::try_from(&leaf).map_err(|_| "its certificate does not parse")?;
    ee.verify_for_usage(CHAIN_ALGS, &anchors, &chain, at, webpki::KeyUsage::client_auth(), None, None).map_err(|e| match e {
        webpki::Error::CertExpired { .. } | webpki::Error::CertNotValidYet { .. } => "a certificate in its chain is out of date",
        webpki::Error::UnknownIssuer => "its chain reaches no Cast root",
        _ => "its chain does not verify",
    })?;
    ee.verify_signature(webpki::ring::RSA_PKCS1_2048_8192_SHA256, &[&nonce[..], tls_cert].concat(), sig).map_err(|_| "its signature is not over this connection")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pins_are_chromiums_roots() {
        let sha = |b: &[u8]| hex::encode(ring::digest::digest(&ring::digest::SHA256, b));
        assert_eq!(CAST_ROOTS.iter().map(|r| sha(r)).collect::<Vec<_>>(), [
            "809af14700b3fe2611ad597eb1584d6354313b64ccdb3390f097fa3e5826d6ca",
            "caf6d1e37b532203e01a76bf07187bb731ccd38801565ab2211a2c0ab7f3bc46",
        ]);
        for r in CAST_ROOTS {
            let f = facts(r).unwrap();
            assert!(f.not_before < f.not_after);
            assert!(webpki::anchor_from_trusted_cert(&CertificateDer::from(*r)).is_ok());
        }
        // Cast Root CA: 2014-04-02 17:34:26 to 2034-03-28 17:34:26
        assert_eq!((facts(CAST_ROOTS[0]).unwrap().not_before, facts(CAST_ROOTS[0]).unwrap().not_after), (1396460066, 2027180066));
    }

    #[test]
    fn dates_and_damaged_bytes() {
        assert_eq!(der_time(0x17, b"700101000000Z"), Some(0));
        assert_eq!(der_time(0x18, b"20000301000000Z"), Some(951868800));
        assert_eq!(der_time(0x17, b"491231235959Z"), Some(2524607999));
        assert_eq!(der_time(0x17, b"7001010000Z"), None);
        assert_eq!(der_time(0x17, b"70+101000000Z"), None);
        for cut in 0..CAST_ROOTS[0].len() { let _ = facts(&CAST_ROOTS[0][..cut]); }
        let c = challenge(&[7; 16]);
        assert!(fields(&c).is_some());
        for cut in 0..c.len() { let _ = fields(&c[..cut]); }
        assert!(fields(&[0x0A, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F]).is_none());
    }

    #[test]
    fn long_term_chains_are_checked_a_week_before_they_ran_out() {
        const Y: i64 = 365 * 86400;
        let c = |nb: i64, na: i64| Facts { not_before: nb, not_after: na, digital_signature: true };
        let now = 60 * Y;
        assert_eq!(checked_at(&[c(30 * Y, 70 * Y), c(30 * Y, 70 * Y)], now), now);
        assert_eq!(checked_at(&[c(30 * Y, 55 * Y), c(30 * Y, 50 * Y)], now), 50 * Y - 7 * 86400);
        // short-lived, or run out too long ago: checked now
        assert_eq!(checked_at(&[c(54 * Y, 55 * Y), c(30 * Y, 50 * Y)], now), now);
        assert_eq!(checked_at(&[c(30 * Y, 40 * Y), c(30 * Y, 40 * Y)], now), now);
    }
}
