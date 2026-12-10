//! AirPlay pairing (docs/design/movies.md, Casting): a TV is paired once with
//! the PIN it shows (HomeKit pair-setup: SRP-6a over the 3072-bit group with
//! SHA-512, then Ed25519 long-term keys swapped), its key kept sealed on this
//! device, and before every cast it proves that key (pair-verify: X25519,
//! HKDF-SHA-512, ChaCha20-Poly1305) on the connection the film's link then
//! goes over. A TV whose key changed is refused, never paired again silently.
use num_bigint::BigUint;
use ring::{aead, agreement, digest, hkdf, rand::SystemRandom, signature};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// What the window is told when a TV's key is not the one paired here.
pub(crate) const KEY_CHANGED: &str = "this TV's key changed since it was paired";

// TLV8 types (HomeKit)
const METHOD: u8 = 0;
const IDENTIFIER: u8 = 1;
const SALT: u8 = 2;
const PUBLIC_KEY: u8 = 3;
const PROOF: u8 = 4;
const ENCRYPTED: u8 = 5;
const STATE: u8 = 6;
const ERROR: u8 = 7;
const SIGNATURE: u8 = 10;

pub(crate) fn tlv(items: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (t, v) in items {
        if v.is_empty() { out.extend_from_slice(&[*t, 0]); }
        for c in v.chunks(255) {
            out.extend_from_slice(&[*t, c.len() as u8]);
            out.extend_from_slice(c);
        }
    }
    out
}

/// TLV8 items, a value longer than 255 bytes joined again; None on bad bytes.
pub(crate) fn untlv(b: &[u8]) -> Option<Vec<(u8, Vec<u8>)>> {
    let (mut out, mut at, mut more) = (Vec::<(u8, Vec<u8>)>::new(), 0usize, false);
    while at < b.len() {
        let (t, l) = (b[at], *b.get(at + 1)? as usize);
        let v = b.get(at + 2..at + 2 + l)?;
        match out.last_mut() {
            Some((lt, lv)) if more && *lt == t => lv.extend_from_slice(v),
            _ => out.push((t, v.to_vec())),
        }
        more = l == 255;
        at += 2 + l;
    }
    Some(out)
}

fn get(items: &[(u8, Vec<u8>)], t: u8) -> Option<&[u8]> { items.iter().find(|(k, _)| *k == t).map(|(_, v)| v.as_slice()) }

// ---- SRP-6a (RFC 5054), the client's side

pub(crate) const N3072: &str = "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3BE39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF6955817183995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E208E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF";

pub(crate) fn big(hex: &str) -> BigUint { BigUint::parse_bytes(hex.as_bytes(), 16).unwrap_or_default() }

pub(crate) type Hash = fn(&[&[u8]]) -> Vec<u8>;

pub(crate) fn sha512(parts: &[&[u8]]) -> Vec<u8> {
    let mut c = digest::Context::new(&digest::SHA512);
    for p in parts { c.update(p); }
    c.finish().as_ref().to_vec()
}

/// The numbers both sides reach: k, x, u, A and the premaster secret S.
// k, x and u are read only by the RFC 5054 check
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Srp {
    pub k: BigUint,
    pub x: BigUint,
    pub u: BigUint,
    pub a_pub: BigUint,
    pub s: BigUint,
}

pub(crate) fn srp(h: Hash, (n, g): (&BigUint, &BigUint), user: &[u8], pass: &[u8], salt: &[u8], b_pub: &[u8], a: &BigUint) -> Option<Srp> {
    let len = n.to_bytes_be().len();
    let pad = |v: &BigUint| { let b = v.to_bytes_be(); [vec![0; len.saturating_sub(b.len())], b].concat() };
    let int = |b: Vec<u8>| BigUint::from_bytes_be(&b);
    let b = BigUint::from_bytes_be(b_pub);
    if (&b % n) == BigUint::ZERO { return None; }
    let a_pub = g.modpow(a, n);
    let k = int(h(&[&n.to_bytes_be(), &pad(g)]));
    let u = int(h(&[&pad(&a_pub), &pad(&b)]));
    if u == BigUint::ZERO { return None; }
    let x = int(h(&[salt, &h(&[user, b":", pass])]));
    let base = (&b % n + n - (&k * g.modpow(&x, n)) % n) % n;
    let s = base.modpow(&(a + &u * &x), n);
    Some(Srp { k, x, u, a_pub, s })
}

