//! The device's own certificate authority and its one certificate
//! (passwords.md, Local HTTPS). The authority is name-constrained to the
//! loopback addresses, signs one certificate for them, and its private key
//! is dropped before this returns: nothing more can ever be signed by it

use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, ExtendedKeyUsagePurpose,
    GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, SanType, SerialNumber,
};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

/// How long the authority and the certificate last: roots the person added
/// are outside Apple's and Chrome's 398-day limit (checked per system by the
/// trust tests)
pub const YEARS: i32 = 20;

/// What setup keeps: the authority's certificate (for the trust stores), the
/// server's certificate and its key. The authority's key is not here
#[derive(Clone)]
pub struct Made {
    pub ca: Vec<u8>,
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
}

fn serial() -> SerialNumber {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("system randomness");
    // positive, and never a leading zero byte that DER would strip
    b[0] = (b[0] & 0x7f) | 0x40;
    SerialNumber::from_slice(&b)
}

fn constraints() -> NameConstraints {
    NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::V4([127, 0, 0, 1], [255; 4])),
            GeneralSubtree::IpAddress(CidrSubnet::V6(Ipv6Addr::LOCALHOST.octets(), [255; 16])),
            // constraints bind each kind of name on its own: without a DNS
            // subtree any DNS name would pass, so the only one permitted is
            // under the reserved `invalid` name
            GeneralSubtree::DnsName("invalid".into()),
        ],
        excluded_subtrees: vec![],
    }
}

fn authority_params(year: i32) -> CertificateParams {
    let mut p = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::OrganizationName, "Commonty");
    dn.push(DnType::CommonName, "Commonty Passwords on this device");
    p.distinguished_name = dn;
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    p.name_constraints = Some(constraints());
    p.not_before = rcgen::date_time_ymd(year - 1, 1, 1);
    p.not_after = rcgen::date_time_ymd(year + YEARS, 1, 1);
    p.serial_number = Some(serial());
    p
}

fn server_params(year: i32, names: Vec<SanType>) -> CertificateParams {
    let mut p = CertificateParams::default();
    // no common name: nothing a verifier could read as a host name
    let mut dn = DistinguishedName::new();
    dn.push(DnType::OrganizationName, "Commonty");
    p.distinguished_name = dn;
    p.subject_alt_names = names;
    p.is_ca = IsCa::ExplicitNoCa;
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
    p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    p.use_authority_key_identifier_extension = true;
    p.not_before = rcgen::date_time_ymd(year - 1, 1, 1);
    p.not_after = rcgen::date_time_ymd(year + YEARS, 1, 1);
    p.serial_number = Some(serial());
    p
}

fn loopback() -> Vec<SanType> {
    vec![
        SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        SanType::IpAddress(IpAddr::V6(Ipv6Addr::LOCALHOST)),
    ]
}

fn this_year() -> i32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // close enough for a validity window that starts a year early
    1970 + (secs / 31_556_952) as i32
}

/// Makes the authority, signs the loopback certificate, and drops the
/// authority's key
pub fn make() -> Result<Made, String> {
    let (made, _) = make_with(&[])?;
    Ok(made)
}

/// `make`, also signing `extra` certificates before the key goes: only the
/// tests use it, to show the constraints refuse other names
pub(crate) fn make_with(extra: &[Vec<SanType>]) -> Result<(Made, Vec<Vec<u8>>), String> {
    let year = this_year();
    let ca_key = KeyPair::generate().map_err(|e| e.to_string())?;
    let ca_params = authority_params(year);
    let ca = ca_params.self_signed(&ca_key).map_err(|e| e.to_string())?;
    let issuer = Issuer::new(ca_params, ca_key);
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let cert = server_params(year, loopback()).signed_by(&key, &issuer).map_err(|e| e.to_string())?;
    let mut others = Vec::new();
    for names in extra {
        let k = KeyPair::generate().map_err(|e| e.to_string())?;
        others.push(server_params(year, names.clone()).signed_by(&k, &issuer).map_err(|e| e.to_string())?.der().to_vec());
    }
    // the authority's key lives only in `issuer`, never written anywhere
    drop(issuer);
    Ok((Made { ca: ca.der().to_vec(), cert: cert.der().to_vec(), key: key.serialize_der() }, others))
}

