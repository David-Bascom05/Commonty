//! A member's own domain for a site (docs/design/sites.md, A member's own
//! domain), as the controller, the boxes and the member's devices all read
//! it: which names one is, the DNS record that proves whose it is, and the
//! controller's signed word that lets a box serve it.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// `_commonty.www.` before it still fits a DNS name's 253
const MOST: usize = 239;

/// `example.com` and `www.example.com` are one domain, of one member, for one
/// site: whoever has the one may say what the other shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Domain {
    /// without `www.`
    pub base: String,
    /// typed with `www.`: that name is the site's, the bare one leads to it
    pub www: bool,
}

impl Domain {
    pub fn read(typed: &str) -> Result<Domain, &'static str> {
        let name = typed.trim().to_ascii_lowercase();
        let name = name.strip_suffix('.').unwrap_or(&name);
        let (www, base) = name.strip_prefix("www.").map_or((false, name), |b| (true, b));
        let label = |l: &str| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        // the last one all digits is an address, not a name
        let last = base.rsplit('.').next().unwrap_or("");
        if base.len() > MOST || !base.contains('.') || base.starts_with("www.") || !base.split('.').all(label) || last.bytes().all(|b| b.is_ascii_digit()) {
            return Err("a domain is a name like example.com or www.example.com");
        }
        Ok(Domain { base: base.into(), www })
    }

    /// The name the site is at.
    pub fn main(&self) -> String {
        if self.www { format!("www.{}", self.base) } else { self.base.clone() }
    }

    /// The other of the two, which leads to it.
    pub fn other(&self) -> String {
        if self.www { self.base.clone() } else { format!("www.{}", self.base) }
    }
}

/// Whether `name` is `domain` or a name in it.
pub fn within(name: &str, domain: &str) -> bool {
    name == domain || name.strip_suffix(domain).is_some_and(|n| n.ends_with('.'))
}

/// Where the record that proves whose a domain is stands.
pub fn proof_at(base: &str) -> String {
    format!("_commonty.{base}")
}

/// What it says for one account. Anyone can work it out; only who has the
/// domain can put it there.
pub fn proof(account: &str, base: &str) -> String {
    let h = Sha256::digest(format!("commonty-domain-proof-v1\0{account}\0{base}"));
    format!("commonty={}", hex::encode(&h[..16]))
}

/// The controller's word that `name` is this member's and shows this site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub name: String,
    /// The member's name in storage, in hex: whose space it may lie in.
    pub owner: String,
    /// `name--member`
    pub site: String,
    /// Higher in each later word: of two on one name the higher holds, so an
    /// old one says nothing once a domain has changed hands.
    pub number: u64,
    /// The name its visitors are sent on to.
    pub to: Option<String>,
}

/// A word as it lies on a box.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub word: String,
    pub signature: String,
}

const KIND: &[u8] = b"commonty-site-domain-v1\0";

impl Word {
    pub fn sign(&self, key: &SigningKey) -> Signed {
        // strings and a number always serialise
        let word = serde_json::to_string(self).unwrap_or_default();
        let signature = hex::encode(key.sign(&[KIND, word.as_bytes()].concat()).to_bytes());
        Signed { word, signature }
    }
}

impl Signed {
    /// What it says, if the controller signed it.
    pub fn open(&self, controller: &[u8; 32]) -> Option<Word> {
        let mut signature = [0; 64];
        hex::decode_to_slice(&self.signature, &mut signature).ok()?;
        let key = VerifyingKey::from_bytes(controller).ok()?;
        key.verify_strict(&[KIND, self.word.as_bytes()].concat(), &Signature::from_bytes(&signature)).ok()?;
        serde_json::from_str(&self.word).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_is_one_name_with_and_without_www() {
        for (typed, base, main, other) in [
            ("example.com", "example.com", "example.com", "www.example.com"),
            (" WWW.Example.com. ", "example.com", "www.example.com", "example.com"),
            ("blog.example.co.uk", "blog.example.co.uk", "blog.example.co.uk", "www.blog.example.co.uk"),
            ("xn--bcher-kva.example", "xn--bcher-kva.example", "xn--bcher-kva.example", "www.xn--bcher-kva.example"),
        ] {
            let d = Domain::read(typed).unwrap();
            assert_eq!((d.base.as_str(), d.main(), d.other()), (base, main.to_string(), other.to_string()));
        }
        let long = format!("{}.com", ["a"; 130].join("."));
        for no in ["", "example", "www.com", "www.www.example.com", "10.0.0.1", "[::1]", "a..com", "-a.com", "a-.com", "a_b.com", "bücher.de",
            "*.example.com", "example.com/a", "example.com:80", "https://example.com", "exa mple.com", &long] {
            assert!(Domain::read(no).is_err(), "{no}");
        }
        assert!(within("a.example.com", "example.com") && within("example.com", "example.com"));
        assert!(!within("badexample.com", "example.com"));
    }

    #[test]
    fn a_proof_is_of_one_account_and_one_domain() {
        let one = proof("aa", "example.com");
        assert_eq!(one, proof("aa", "example.com"));
        assert!(one != proof("ab", "example.com") && one != proof("aa", "example.org"));
    }

    #[test]
    fn only_the_controllers_own_word_opens() {
        let (key, other) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let word = Word { name: "example.com".into(), owner: "aa".into(), site: "shop--ada".into(), number: 7, to: None };
        let signed = word.sign(&key);
        assert_eq!(signed.open(&key.verifying_key().to_bytes()), Some(word.clone()));
        assert_eq!(signed.open(&other.verifying_key().to_bytes()), None);
        let forged = Signed { word: signed.word.replace("shop--ada", "shop--eve"), ..signed.clone() };
        assert_eq!(forged.open(&key.verifying_key().to_bytes()), None);
        // nor the same bytes signed as something else
        let bare = Signed { signature: hex::encode(key.sign(signed.word.as_bytes()).to_bytes()), ..signed };
        assert_eq!(bare.open(&key.verifying_key().to_bytes()), None);
    }
}