/// HomeKit's session key K and proofs M1 (ours) and M2 (the TV's).
pub(crate) fn proofs(h: Hash, (n, g): (&BigUint, &BigUint), user: &[u8], salt: &[u8], b_pub: &[u8], srp: &Srp) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let key = h(&[&srp.s.to_bytes_be()]);
    let ng: Vec<u8> = h(&[&n.to_bytes_be()]).iter().zip(h(&[&g.to_bytes_be()])).map(|(a, b)| a ^ b).collect();
    let a = srp.a_pub.to_bytes_be();
    let m1 = h(&[&ng, &h(&[user]), salt, &a, &BigUint::from_bytes_be(b_pub).to_bytes_be(), &key]);
    let m2 = h(&[&a, &m1, &key]);
    (key, m1, m2)
}

// ---- the keys around it

pub(crate) fn hkdf32(ikm: &[u8], salt: &str, info: &str) -> [u8; 32] {
    struct Len;
    impl hkdf::KeyType for Len { fn len(&self) -> usize { 32 } }
    let mut out = [0u8; 32];
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA512, salt.as_bytes()).extract(ikm);
    if let Ok(okm) = prk.expand(&[info.as_bytes()], Len) { let _ = okm.fill(&mut out); }
    out
}

fn nonce(n: &[u8; 8]) -> aead::Nonce {
    let mut b = [0u8; 12];
    b[4..].copy_from_slice(n);
    aead::Nonce::assume_unique_for_key(b)
}

pub(crate) fn seal(key: &[u8; 32], n: &[u8; 8], plain: &[u8]) -> Vec<u8> {
    let mut b = plain.to_vec();
    if let Ok(k) = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, key) {
        let _ = aead::LessSafeKey::new(k).seal_in_place_append_tag(nonce(n), aead::Aad::empty(), &mut b);
    }
    b
}

pub(crate) fn open(key: &[u8; 32], n: &[u8; 8], sealed: &[u8]) -> Option<Vec<u8>> {
    let k = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, key).ok()?);
    let mut b = sealed.to_vec();
    let len = k.open_in_place(nonce(n), aead::Aad::empty(), &mut b).ok()?.len();
    b.truncate(len);
    Some(b)
}

fn signs(key: &[u8], msg: &[u8], sig: &[u8]) -> bool { signature::UnparsedPublicKey::new(&signature::ED25519, key).verify(msg, sig).is_ok() }

fn random<const N: usize>() -> Result<[u8; N], String> { commonty_storage::crypto::random_bytes::<N>().map_err(|e| e.to_string()) }

// ---- HTTP, one connection kept open

/// An HTTP connection to a TV, kept open: pairing, the proof and the cast all
/// go over the one the TV proved itself on.
pub(crate) struct Http {
    s: TcpStream,
    host: String,
    // the most one request and its answer may take, however the TV trickles it
    limit: Duration,
}

impl Http {
    pub(crate) fn connect(addr: SocketAddr) -> Result<Self, String> { Self::connect_within(addr, Duration::from_secs(10)) }

    pub(crate) fn connect_within(addr: SocketAddr, limit: Duration) -> Result<Self, String> {
        let s = TcpStream::connect_timeout(&addr, Duration::from_secs(4).min(limit)).map_err(|e| e.to_string())?;
        Ok(Http { s, host: addr.to_string(), limit })
    }

    // the time left before `until`, as a socket timeout; an error once it has run out
    fn left(&self, until: Instant) -> Result<(), String> {
        let left = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or("the TV took too long to answer")?;
        self.s.set_read_timeout(Some(left)).and_then(|_| self.s.set_write_timeout(Some(left))).map_err(|e| e.to_string())
    }