/// The server's TLS settings for a made certificate
pub fn server_config(made: &Made) -> Result<Arc<rustls::ServerConfig>, String> {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    // ring, as the rest of the app uses (deprecated in 0.23.48 for lacking
    // post-quantum key exchange, which loopback has no need of)
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut c = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(made.cert.clone()), CertificateDer::from(made.ca.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.key.clone())),
        )
        .map_err(|e| e.to_string())?;
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(c))
}

/// The parts of a certificate the trust stores index it by: its serial
/// number (the whole DER INTEGER), issuer and subject (DER names)
pub struct Names {
    pub serial: Vec<u8>,
    pub issuer: Vec<u8>,
    pub subject: Vec<u8>,
}

// one DER element at the start of `b`: (tag, the whole element, its contents, the rest)
type Element<'a> = (u8, &'a [u8], &'a [u8], &'a [u8]);

fn element(b: &[u8]) -> Option<Element<'_>> {
    let tag = *b.first()?;
    let first = *b.get(1)?;
    let (len, head) = if first < 0x80 {
        (first as usize, 2)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *b.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let end = head.checked_add(len)?;
    if end > b.len() {
        return None;
    }
    Some((tag, &b[..end], &b[head..end], &b[end..]))
}

/// Reads a certificate's serial, issuer and subject
pub fn names(der: &[u8]) -> Option<Names> {
    let (_, _, cert, _) = element(der)?;
    let (_, _, tbs, _) = element(cert)?;
    let (tag, _, _, mut rest) = element(tbs)?;
    // [0] version, when present
    if tag != 0xa0 {
        rest = tbs;
    }
    let (_, serial, _, rest) = element(rest)?;
    let (_, _, _, rest) = element(rest)?; // signature algorithm
    let (_, issuer, _, rest) = element(rest)?;
    let (_, _, _, rest) = element(rest)?; // validity
    let (_, subject, _, _) = element(rest)?;
    Some(Names { serial: serial.to_vec(), issuer: issuer.to_vec(), subject: subject.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use webpki::{anchor_from_trusted_cert, EndEntityCert, KeyUsage};

    fn verify(ca: &[u8], cert: &[u8], name: &str) -> Result<(), String> {
        let ca = CertificateDer::from(ca.to_vec());
        let anchor = anchor_from_trusted_cert(&ca).map_err(|e| e.to_string())?;
        let cert = CertificateDer::from(cert.to_vec());
        let ee = EndEntityCert::try_from(&cert).map_err(|e| e.to_string())?;
        #[allow(deprecated)]
        let algs = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        ee.verify_for_usage(algs.all, &[anchor], &[], UnixTime::now(), KeyUsage::server_auth(), None, None)
            .map_err(|e| format!("{e:?}"))?;
        let server = ServerName::try_from(name.to_string()).map_err(|e| e.to_string())?;
        ee.verify_is_valid_for_subject_name(&server).map_err(|e| format!("{e:?}"))
    }

    // passwords.md, Threats: the device's certificate authority misused
    // (`ca_key_erased`, the certificate's part): the certificate holds for
    // the loopback addresses only, and the authority's constraints refuse
    // any other name even in a certificate it signed
    #[test]
    fn ca_constrained_to_loopback() {
        let evil = vec![
            vec![SanType::DnsName("bank.example".try_into().unwrap())],
            vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)))],
            vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)))],
        ];
        let (made, others) = make_with(&evil).unwrap();
        verify(&made.ca, &made.cert, "127.0.0.1").unwrap();
        verify(&made.ca, &made.cert, "::1").unwrap();
        for name in ["localhost", "127.0.0.2", "bank.example"] {
            assert!(verify(&made.ca, &made.cert, name).is_err(), "{name}");
        }
        for (other, name) in others.iter().zip(["bank.example", "10.0.0.1", "127.0.0.2"]) {
            let e = verify(&made.ca, other, name).unwrap_err();
            assert!(e.contains("NameConstraint"), "{name}: {e}");
        }
    }

    #[test]
    fn long_lived_and_named() {
        let made = make().unwrap();
        let n = names(&made.cert).unwrap();
        let ca = names(&made.ca).unwrap();
        assert_eq!(n.issuer, ca.subject, "issued by the authority");
        assert_eq!(ca.issuer, ca.subject, "the authority is its own issuer");
        assert_eq!(n.serial[0], 0x02, "a DER INTEGER");
        assert_ne!(n.serial, ca.serial);
        server_config(&made).unwrap();
        assert!(names(b"\x30\x05garbage").is_none());
        assert!(names(&[]).is_none());
    }
}
