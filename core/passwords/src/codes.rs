//! One-time codes (RFC 6238) from what a login keeps for them: a bare
//! secret, an `otpauth://` address with its own length, time and hash, or
//! Steam's `steam://` secret, whose codes are letters. Made here, so that a
//! browser gets a code and never the secret (docs/design/extension.md)

use hmac::{Hmac, KeyInit, Mac};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hash {
    Sha1,
    Sha256,
    Sha512,
}

/// How a login's codes are made
pub struct Codes {
    secret: zeroize::Zeroizing<Vec<u8>>,
    hash: Hash,
    digits: u32,
    period: u64,
    steam: bool,
}

// RFC 4648 base32, as people paste it: any case, spaces, dashes, no padding
fn base32(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut n) = (Vec::new(), 0u32, 0u32);
    for c in s.trim_end_matches('=').bytes().filter(|c| !matches!(c, b' ' | b'-')) {
        let v = match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        bits = (bits << 5 | u32::from(v)) & 0xfff;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// What a site's QR picture sets up: what a login keeps for its codes, and
/// whose they are as the picture says it, for the person to look at first
pub struct SetUp {
    pub keep: zeroize::Zeroizing<String>,
    pub site: String,
    pub account: String,
}

impl SetUp {
    /// From a picture's dots, as the extension sends them. Only an address
    /// that sets up codes this app can make: no other words are told
    pub fn seen(wide: u64, high: u64, dots: &str) -> Option<SetUp> {
        use base64::Engine;
        // no larger than the largest picture, before anything is made of it
        if dots.len() > crate::qr::MOST * crate::qr::MOST / 6 + 8 {
            return None;
        }
        let bits = base64::engine::general_purpose::STANDARD.decode(dots).ok()?;
        Self::of(&crate::qr::read(&crate::qr::Picture::new(usize::try_from(wide).ok()?, usize::try_from(high).ok()?, &bits)?)?)
    }

    fn of(words: &str) -> Option<SetUp> {
        let words = words.trim();
        if words.len() > 2000 || words.chars().any(char::is_control) || !words.get(..10)?.eq_ignore_ascii_case("otpauth://") {
            return None;
        }
        Codes::read(words)?;
        let (path, query) = words[10..].split_once('?')?;
        let label = plain(path.split_once('/').map_or("", |(_, l)| l))?;
        let (before, account) = label.split_once(':').unwrap_or(("", &label));
        let issuer = query.split('#').next()?.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| k.eq_ignore_ascii_case("issuer")).and_then(|(_, v)| plain(&v.replace('+', " ")));
        // letters and signs that are seen, so that none turns the others round
        let shown = |s: &str| s.chars().filter(|c| c.is_alphanumeric() || c.is_ascii_graphic() || *c == ' ').take(80).collect::<String>().trim().to_string();
        Some(SetUp { keep: words.to_string().into(), site: shown(issuer.as_deref().filter(|i| !i.trim().is_empty()).unwrap_or(before)), account: shown(account) })
    }
}