    pub(crate) fn post(&mut self, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<(u16, Vec<u8>), String> {
        let until = Instant::now() + self.limit;
        let io = |e: std::io::Error| if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) { "the TV took too long to answer".to_string() } else { e.to_string() };
        self.left(until)?;
        let mut req = format!("POST {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: AirPlay/320.20\r\nConnection: keep-alive\r\nContent-Length: {}\r\n", self.host, body.len());
        for (k, v) in headers { req.push_str(&format!("{k}: {v}\r\n")); }
        req.push_str("\r\n");
        let mut out = req.into_bytes();
        out.extend_from_slice(body);
        self.s.write_all(&out).map_err(io)?;
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 16 << 10 { return Err("the TV's answer is too long".into()); }
            self.left(until)?;
            self.s.read_exact(&mut b).map_err(io)?;
            head.push(b[0]);
        }
        let text = String::from_utf8_lossy(&head);
        let code = text.split(' ').nth(1).and_then(|c| c.parse::<u16>().ok()).ok_or("not an HTTP answer")?;
        let len = text.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok())).unwrap_or(0);
        if len > 1 << 20 { return Err("the TV's answer is too long".into()); }
        let mut body = vec![0u8; len];
        let mut got = 0;
        while got < len {
            self.left(until)?;
            match self.s.read(&mut body[got..]).map_err(io)? {
                0 => return Err("the TV closed the connection".into()),
                n => got += n,
            }
        }
        Ok((code, body))
    }

    // one pairing message and the TV's answer, at the state expected
    fn step(&mut self, path: &str, items: &[(u8, &[u8])], state: u8) -> Result<Vec<(u8, Vec<u8>)>, String> {
        let (code, body) = self.post(path, &[("X-Apple-HKP", "3"), ("Content-Type", "application/octet-stream")], &tlv(items))?;
        if code != 200 { return Err(format!("the TV said {code} to pairing")); }
        let r = untlv(&body).ok_or("the TV's pairing answer is damaged")?;
        match get(&r, ERROR) {
            Some([2]) => return Err("the TV did not take that PIN".into()),
            Some([3]) | Some([5]) => return Err("the TV wants a rest from pairing; try again later".into()),
            Some(_) => return Err("the TV refused to pair".into()),
            None => {}
        }
        if get(&r, STATE) != Some(&[state]) { return Err("the TV answered pairing out of turn".into()); }
        Ok(r)
    }
}

/// A TV paired here: its pairing id and Ed25519 key, and ours for it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Paired {
    pub tv: Vec<u8>,
    pub tv_key: [u8; 32],
    pub me: Vec<u8>,
    pub seed: [u8; 32],
}

/// Ask the TV to show a PIN; the connection carries the pairing after it.
pub(crate) fn pin_start(addr: SocketAddr) -> Result<Http, String> {
    let mut h = Http::connect(addr)?;
    match h.post("/pair-pin-start", &[("X-Apple-HKP", "3")], b"")?.0 {
        200 => Ok(h),
        code => Err(format!("the TV said {code} when asked for a PIN")),
    }
}

