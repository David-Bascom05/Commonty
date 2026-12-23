//! AWS signature version 4, as S3 clients send it: in the Authorization
//! header, in a presigned address, and the chunked bodies.

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// How far a request's time may be from ours.
pub const SKEW: u64 = 15 * 60;
/// The longest a presigned address works.
pub const MAX_PRESIGN: u64 = 7 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// No signature at all.
    Unsigned,
    Malformed,
    UnknownKey,
    Signature,
    Time,
    Expired,
    Body,
    Checksum,
}

/// A request as it arrived. Header names are lower case.
pub struct Raw<'a> {
    pub method: &'a str,
    /// Percent encoded, as sent.
    pub path: &'a str,
    pub query: &'a str,
    pub headers: &'a [(String, String)],
}

impl<'a> Raw<'a> {
    pub fn header(&self, name: &str) -> Option<&'a str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

pub fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn encode(s: &str, slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || (slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The query's pairs, decoded.
pub fn query(q: &str) -> Option<Vec<(String, String)>> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            Some((decode(k)?, decode(v)?))
        })
        .collect()
}

fn mac(key: &[u8], data: &[u8]) -> Hmac<Sha256> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any length of key");
    m.update(data);
    m
}

fn hmac(key: &[u8], data: &str) -> [u8; 32] {
    mac(key, data.as_bytes()).finalize().into_bytes().into()
}

pub fn hash(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// The day's signing key.
pub fn signing_key(secret: &str, date: &str, region: &str) -> [u8; 32] {
    let k = hmac(format!("AWS4{secret}").as_bytes(), date);
    let k = hmac(&k, region);
    let k = hmac(&k, "s3");
    hmac(&k, "aws4_request")
}

/// `YYYYMMDDTHHMMSSZ` as seconds since 1970.
pub fn amz_time(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() != 16 || b[8] != b'T' || b[15] != b'Z' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| -> Option<u64> {
        let part = s.get(r)?;
        part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok())?
    };
    let (y, m, d) = (n(0..4)?, n(4..6)?, n(6..8)?);
    let (hh, mm, ss) = (n(9..11)?, n(11..13)?, n(13..15)?);
    if y < 1970 || !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // days since 1970 of a Gregorian date (years counted from March)
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1;
    Some((days - 719_468) * 86400 + hh * 3600 + mm * 60 + ss)
}

/// Who signed, and what the body must be.
#[derive(Debug)]
pub struct Signed {
    pub key: String,
    payload: String,
    date: String,
    scope: String,
    signing: [u8; 32],
    seed: String,
}