// %20 and the like in an address
fn plain(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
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

impl Codes {
    /// What a login keeps for its codes, read; None for what is not one
    pub fn read(kept: &str) -> Option<Codes> {
        let kept = kept.trim();
        let of = |s: &str| base32(s).map(|secret| Codes { secret: secret.into(), hash: Hash::Sha1, digits: 6, period: 30, steam: false });
        let lower = kept.to_ascii_lowercase();
        if lower.starts_with("steam://") {
            return of(&kept[8..]).map(|c| Codes { digits: 5, steam: true, ..c });
        }
        if !lower.starts_with("otpauth://") {
            return of(kept);
        }
        // a counter's codes (hotp) are used up one by one: not made here
        let query = kept[10..].split('#').next()?.split_once('?').filter(|(path, _)| path.to_ascii_lowercase().starts_with("totp"))?.1;
        let (mut c, mut rest) = (None, Vec::new());
        for (k, v) in query.split('&').filter_map(|p| p.split_once('=')) {
            let v = plain(v)?;
            if k.eq_ignore_ascii_case("secret") { c = of(&v) } else { rest.push((k.to_ascii_lowercase(), v)) }
        }
        let mut c = c?;
        for (k, v) in rest {
            match k.as_str() {
                "digits" => c.digits = v.parse().ok().filter(|d| (5..=10).contains(d))?,
                "period" => c.period = v.parse().ok().filter(|p| (1..=3600).contains(p))?,
                "algorithm" => {
                    c.hash = match v.to_ascii_uppercase().replace('-', "").as_str() {
                        "SHA1" => Hash::Sha1,
                        "SHA256" => Hash::Sha256,
                        "SHA512" => Hash::Sha512,
                        _ => return None,
                    }
                }
                _ => {}
            }
        }
        Some(c)
    }

    /// The code at a time, in seconds since 1970
    pub fn at(&self, secs: u64) -> String {
        let step = (secs / self.period).to_be_bytes();
        let mac = |h: Hash| -> Vec<u8> {
            macro_rules! with {
                ($d:ty) => {{
                    // an HMAC takes a key of any length
                    let Ok(mut m) = <Hmac<$d> as KeyInit>::new_from_slice(&self.secret) else { return vec![0; 64] };
                    m.update(&step);
                    m.finalize().into_bytes().to_vec()
                }};
            }
            match h {
                Hash::Sha1 => with!(sha1::Sha1),
                Hash::Sha256 => with!(sha2::Sha256),
                Hash::Sha512 => with!(sha2::Sha512),
            }
        };
        let h = mac(self.hash);
        let o = usize::from(h[h.len() - 1] & 15);
        let mut n = u64::from(u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]) & 0x7fff_ffff);
        if self.steam {
            const LETTERS: &[u8] = b"23456789BCDFGHJKMNPQRTVWXY";
            return (0..self.digits)
                .map(|_| {
                    let c = LETTERS[(n % LETTERS.len() as u64) as usize];
                    n /= LETTERS.len() as u64;
                    char::from(c)
                })
                .collect();
        }
        format!("{:0w$}", n % 10u64.pow(self.digits), w = self.digits as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_sets_up_codes_and_nothing_else() {
        let of = |s: &str| SetUp::of(s).map(|s| (s.site, s.account));
        let asks = "secret=GEZDGNBV";
        for (words, site, account) in [
            (format!("otpauth://totp/Shop:ana%40shop.example?{asks}&issuer=Shop"), "Shop", "ana@shop.example"),
            (format!("OTPAUTH://TOTP/ana?{asks}"), "", "ana"),
            (format!("otpauth://totp/Old:%20ana?{asks}&issuer=New+Bank"), "New Bank", "ana"),
            (format!("otpauth://totp/a%E2%80%AEb:c%E2%80%8Bd?{asks}"), "ab", "cd"),
        ] {
            assert_eq!(of(&words), Some((site.into(), account.into())), "{words}");
        }
        assert_eq!(of(&format!("otpauth://totp/{}?{asks}", "x".repeat(500))).unwrap().1.len(), 80);
        for words in ["https://shop.example/?secret=GEZDGNBV", "GEZDGNBVGY3TQOJQ", "steam://GEZDGNBV", "otpauth://hotp/x?secret=GEZDGNBV&counter=1", "otpauth://totp/x", "otpauth://totp/x?secret=1", "", "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"] {
            assert!(of(words).is_none(), "{words}");
        }
        assert!(of(&format!("otpauth://totp/a\nb?{asks}")).is_none() && of(&format!("otpauth://totp/{}?{asks}", "x".repeat(2000))).is_none());
        assert!(SetUp::seen(64, 64, "").is_none() && SetUp::seen(u64::MAX, 2, "AAAA").is_none() && SetUp::seen(64, 64, "%%").is_none());
    }

    fn b32(b: &[u8]) -> String {
        let bits: String = b.iter().map(|x| format!("{x:08b}")).collect();
        bits.as_bytes()
            .chunks(5)
            .map(|c| {
                let v = u8::from_str_radix(&format!("{:0<5}", std::str::from_utf8(c).unwrap()), 2).unwrap();
                char::from(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[usize::from(v)])
            })
            .collect()
    }

    // RFC 6238, Appendix B
    #[test]
    fn the_standards_own_codes() {
        let ten = b"1234567890";
        let key = |n: usize| b32(&ten.iter().cycle().take(n).copied().collect::<Vec<_>>());
        for (t, one, two, five) in [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ] {
            for (name, n, want) in [("SHA1", 20, one), ("SHA256", 32, two), ("SHA-512", 64, five)] {
                let c = Codes::read(&format!("otpauth://totp/Shop:ana?secret={}&digits=8&algorithm={name}&issuer=Shop", key(n))).unwrap();
                assert_eq!(c.at(t), want, "{name} at {t}");
            }
        }
        assert_eq!(Codes::read(&key(20)).unwrap().at(59), "287082", "a bare secret: six digits, thirty seconds");
        let spaced = key(20).to_lowercase().as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).to_string()).collect::<Vec<_>>().join(" ");
        assert_eq!(Codes::read(&spaced).unwrap().at(59), "287082", "as pasted");
        assert_eq!(Codes::read(&format!("otpauth://totp/x?period=60&secret={}%3D", key(20))).unwrap().at(119), Codes::read(&key(20)).unwrap().at(59));
    }

    #[test]
    fn steams_are_five_letters_of_its_own() {
        let c = Codes::read("steam://GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap().at(59);
        assert!(c.len() == 5 && c.bytes().all(|b| b"23456789BCDFGHJKMNPQRTVWXY".contains(&b)), "{c}");
    }

    #[test]
    fn what_is_not_a_codes_secret_gives_none() {
        for s in ["", " ", "not base32!", "1", "https://a.example", "otpauth://totp/x", "otpauth://hotp/x?secret=GEZDGNBV&counter=1", "otpauth://totp/x?secret=GEZDGNBV&digits=0",
            "otpauth://totp/x?secret=GEZDGNBV&digits=99", "otpauth://totp/x?secret=GEZDGNBV&period=0", "otpauth://totp/x?secret=GEZDGNBV&algorithm=MD5", "otpauth://totp/x?secret=%zz", "otpauth://totp/x?secret=%é", "steam://"] {
            assert!(Codes::read(s).is_none(), "{s}");
        }
    }
}