/// Pair with the PIN the TV shows (pair-setup, M1 to M6).
pub(crate) fn pair_setup(h: &mut Http, pin: &str) -> Result<Paired, String> {
    let m2 = h.step("/pair-setup", &[(METHOD, &[0]), (STATE, &[1])], 2)?;
    let (Some(salt), Some(b_pub)) = (get(&m2, SALT), get(&m2, PUBLIC_KEY)) else { return Err("the TV's pairing answer is damaged".into()) };
    let (n, g) = (big(N3072), BigUint::from(5u8));
    let a = BigUint::from_bytes_be(&random::<32>()?);
    let s = srp(sha512, (&n, &g), b"Pair-Setup", pin.as_bytes(), salt, b_pub, &a).ok_or("the TV's pairing numbers are not valid")?;
    let (key, m1, m2) = proofs(sha512, (&n, &g), b"Pair-Setup", salt, b_pub, &s);
    let m4 = h.step("/pair-setup", &[(STATE, &[3]), (PUBLIC_KEY, &s.a_pub.to_bytes_be()), (PROOF, &m1)], 4)?;
    if get(&m4, PROOF) != Some(&m2[..]) { return Err("the TV did not prove it knows the PIN".into()); }
    let seed = random::<32>()?;
    let id = random::<16>()?;
    let me = format!("{}-{}-{}-{}-{}", hex::encode_upper(&id[..4]), hex::encode_upper(&id[4..6]), hex::encode_upper(&id[6..8]), hex::encode_upper(&id[8..10]), hex::encode_upper(&id[10..])).into_bytes();
    let ours = signature::Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| "no signing key")?;
    let pk = signature::KeyPair::public_key(&ours).as_ref().to_vec();
    let enc = hkdf32(&key, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
    let x = hkdf32(&key, "Pair-Setup-Controller-Sign-Salt", "Pair-Setup-Controller-Sign-Info");
    let sig = ours.sign(&[&x[..], &me, &pk].concat());
    let sub = tlv(&[(IDENTIFIER, &me), (PUBLIC_KEY, &pk), (SIGNATURE, sig.as_ref())]);
    let m6 = h.step("/pair-setup", &[(STATE, &[5]), (ENCRYPTED, &seal(&enc, b"PS-Msg05", &sub))], 6)?;
    let inner = get(&m6, ENCRYPTED).and_then(|e| open(&enc, b"PS-Msg06", e)).and_then(|p| untlv(&p)).ok_or("the TV's keys did not open")?;
    let (Some(tv), Some(tv_key), Some(tv_sig)) = (get(&inner, IDENTIFIER), get(&inner, PUBLIC_KEY), get(&inner, SIGNATURE)) else { return Err("the TV sent no key".into()) };
    let tv_key: [u8; 32] = tv_key.try_into().map_err(|_| "the TV's key is not Ed25519")?;
    let ax = hkdf32(&key, "Pair-Setup-Accessory-Sign-Salt", "Pair-Setup-Accessory-Sign-Info");
    if !signs(&tv_key, &[&ax[..], tv, &tv_key].concat(), tv_sig) { return Err("the TV's key did not sign".into()); }
    Ok(Paired { tv: tv.to_vec(), tv_key, me, seed })
}

/// A connection to a TV that proved, on it, the key paired here.
pub(crate) struct Proven(pub(crate) Http);