fn canonical_query(pairs: &[(String, String)]) -> String {
    let mut q: Vec<(String, String)> = pairs
        .iter()
        .filter(|(k, _)| k != "X-Amz-Signature")
        .map(|(k, v)| (encode(k, false), encode(v, false)))
        .collect();
    q.sort();
    q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// Checks the signature with the secret `secret_of` gives for the key named.
pub fn verify(raw: &Raw, now: u64, secret_of: impl Fn(&str) -> Option<String>) -> Result<Signed, Bad> {
    let pairs = query(raw.query).ok_or(Bad::Malformed)?;
    let param = |n: &str| pairs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    let presigned = param("X-Amz-Algorithm").is_some();
    let (credential, signed_headers, signature, date, payload) = if presigned {
        if param("X-Amz-Algorithm") != Some("AWS4-HMAC-SHA256") {
            return Err(Bad::Malformed);
        }
        (
            param("X-Amz-Credential").ok_or(Bad::Malformed)?,
            param("X-Amz-SignedHeaders").ok_or(Bad::Malformed)?,
            param("X-Amz-Signature").ok_or(Bad::Malformed)?,
            param("X-Amz-Date").ok_or(Bad::Malformed)?,
            "UNSIGNED-PAYLOAD",
        )
    } else {
        let auth = raw.header("authorization").ok_or(Bad::Unsigned)?;
        let fields = auth.strip_prefix("AWS4-HMAC-SHA256 ").ok_or(Bad::Malformed)?;
        let field = |n: &str| fields.split(',').find_map(|f| f.trim().strip_prefix(n));
        (
            field("Credential=").ok_or(Bad::Malformed)?,
            field("SignedHeaders=").ok_or(Bad::Malformed)?,
            field("Signature=").ok_or(Bad::Malformed)?,
            raw.header("x-amz-date").ok_or(Bad::Malformed)?,
            raw.header("x-amz-content-sha256").ok_or(Bad::Malformed)?,
        )
    };
    let at = amz_time(date).ok_or(Bad::Malformed)?;
    if presigned {
        let lasts: u64 = param("X-Amz-Expires").and_then(|v| v.parse().ok()).ok_or(Bad::Malformed)?;
        if lasts > MAX_PRESIGN {
            return Err(Bad::Malformed);
        }
        if now.saturating_add(SKEW) < at {
            return Err(Bad::Time);
        }
        if now >= at + lasts {
            return Err(Bad::Expired);
        }
    } else if now.abs_diff(at) > SKEW {
        return Err(Bad::Time);
    }

    let mut parts = credential.splitn(2, '/');
    let key = parts.next().ok_or(Bad::Malformed)?;
    let scope = parts.next().ok_or(Bad::Malformed)?;
    let s: Vec<&str> = scope.split('/').collect();
    if s.len() != 4 || s[0] != &date[..8] || s[2] != "s3" || s[3] != "aws4_request" {
        return Err(Bad::Malformed);
    }

    let names: Vec<&str> = signed_headers.split(';').collect();
    // the host, and every header that changes what is asked, is signed
    let unsigned_amz = raw.headers.iter().any(|(n, _)| n.starts_with("x-amz-") && !names.contains(&n.as_str()));
    if !names.contains(&"host") || unsigned_amz {
        return Err(Bad::Signature);
    }
    let mut headers = String::new();
    for n in &names {
        let values: Vec<String> = raw
            .headers
            .iter()
            .filter(|(h, _)| h == n)
            .map(|(_, v)| v.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        headers.push_str(&format!("{n}:{}\n", values.join(",")));
    }
    let path = encode(&decode(raw.path).ok_or(Bad::Malformed)?, true);
    let canonical = format!(
        "{}\n{path}\n{}\n{headers}\n{signed_headers}\n{payload}",
        raw.method,
        canonical_query(&pairs)
    );
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hash(canonical.as_bytes()));

    let secret = secret_of(key).ok_or(Bad::UnknownKey)?;
    let signing = signing_key(&secret, s[0], s[1]);
    let given = hex::decode(signature).map_err(|_| Bad::Malformed)?;
    mac(&signing, to_sign.as_bytes()).verify_slice(&given).map_err(|_| Bad::Signature)?;
    Ok(Signed {
        key: key.into(),
        payload: payload.into(),
        date: date.into(),
        scope: scope.into(),
        signing,
        seed: signature.into(),
    })
}

/// The headers that sign a request as `verify` checks it: the client's half.
/// `path` is percent encoded and `query` its pairs as they are, not encoded.
pub fn sign(method: &str, host: &str, path: &str, query: &[(String, String)], payload: &str, key: &str, secret: &str, now: u64) -> Vec<(String, String)> {
    let date = amz_date(now);
    let scope = format!("{}/us-east-1/s3/aws4_request", &date[..8]);
    let signed = "host;x-amz-content-sha256;x-amz-date";
    let canonical = format!(
        "{method}\n{path}\n{}\nhost:{host}\nx-amz-content-sha256:{payload}\nx-amz-date:{date}\n\n{signed}\n{payload}",
        canonical_query(query)
    );
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hash(canonical.as_bytes()));
    let signature = hex::encode(mac(&signing_key(secret, &date[..8], "us-east-1"), to_sign.as_bytes()).finalize().into_bytes());
    vec![
        ("authorization".into(), format!("AWS4-HMAC-SHA256 Credential={key}/{scope}, SignedHeaders={signed}, Signature={signature}")),
        ("x-amz-content-sha256".into(), payload.into()),
        ("x-amz-date".into(), date),
    ]
}

/// Seconds since 1970 as `YYYYMMDDTHHMMSSZ`.
pub fn amz_date(now: u64) -> String {
    let (days, secs) = (now / 86400, now % 86400);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    format!("{y}{m:02}{d:02}T{:02}{:02}{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut c, b| {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1));
        }
        c
    })
}

fn base64(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// A checksum a client named and we can compute must hold.
fn checksum(name: &str, value: &str, data: &[u8]) -> Result<(), Bad> {
    let ours = match name {
        "x-amz-checksum-crc32" => base64(&crc32(data).to_be_bytes()),
        "x-amz-checksum-sha256" => base64(&Sha256::digest(data)),
        "content-md5" => base64(&crate::md5::md5(data)),
        _ => return Ok(()),
    };
    (ours == value.trim()).then_some(()).ok_or(Bad::Checksum)
}

impl Signed {
    /// The body as the object's bytes, checked against what was signed.
    pub fn body(&self, raw: &Raw, body: Vec<u8>) -> Result<Vec<u8>, Bad> {
        let (data, trailers) = match self.payload.as_str() {
            "UNSIGNED-PAYLOAD" => (body, Vec::new()),
            "STREAMING-AWS4-HMAC-SHA256-PAYLOAD" | "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER" => {
                self.chunks(&body, true)?
            }
            "STREAMING-UNSIGNED-PAYLOAD-TRAILER" => self.chunks(&body, false)?,
            h => {
                if hash(&body) != h {
                    return Err(Bad::Body);
                }
                (body, Vec::new())
            }
        };
        if let Some(n) = raw.header("x-amz-decoded-content-length") {
            if n.parse() != Ok(data.len()) {
                return Err(Bad::Body);
            }
        }
        for (n, v) in raw.headers.iter().chain(&trailers) {
            checksum(n, v, &data)?;
        }
        Ok(data)
    }

    #[allow(clippy::type_complexity)]
    fn chunks(&self, body: &[u8], signed: bool) -> Result<(Vec<u8>, Vec<(String, String)>), Bad> {
        let mut out = Vec::with_capacity(body.len());
        let mut rest = body;
        let mut previous = self.seed.clone();
        let line = |rest: &mut &[u8]| -> Result<String, Bad> {
            let at = rest.windows(2).position(|w| w == b"\r\n").ok_or(Bad::Body)?;
            let text = String::from_utf8(rest[..at].to_vec()).map_err(|_| Bad::Body)?;
            *rest = &rest[at + 2..];
            Ok(text)
        };
        loop {
            let head = line(&mut rest)?;
            let (size, ext) = head.split_once(';').unwrap_or((head.as_str(), ""));
            let size = usize::from_str_radix(size, 16).map_err(|_| Bad::Body)?;
            if size > rest.len() {
                return Err(Bad::Body);
            }
            let data = &rest[..size];
            if signed {
                let given = ext.strip_prefix("chunk-signature=").ok_or(Bad::Signature)?;
                let to_sign = format!(
                    "AWS4-HMAC-SHA256-PAYLOAD\n{}\n{}\n{previous}\n{}\n{}",
                    self.date,
                    self.scope,
                    hash(b""),
                    hash(data)
                );
                let bytes = hex::decode(given).map_err(|_| Bad::Signature)?;
                mac(&self.signing, to_sign.as_bytes()).verify_slice(&bytes).map_err(|_| Bad::Signature)?;
                previous = given.into();
            }
            if size == 0 {
                break;
            }
            out.extend_from_slice(data);
            rest = rest[size..].strip_prefix(b"\r\n").ok_or(Bad::Body)?;
        }
        let mut trailers = Vec::new();
        while !rest.is_empty() {
            let l = line(&mut rest)?;
            if let Some((n, v)) = l.split_once(':') {
                trailers.push((n.to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        Ok((out, trailers))
    }
}