/// Pair-verify: the TV signs this exchange with its long-term key, which
/// must be the one paired here; then we sign it with ours.
pub(crate) fn pair_verify(mut h: Http, p: &Paired) -> Result<Proven, String> {
    let rng = SystemRandom::new();
    let eph = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &rng).map_err(|_| "no random numbers")?;
    let ours = eph.compute_public_key().map_err(|_| "no key")?.as_ref().to_vec();
    let m2 = h.step("/pair-verify", &[(STATE, &[1]), (PUBLIC_KEY, &ours)], 2)?;
    let (Some(theirs), Some(enc)) = (get(&m2, PUBLIC_KEY), get(&m2, ENCRYPTED)) else { return Err("the TV's answer is damaged".into()) };
    let shared = agreement::agree_ephemeral(eph, &agreement::UnparsedPublicKey::new(&agreement::X25519, theirs), |s| s.to_vec()).map_err(|_| "the TV's key exchange is not valid")?;
    let key = hkdf32(&shared, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info");
    let inner = open(&key, b"PV-Msg02", enc).and_then(|i| untlv(&i)).ok_or("the TV's proof did not open")?;
    let (Some(id), Some(sig)) = (get(&inner, IDENTIFIER), get(&inner, SIGNATURE)) else { return Err(KEY_CHANGED.into()) };
    if id != p.tv || !signs(&p.tv_key, &[theirs, id, &ours].concat(), sig) { return Err(KEY_CHANGED.into()); }
    let me = signature::Ed25519KeyPair::from_seed_unchecked(&p.seed).map_err(|_| "no signing key")?;
    let sig = me.sign(&[&ours[..], &p.me, theirs].concat());
    let sub = tlv(&[(IDENTIFIER, &p.me), (SIGNATURE, sig.as_ref())]);
    h.step("/pair-verify", &[(STATE, &[3]), (ENCRYPTED, &seal(&key, b"PV-Msg03", &sub))], 4)?;
    Ok(Proven(h))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn hx(s: &str) -> Vec<u8> { hex::decode(s.split_whitespace().collect::<String>()).unwrap() }

    // RFC 5054 appendix B: the 1024-bit group, SHA-1
    #[test]
    fn srp_meets_rfc_5054s_vectors() {
        let sha1: Hash = |parts| { let mut c = digest::Context::new(&digest::SHA1_FOR_LEGACY_USE_ONLY); for p in parts { c.update(p); } c.finish().as_ref().to_vec() };
        let n = BigUint::from_bytes_be(&hx("EEAF0AB9 ADB38DD6 9C33F80A FA8FC5E8 60726187 75FF3C0B 9EA2314C 9C256576 D674DF74 96EA81D3 383B4813
            D692C6E0 E0D5D8E2 50B98BE4 8E495C1D 6089DAD1 5DC7D7B4 6154D6B6 CE8EF4AD 69B15D49 82559B29 7BCF1885 C529F566 660E57EC 68EDBC3C 05726CC0
            2FD4CBF4 976EAA9A FD5138FE 8376435B 9FC61D2F C0EB06E3"));
        assert_eq!(n.bits(), 1024);
        assert_eq!(big(N3072).bits(), 3072);
        let b_pub = hx("BD0C6151 2C692C0C B6D041FA 01BB152D 4916A1E7 7AF46AE1 05393011 BAF38964 DC46A067 0DD125B9 5A981652 236F99D9 B681CBF8 7837EC99
            6C6DA044 53728610 D0C6DDB5 8B318885 D7D82C7F 8DEB75CE 7BD4FBAA 37089E6F 9C6059F3 88838E7A 00030B33 1EB76840 910440B1 B27AAEAE EB4012B7 D7665238
            A8E3FB00 4B117B58");
        let a = BigUint::from_bytes_be(&hx("60975527 035CF2AD 1989806F 0407210B C81EDC04 E2762A56 AFD529DD DA2D4393"));
        let s = srp(sha1, (&n, &BigUint::from(2u8)), b"alice", b"password123", &hx("BEB25379 D1A8581E B5A72767 3A2441EE"), &b_pub, &a).unwrap();
        assert_eq!(s.k.to_bytes_be(), hx("7556AA04 5AEF2CDD 07ABAF0F 665C3E81 8913186F"));
        assert_eq!(s.x.to_bytes_be(), hx("94B7555A ABE9127C C58CCF49 93DB6CF8 4D16C124"));
        assert_eq!(s.u.to_bytes_be(), hx("CE38B959 3487DA98 554ED47D 70A7AE5F 462EF019"));
        assert_eq!(s.a_pub.to_bytes_be(), hx("61D5E490 F6F1B795 47B0704C 436F523D D0E560F0 C64115BB 72557EC4 4352E890 3211C046 92272D8B 2D1A5358 A2CF1B6E
            0BFCF99F 921530EC 8E393561 79EAE45E 42BA92AE ACED8251 71E1E8B9 AF6D9C03 E1327F44 BE087EF0 6530E69F 66615261 EEF54073 CA11CF58 58F0EDFD FE15EFEA
            B349EF5D 76988A36 72FAC47B 0769447B"));
        assert_eq!(s.s.to_bytes_be(), hx("B0DC82BA BCF30674 AE450C02 87745E79 90A3381F 63B387AA F271A10D 233861E3 59B48220 F7C4693C 9AE12B0A 6F67809F
            0876E2D0 13800D6C 41BB59B6 D5979B5C 00A172B4 A2A5903A 0BDCAF8A 709585EB 2AFAFA8F 3499B200 210DCC1F 10EB3394 3CD67FC8 8A2F39A4 BE5BEC4E C0A3212D
            C346D7E4 74B29EDE 8A469FFE CA686E5A"));
        // a B of zero (mod N) is refused
        assert!(srp(sha1, (&n, &BigUint::from(2u8)), b"alice", b"p", b"s", &n.to_bytes_be(), &a).is_none());
    }

    #[test]
    fn tlv8_splits_and_joins_long_values() {
        let long = vec![7u8; 600];
        let b = tlv(&[(STATE, &[1]), (PUBLIC_KEY, &long), (PROOF, &[]), (SIGNATURE, &[9])]);
        assert_eq!(b.len(), 3 + (2 + 255) * 2 + 2 + 90 + 2 + 3);
        let r = untlv(&b).unwrap();
        assert_eq!(r, vec![(STATE, vec![1]), (PUBLIC_KEY, long), (PROOF, vec![]), (SIGNATURE, vec![9])]);
        for cut in 0..b.len() { let _ = untlv(&b[..cut]); }
        assert!(untlv(&[6, 2, 1]).is_none());
    }

    #[test]
    fn sealed_messages_open_only_with_their_key_and_nonce() {
        let k = hkdf32(b"shared", "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info");
        let s = seal(&k, b"PV-Msg02", b"hello");
        assert_eq!(open(&k, b"PV-Msg02", &s).as_deref(), Some(&b"hello"[..]));
        assert_eq!(open(&k, b"PV-Msg03", &s), None);
        assert_eq!(open(&hkdf32(b"other", "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info"), b"PV-Msg02", &s), None);
    }

    /// A fake AirPlay TV for the tests: it shows `pin`, pairs with HomeKit's
    /// pair-setup, proves `key` in pair-verify, and records every request
    /// (its first line, and whether it carried `watch`).
    pub(crate) struct FakeTv {
        pub pin: String,
        pub id: Vec<u8>,
        pub key: [u8; 32],
        pub watch: String,
    }

    // one request off a connection: (first line, headers and body as text, body)
    fn request(s: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") { s.read_exact(&mut b).ok()?; head.push(b[0]); }
        let text = String::from_utf8_lossy(&head).into_owned();
        let len = text.lines().find_map(|l| l.strip_prefix("Content-Length: ")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let mut body = vec![0u8; len];
        s.read_exact(&mut body).ok()?;
        Some((text.lines().next()?.to_string(), text + &String::from_utf8_lossy(&body), body))
    }

    fn reply(s: &mut TcpStream, code: u16, body: &[u8]) {
        let _ = s.write_all(format!("HTTP/1.1 {code} OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes());
        let _ = s.write_all(body);
    }

    impl FakeTv {
        /// Serve connections until the test ends; returns what was asked.
        pub(crate) fn serve(self, l: std::net::TcpListener, conns: usize) -> std::thread::JoinHandle<Vec<String>> {
            std::thread::spawn(move || {
                let mut seen = Vec::new();
                for _ in 0..conns {
                    let Ok((mut s, _)) = l.accept() else { break };
                    self.connection(&mut s, &mut seen);
                }
                seen
            })
        }

        fn connection(&self, s: &mut TcpStream, seen: &mut Vec<String>) {
            let (n, g) = (big(N3072), BigUint::from(5u8));
            let salt = [3u8; 16];
            let b = BigUint::from_bytes_be(&[5u8; 32]);
            let mut setup: Option<(Vec<u8>, BigUint)> = None;
            let mut key = Vec::new();
            let mut verify: Option<([u8; 32], Vec<u8>, Vec<u8>)> = None;
            while let Some((line, all, body)) = request(s) {
                seen.push(line.clone() + if all.contains(&self.watch) { " +url" } else { "" });
                let r = untlv(&body).unwrap_or_default();
                let state = get(&r, STATE).and_then(|s| s.first().copied());
                let path = line.split(' ').nth(1).unwrap_or_default().to_string();
                match (path.as_str(), state) {
                    ("/pair-pin-start", _) => reply(s, 200, b""),
                    ("/pair-setup", Some(1)) => {
                        let x = BigUint::from_bytes_be(&sha512(&[&salt, &sha512(&[b"Pair-Setup", b":", self.pin.as_bytes()])]));
                        let v = g.modpow(&x, &n);
                        let k = BigUint::from_bytes_be(&sha512(&[&n.to_bytes_be(), &{ let mut p = vec![0u8; 383]; p.push(5); p }]));
                        let b_pub = (&k * &v + g.modpow(&b, &n)) % &n;
                        setup = Some((b_pub.to_bytes_be(), v));
                        reply(s, 200, &tlv(&[(STATE, &[2]), (SALT, &salt), (PUBLIC_KEY, &b_pub.to_bytes_be())]));
                    }
                    ("/pair-setup", Some(3)) => {
                        let (b_pub, v) = setup.clone().unwrap();
                        let a_pub = BigUint::from_bytes_be(get(&r, PUBLIC_KEY).unwrap());
                        let pad = |x: &BigUint| { let b = x.to_bytes_be(); [vec![0; 384 - b.len()], b].concat() };
                        let u = BigUint::from_bytes_be(&sha512(&[&pad(&a_pub), &pad(&BigUint::from_bytes_be(&b_pub))]));
                        let sv = (&a_pub * v.modpow(&u, &n)).modpow(&b, &n);
                        let srp_ = Srp { k: BigUint::ZERO, x: BigUint::ZERO, u, a_pub, s: sv };
                        let (k, m1, m2) = proofs(sha512, (&n, &g), b"Pair-Setup", &salt, &b_pub, &srp_);
                        if get(&r, PROOF) != Some(&m1[..]) { reply(s, 200, &tlv(&[(STATE, &[4]), (ERROR, &[2])])); continue; }
                        key = k;
                        reply(s, 200, &tlv(&[(STATE, &[4]), (PROOF, &m2)]));
                    }
                    ("/pair-setup", Some(5)) => {
                        let enc = hkdf32(&key, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
                        assert!(open(&enc, b"PS-Msg05", get(&r, ENCRYPTED).unwrap()).is_some());
                        let kp = signature::Ed25519KeyPair::from_seed_unchecked(&self.key).unwrap();
                        let pk = signature::KeyPair::public_key(&kp).as_ref().to_vec();
                        let ax = hkdf32(&key, "Pair-Setup-Accessory-Sign-Salt", "Pair-Setup-Accessory-Sign-Info");
                        let sig = kp.sign(&[&ax[..], &self.id, &pk].concat());
                        let sub = tlv(&[(IDENTIFIER, &self.id), (PUBLIC_KEY, &pk), (SIGNATURE, sig.as_ref())]);
                        reply(s, 200, &tlv(&[(STATE, &[6]), (ENCRYPTED, &seal(&enc, b"PS-Msg06", &sub))]));
                    }
                    ("/pair-verify", Some(1)) => {
                        let theirs = get(&r, PUBLIC_KEY).unwrap().to_vec();
                        let eph = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &SystemRandom::new()).unwrap();
                        let ours = eph.compute_public_key().unwrap().as_ref().to_vec();
                        let shared = agreement::agree_ephemeral(eph, &agreement::UnparsedPublicKey::new(&agreement::X25519, &theirs), |s| s.to_vec()).unwrap();
                        let k = hkdf32(&shared, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info");
                        let kp = signature::Ed25519KeyPair::from_seed_unchecked(&self.key).unwrap();
                        let sig = kp.sign(&[&ours[..], &self.id, &theirs].concat());
                        let sub = tlv(&[(IDENTIFIER, &self.id), (SIGNATURE, sig.as_ref())]);
                        reply(s, 200, &tlv(&[(STATE, &[2]), (PUBLIC_KEY, &ours), (ENCRYPTED, &seal(&k, b"PV-Msg02", &sub))]));
                        verify = Some((k, ours, theirs));
                    }
                    ("/pair-verify", Some(3)) => {
                        let (k, _, _) = verify.clone().unwrap();
                        let ok = open(&k, b"PV-Msg03", get(&r, ENCRYPTED).unwrap()).is_some();
                        let answer = if ok { tlv(&[(STATE, &[4])]) } else { tlv(&[(STATE, &[4]), (ERROR, &[2])]) };
                        reply(s, 200, &answer);
                    }
                    _ => reply(s, 200, b""),
                }
            }
        }
    }

    pub(crate) fn listener() -> (std::net::TcpListener, SocketAddr) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let a = l.local_addr().unwrap();
        (l, a)
    }

    #[test]
    fn pairing_with_the_pin_then_proving_the_key() {
        let (l, addr) = listener();
        let tv = FakeTv { pin: "4821".into(), id: b"AA:BB:CC:DD:EE:FF".to_vec(), key: [9; 32], watch: "http://lan/tok".into() }.serve(l, 2);
        let mut h = pin_start(addr).unwrap();
        let p = pair_setup(&mut h, "4821").unwrap();
        drop(h);
        assert_eq!(p.tv, b"AA:BB:CC:DD:EE:FF");
        let tv_pk = signature::KeyPair::public_key(&signature::Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap()).as_ref().to_vec();
        assert_eq!(p.tv_key[..], tv_pk[..]);
        assert!(pair_verify(Http::connect(addr).unwrap(), &p).is_ok());
        assert_eq!(tv.join().unwrap(), ["POST /pair-pin-start HTTP/1.1", "POST /pair-setup HTTP/1.1", "POST /pair-setup HTTP/1.1", "POST /pair-setup HTTP/1.1",
            "POST /pair-verify HTTP/1.1", "POST /pair-verify HTTP/1.1"]);
    }

    #[test]
    fn a_wrong_pin_pairs_nothing() {
        let (l, addr) = listener();
        let tv = FakeTv { pin: "4821".into(), id: b"tv".to_vec(), key: [9; 32], watch: "http://lan/tok".into() }.serve(l, 1);
        let mut h = pin_start(addr).unwrap();
        assert_eq!(pair_setup(&mut h, "4822").unwrap_err(), "the TV did not take that PIN");
        drop(h);
        assert_eq!(tv.join().unwrap().len(), 3);
    }

    #[test]
    fn a_tv_proving_another_key_or_name_is_refused() {
        let paired = |key: [u8; 32], id: &[u8]| Paired {
            tv: id.to_vec(),
            tv_key: signature::KeyPair::public_key(&signature::Ed25519KeyPair::from_seed_unchecked(&key).unwrap()).as_ref().try_into().unwrap(),
            me: b"ME".to_vec(),
            seed: [1; 32],
        };
        for (stored, id) in [(paired([8; 32], b"tv"), "another key"), (paired([9; 32], b"other"), "another name")] {
            let (l, addr) = listener();
            let tv = FakeTv { pin: "0000".into(), id: b"tv".to_vec(), key: [9; 32], watch: "http://lan/tok".into() }.serve(l, 1);
            assert_eq!(pair_verify(Http::connect(addr).unwrap(), &stored).err().as_deref(), Some(KEY_CHANGED), "{id}");
            // the TV never got our half
            assert_eq!(tv.join().unwrap(), ["POST /pair-verify HTTP/1.1"], "{id}");
        }
    }

    // a TV that trickles its answer a byte at a time is cut off at the limit
    #[test]
    fn a_request_has_one_deadline() {
        let (l, addr) = listener();
        let tv = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = request(&mut s);
            for b in b"HTTP/1.1 200 OK\r\n" { if s.write_all(&[*b]).is_err() { break; } std::thread::sleep(Duration::from_millis(100)); }
        });
        let t0 = Instant::now();
        let mut h = Http::connect_within(addr, Duration::from_millis(500)).unwrap();
        assert_eq!(h.post("/pair-verify", &[], b"").unwrap_err(), "the TV took too long to answer");
        assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
        drop(h);
        tv.join().unwrap();
    }
}
