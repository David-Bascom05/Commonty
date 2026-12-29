//! Signing in with a passkey kept in a login (docs/design/extension.md): the
//! browser's own record says which site asks, and the key never leaves the
//! app. The answer is what WebAuthn wants of an authenticator

use crate::fit::Site;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use base64::Engine;
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// What a site asks for, as its page passed it on; `site` is the browser's word
pub struct Asked<'a> {
    pub site: &'a Site,
    /// the name the passkey is for (`rpId`), which the page says and
    /// [`may_ask`] holds against the site
    pub rp: &'a str,
    /// as it goes into the signed part: base64url without padding
    pub challenge: &'a str,
    /// the passkeys the site takes; none named: any of its own
    pub allow: &'a [Vec<u8>],
}

/// Whether `site` may ask for passkeys of `rp`, or have one made for it: its
/// own name or one it is under, over https, as browsers have it. Not one under
/// which others get names too (`github.io`, endings.rs). This computer's own
/// `localhost` as well
pub fn may_ask(site: &Site, rp: &str) -> bool {
    if site.host == "localhost" {
        return rp == "localhost";
    }
    // a number is not under another number
    let numbers = site.host.rsplit('.').next().is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()));
    let under = || site.host.strip_suffix(rp).is_some_and(|r| r.ends_with('.')) && crate::endings::site_of(rp).is_some();
    site.https && !numbers && rp.contains('.') && (site.host == rp || under())
}

/// A passkey's id in bytes. The Bitwarden apps write their own as a UUID and
/// others' behind `b64.`; an import may have it bare
pub fn id_bytes(id: &str) -> Option<Vec<u8>> {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    if id.len() == 36 && hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return (0..16).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
    }
    B64URL.decode(id.strip_prefix("b64.").unwrap_or(id).trim_end_matches('=')).ok().filter(|b| !b.is_empty())
}

fn passkeys(r: &Value) -> impl Iterator<Item = &Value> {
    let live = r["type"] == 1 && r["deletedDate"].is_null();
    r["login"]["fido2Credentials"].as_array().into_iter().flatten().filter(move |_| live)
}

// whether a passkey answers what is asked: of the name, and one the site
// takes, or, with none named, one that can be found without its id
fn answers(k: &Value, a: &Asked) -> bool {
    if k["rpId"] != a.rp || !may_ask(a.site, a.rp) {
        return false;
    }
    if a.allow.is_empty() {
        return k["discoverable"].as_str().map_or(k["discoverable"] == true, |d| d.eq_ignore_ascii_case("true"));
    }
    k["credentialId"].as_str().and_then(id_bytes).is_some_and(|id| a.allow.contains(&id))
}

/// Where a PIN given for one request counts (rush.rs): on that site, for that
/// request's own challenge, and for what the person was asked: to make one or
/// to sign in with one (`what`, the question's own name). Another request asks
/// for it again, one with the same challenge too
pub fn once(what: &str, host: &str, challenge: &str) -> String {
    format!("{what} {host} {challenge}")
}

/// The ids a request names, in bytes; what is no id is none of ours
pub fn ids(allow: &Value) -> Vec<Vec<u8>> {
    let named = allow.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut ids: Vec<_> = named.iter().filter_map(|v| B64URL.decode(v.as_str()?).ok()).filter(|b| !b.is_empty()).collect();
    // named, and none of them readable: not the same as none named
    if ids.is_empty() && !named.is_empty() {
        ids.push(vec![0]);
    }
    ids
}

/// The login with its passkey's new counter, to be kept before the answer
pub fn counted(r: &Value, id: &str, counter: u32) -> Value {
    let mut r = r.clone();
    if let Some(k) = r["login"]["fido2Credentials"].as_array_mut().into_iter().flatten().find(|k| k["credentialId"] == id) {
        k["counter"] = counter.to_string().into();
    }
    r
}

/// The passkeys that answer, without a secret, by name
pub fn list<'a>(items: impl Iterator<Item = &'a Value>, a: &Asked) -> Vec<Value> {
    let mut out: Vec<Value> = items
        .flat_map(|r| {
            passkeys(r).filter(|k| answers(k, a)).map(|k| {
                let own = k["userName"].as_str().filter(|u| !u.is_empty()).or(r["login"]["username"].as_str()).unwrap_or_default();
                json!({ "id": r["id"], "passkey": k["credentialId"], "name": r["name"].as_str().unwrap_or_default(), "user": own, "asks": crate::fit::asks(r) })
            })
        })
        .collect();
    out.sort_by_key(|v| v["name"].as_str().unwrap_or_default().to_lowercase());
    out
}

const PRESENT: u8 = 0x01;
const VERIFIED: u8 = 0x04;
// a passkey that may be, and is, on more than one device
const SYNCED: u8 = 0x08 | 0x10;

/// Signs in with passkey `id` of login `r`. `verified`: the person has given
/// the PIN for this one time; it is said to the site only then. The second
/// value is the new counter to keep first, for a passkey that counts
pub fn sign(r: &Value, id: &str, a: &Asked, verified: bool) -> Result<(Value, Option<u32>), String> {
    let k = passkeys(r).find(|k| k["credentialId"] == id && answers(k, a)).ok_or("this passkey is not for this site")?;
    if crate::fit::asks(r) && !verified {
        return Err("this login asks for the PIN".into());
    }
    if B64URL.decode(a.challenge).map_or(true, |c| c.len() < 16) {
        return Err("the site's request is not a whole one".into());
    }
    let unread = "this passkey's key cannot be read";
    if k["keyCurve"].as_str().is_some_and(|c| c != "P-256") {
        return Err("this kind of passkey is not known".into());
    }
    let der = zeroize::Zeroizing::new(B64URL.decode(k["keyValue"].as_str().unwrap_or_default().trim_end_matches('=')).map_err(|_| unread)?);
    let key = SigningKey::from_pkcs8_der(&der).map_err(|_| unread)?;
    let had: u32 = k["counter"].as_str().and_then(|c| c.parse().ok()).or(k["counter"].as_u64().and_then(|c| c.try_into().ok())).unwrap_or(0);
    // one kept on several devices stays at none; one that counted goes on
    let counter = if had == 0 { 0 } else { had.saturating_add(1) };
    let mut data = Sha256::digest(a.rp.as_bytes()).to_vec();
    data.push(PRESENT | SYNCED | if verified { VERIFIED } else { 0 });
    data.extend(counter.to_be_bytes());
    // the site as the browser knows it: what keeps a passkey from serving another
    let client = json!({ "type": "webauthn.get", "challenge": a.challenge, "origin": a.site.address(), "crossOrigin": false }).to_string();
    let signed = [data.as_slice(), Sha256::digest(client.as_bytes()).as_slice()].concat();
    let signature: Signature = key.sign(&signed);
    let raw = id_bytes(id).ok_or(unread)?;
    Ok((
        json!({ "id": B64URL.encode(raw), "client": B64URL.encode(client), "data": B64URL.encode(data), "signature": B64URL.encode(signature.to_der()),
                "user": k["userHandle"].as_str().map(|u| u.trim_end_matches('=')).filter(|u| !u.is_empty()) }),
        (had != 0).then_some(counter),
    ))
}

/// A site that wants a passkey made: `site` is the browser's word, the rest
/// the page's, and only written down
pub struct Wanted<'a> {
    pub site: &'a Site,
    pub rp: &'a str,
    pub challenge: &'a str,
    /// the person as the site knows them: its own bytes, base64url
    pub handle: &'a str,
    pub user: &'a str,
    pub display: &'a str,
    /// the passkeys the site has of this person already
    pub have: &'a [Vec<u8>],
}

/// Where a new passkey goes: the login of that person kept for this very
/// site, or none, for a new one. One that asks for the PIN is as good: the PIN
/// is asked then. An error where the site has one of ours already
pub fn place<'a>(items: impl Iterator<Item = &'a Value> + Clone, w: &Wanted) -> Result<Option<&'a Value>, String> {
    if !may_ask(w.site, w.rp) {
        return Err("this site may not have a passkey made for that name".into());
    }
    if !w.have.is_empty() && items.clone().flat_map(passkeys).any(|k| k["rpId"] == w.rp && k["credentialId"].as_str().and_then(id_bytes).is_some_and(|id| w.have.contains(&id))) {
        return Err("there is a passkey for this site already".into());
    }
    let user = w.user.trim();
    let mut fits: Vec<&Value> = items
        .filter(|r| crate::fit::item(r, w.site) == Some(crate::fit::Fit::Here))
        .filter(|r| !user.is_empty() && r["login"]["username"].as_str().is_some_and(|u| u.trim().eq_ignore_ascii_case(user)))
        .collect();
    fits.sort_by_key(|r| (r["favorite"] != true, r["name"].as_str().unwrap_or_default().to_lowercase()));
    Ok(fits.first().copied())
}

// a string of bytes as CBOR writes it
fn cbor_bytes(b: &[u8]) -> Vec<u8> {
    let n = b.len() as u16;
    let mut v = if n < 24 { vec![0x40 | n as u8] } else if n < 256 { vec![0x58, n as u8] } else { vec![0x59, (n >> 8) as u8, n as u8] };
    v.extend(b);
    v
}

/// Makes a passkey: `into`, a login or a new one, with the passkey in it, to
/// be saved first, and the answer for the site, which has no secret.
/// `verified` as in [`sign`]
pub fn make(into: Value, w: &Wanted, verified: bool, now: &str) -> Result<(Value, Value), String> {
    if !may_ask(w.site, w.rp) || into["type"] != 1 {
        return Err("this site may not have a passkey made for that name".into());
    }
    if B64URL.decode(w.challenge).map_or(true, |c| c.len() < 16) || B64URL.decode(w.handle).map_or(true, |h| h.is_empty() || h.len() > 64) {
        return Err("the site's request is not a whole one".into());
    }
    let key = loop {
        let seed = zeroize::Zeroizing::new(crate::crypto::random::<32>());
        if let Ok(k) = SigningKey::from_slice(seed.as_slice()) {
            break k;
        }
    };
    let failed = "the passkey could not be made";
    let der = key.to_pkcs8_der().map_err(|_| failed)?;
    let public = p256::PublicKey::from(key.verifying_key());
    let spki = public.to_public_key_der().map_err(|_| failed)?;
    // of a P-256 key it ends with the point: 4, x, y
    let point = &spki.as_bytes()[spki.as_bytes().len() - 64..];
    let mut raw = crate::crypto::random::<16>();
    raw[6] = raw[6] & 0x0f | 0x40;
    raw[8] = raw[8] & 0x3f | 0x80;
    let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let id = format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]);

    let mut r = into;
    // as the Bitwarden apps write one
    let kept = json!({
        "credentialId": id, "keyType": "public-key", "keyAlgorithm": "ECDSA", "keyCurve": "P-256", "keyValue": B64URL.encode(der.as_bytes()),
        "rpId": w.rp, "rpName": w.rp, "userHandle": w.handle, "userName": w.user, "userDisplayName": w.display, "counter": "0", "discoverable": "true", "creationDate": now });
    match r["login"]["fido2Credentials"].as_array_mut() {
        Some(all) => all.push(kept),
        None => r["login"]["fido2Credentials"] = json!([kept]),
    }

    const HOLDS_KEY: u8 = 0x40;
    let mut data = Sha256::digest(w.rp.as_bytes()).to_vec();
    data.push(PRESENT | SYNCED | HOLDS_KEY | if verified { VERIFIED } else { 0 });
    data.extend([0u8; 4]); // it does not count
    data.extend([0u8; 16]); // no make of authenticator is named
    data.extend((raw.len() as u16).to_be_bytes());
    data.extend(raw);
    // the public key as COSE: EC2, ES256, P-256, x, y
    data.extend([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]);
    data.extend(&point[..32]);
    data.extend([0x22, 0x58, 0x20]);
    data.extend(&point[32..]);
    let client = json!({ "type": "webauthn.create", "challenge": w.challenge, "origin": w.site.address(), "crossOrigin": false }).to_string();
    // {"fmt": "none", "attStmt": {}, "authData": data}
    let mut object = vec![0xa3, 0x63];
    object.extend(b"fmt");
    object.push(0x64);
    object.extend(b"none");
    object.push(0x67);
    object.extend(b"attStmt");
    object.extend([0xa0, 0x68]);
    object.extend(b"authData");
    object.extend(cbor_bytes(&data));
    let answer = json!({ "id": B64URL.encode(raw), "client": B64URL.encode(client), "object": B64URL.encode(object), "data": B64URL.encode(&data), "public": B64URL.encode(spki.as_bytes()) });
    Ok((r, answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Verifier;
    use p256::ecdsa::VerifyingKey;

    const CHALLENGE: &str = "bWFkZS11cC1jaGFsbGVuZ2UtMTIz";
    const ID: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";

    // a key made up here, never used anywhere
    fn key() -> SigningKey {
        SigningKey::from_slice(&[7u8; 32]).unwrap()
    }

    fn login(rp: &str, counter: &str) -> Value {
        json!({ "id": "i1", "type": 1, "name": "Library", "deletedDate": null, "reprompt": 0, "login": { "username": "ana", "fido2Credentials": [{
            "credentialId": ID, "keyType": "public-key", "keyAlgorithm": "ECDSA", "keyCurve": "P-256", "keyValue": B64URL.encode(key().to_pkcs8_der().unwrap().as_bytes()),
            "rpId": rp, "userHandle": "dXNlcg", "userName": "ana@library.test", "counter": counter, "discoverable": "true" }] } })
    }

    fn site(s: &str) -> Site {
        Site::origin(s).unwrap()
    }

    #[test]
    fn a_passkey_signs_for_its_site() {
        let s = site("https://www.library.test");
        let a = Asked { site: &s, rp: "library.test", challenge: CHALLENGE, allow: &[] };
        let r = login("library.test", "0");
        let l = list([&r].into_iter(), &a);
        assert_eq!(l, [json!({ "id": "i1", "passkey": ID, "name": "Library", "user": "ana@library.test", "asks": false })]);
        assert!(!l[0].to_string().contains("keyValue"));
        let (v, counter) = sign(&r, ID, &a, false).unwrap();
        assert_eq!(counter, None, "one on several devices does not count");
        let get = |k: &str| B64URL.decode(v[k].as_str().unwrap()).unwrap();
        let (client, data) = (get("client"), get("data"));
        assert_eq!(serde_json::from_slice::<Value>(&client).unwrap(), json!({ "type": "webauthn.get", "challenge": CHALLENGE, "origin": "https://www.library.test", "crossOrigin": false }));
        assert_eq!((&data[..32], data[32], &data[33..]), (Sha256::digest(b"library.test").as_slice(), 0x19, [0u8; 4].as_slice()));
        // as the site checks it
        let signed = [data.as_slice(), Sha256::digest(&client).as_slice()].concat();
        VerifyingKey::from(&key()).verify(&signed, &Signature::from_der(&get("signature")).unwrap()).unwrap();
        assert_eq!((get("id"), v["user"].as_str()), (id_bytes(ID).unwrap(), Some("dXNlcg")));
        assert!(!v.to_string().contains(r["login"]["fido2Credentials"][0]["keyValue"].as_str().unwrap()), "the key stays here");
        // one that counts goes on, and says a person's PIN only after it
        let (v, counter) = sign(&login("library.test", "41"), ID, &a, true).unwrap();
        let data = B64URL.decode(v["data"].as_str().unwrap()).unwrap();
        assert_eq!((counter, data[32], &data[33..]), (Some(42), 0x1d, [0, 0, 0, 42].as_slice()));
    }

    #[test]
    fn a_passkey_answers_no_other_site() {
        let r = login("library.test", "0");
        for (from, rp) in [
            ("https://evil.test", "library.test"), ("https://evillibrary.test", "library.test"), ("https://library.test.evil.test", "library.test"),
            ("http://library.test", "library.test"), ("https://library.test", "test"), ("https://library.test", "www.library.test"),
            ("https://library.test", ""), ("https://library.test", ".library.test"), ("https://10.0.0.1", "0.0.1"), ("https://library.github.io", "github.io"),
        ] {
            let s = site(from);
            let a = Asked { site: &s, rp, challenge: CHALLENGE, allow: &[] };
            assert!(!may_ask(&s, rp), "{from} for {rp}");
            assert!(list([&r].into_iter(), &a).is_empty() && sign(&r, ID, &a, true).is_err(), "{from} for {rp}");
        }
        let home = site("http://localhost:3000");
        assert!(may_ask(&home, "localhost") && !may_ask(&home, "library.test"));
    }

    #[test]
    fn only_what_is_asked_for() {
        let s = site("https://library.test");
        let (other, own) = (vec![vec![1u8; 16]], vec![id_bytes(ID).unwrap()]);
        let ask = |allow| Asked { site: &s, rp: "library.test", challenge: CHALLENGE, allow };
        let r = login("library.test", "0");
        assert!(list([&r].into_iter(), &ask(&other)).is_empty());
        assert_eq!(list([&r].into_iter(), &ask(&own)).len(), 1);
        // one that needs its id is not offered to a site that named none
        let mut hidden = r.clone();
        hidden["login"]["fido2Credentials"][0]["discoverable"] = "false".into();
        assert!(list([&hidden].into_iter(), &ask(&[])).is_empty());
        assert_eq!(list([&hidden].into_iter(), &ask(&own)).len(), 1);
        // in the Trash, asking for the PIN, a broken request, a broken key
        let mut gone = r.clone();
        gone["deletedDate"] = "2026-01-01T00:00:00Z".into();
        assert!(sign(&gone, ID, &ask(&[]), true).is_err());
        let mut pin = r.clone();
        pin["reprompt"] = 1.into();
        assert!(sign(&pin, ID, &ask(&[]), false).is_err() && sign(&pin, ID, &ask(&[]), true).is_ok());
        for challenge in ["", "c2hvcnQ", "not base64!\"}"] {
            assert!(sign(&r, ID, &Asked { site: &s, rp: "library.test", challenge, allow: &[] }, false).is_err());
        }
        let mut broken = r.clone();
        broken["login"]["fido2Credentials"][0]["keyValue"] = "AAAA".into();
        assert!(sign(&broken, ID, &ask(&[]), false).is_err());
    }

    fn wanted<'a>(site: &'a Site, rp: &'a str, have: &'a [Vec<u8>]) -> Wanted<'a> {
        Wanted { site, rp, challenge: CHALLENGE, handle: "dXNlcg", user: "ana", display: "Ana", have }
    }

    #[test]
    fn one_made_here_signs_in() {
        let s = site("https://library.test");
        let w = wanted(&s, "library.test", &[]);
        for verified in [false, true] {
            let (r, v) = make(login("other.test", "0"), &w, verified, "2026-12-26T00:00:00.000Z").unwrap();
            let all = r["login"]["fido2Credentials"].as_array().unwrap();
            assert_eq!((all.len(), all[0]["rpId"].as_str(), all[1]["rpId"].as_str(), all[1]["userHandle"].as_str()), (2, Some("other.test"), Some("library.test"), Some("dXNlcg")), "one that is there stays");
            assert!(!v.to_string().contains(all[1]["keyValue"].as_str().unwrap()), "the key stays here");
            let get = |k: &str| B64URL.decode(v[k].as_str().unwrap()).unwrap();
            let (data, object) = (get("data"), get("object"));
            assert_eq!((&data[..32], data[32], data.len()), (Sha256::digest(b"library.test").as_slice(), if verified { 0x5d } else { 0x59 }, 37 + 16 + 2 + 16 + 77));
            assert_eq!(&data[55..71], get("id"));
            assert!(object.ends_with(&data) && object.starts_with(b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58\x94"));
            assert_eq!(serde_json::from_slice::<Value>(&get("client")).unwrap(), json!({ "type": "webauthn.create", "challenge": CHALLENGE, "origin": "https://library.test", "crossOrigin": false }));
            // the site's half checks what the kept half signs
            let a = Asked { site: &s, rp: "library.test", challenge: CHALLENGE, allow: &[get("id")] };
            let (said, _) = sign(&r, all[1]["credentialId"].as_str().unwrap(), &a, false).unwrap();
            let part = |k: &str| B64URL.decode(said[k].as_str().unwrap()).unwrap();
            let signed = [part("data"), Sha256::digest(part("client")).to_vec()].concat();
            let point = [&[4u8], &data[81..113], &data[116..148]].concat();
            VerifyingKey::from_sec1_bytes(&point).unwrap().verify(&signed, &Signature::from_der(&part("signature")).unwrap()).unwrap();
            assert!(get("public").ends_with(&point));
        }
    }

    #[test]
    fn one_is_made_for_the_site_or_a_name_it_is_under() {
        let r = login("library.test", "0");
        for (from, rp) in [("https://evil.test", "library.test"), ("https://evillibrary.test", "library.test"), ("http://library.test", "library.test"), ("https://library.test", "www.library.test"),
            ("https://ana.github.io", "github.io"), ("https://shop.co.uk", "co.uk"), ("https://a.b.ck", "b.ck"), ("https://a.test", "test"), ("https://10.0.0.1", "10.0.0.1"), ("https://library.test", "")] {
            let s = site(from);
            assert!(place([&r].into_iter(), &wanted(&s, rp, &[])).is_err() && make(r.clone(), &wanted(&s, rp, &[]), true, "").is_err(), "{from} for {rp}");
        }
        // for the name above: every page of the site may ask for it then, and no other
        let s = site("https://www.library.test");
        let (made, answer) = make(r.clone(), &wanted(&s, "library.test", &[]), false, "").unwrap();
        assert_eq!(made["login"]["fido2Credentials"][1]["rpId"], "library.test");
        let client: Value = serde_json::from_slice(&B64URL.decode(answer["client"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(client["origin"], "https://www.library.test", "the page that asked is said as it is");
        for (from, may) in [("https://library.test", true), ("https://login.library.test", true), ("https://evil.test", false)] {
            let s = site(from);
            let id = B64URL.decode(answer["id"].as_str().unwrap()).unwrap();
            assert_eq!(list([&made].into_iter(), &Asked { site: &s, rp: "library.test", challenge: CHALLENGE, allow: &[id] }).len(), may as usize, "{from}");
        }
        assert!(may_ask(&site("http://localhost:3000"), "localhost") && may_ask(&site("https://github.io"), "github.io"));
        // a broken request
        let s = site("https://library.test");
        for (challenge, handle) in [("c2hvcnQ", "dXNlcg"), (CHALLENGE, ""), (CHALLENGE, "***")] {
            assert!(make(r.clone(), &Wanted { challenge, handle, ..wanted(&s, "library.test", &[]) }, false, "").is_err());
        }
    }

    #[test]
    fn a_new_one_goes_to_that_persons_login() {
        let s = site("https://library.test");
        let mut r = login("library.test", "0");
        r["login"]["uris"] = json!([{ "uri": "https://library.test/login" }]);
        let mut other = r.clone();
        other["login"]["username"] = "ben".into();
        let of = |items: &[Value], have: &[Vec<u8>]| place(items.iter(), &wanted(&s, "library.test", have)).map(|r| r.map(|r| r["login"]["username"].clone()));
        assert_eq!(of(&[other.clone(), r.clone()], &[]).unwrap(), Some("ana".into()));
        assert_eq!(of(&[other.clone()], &[]).unwrap(), None, "nobody else's");
        let mut gone = r.clone();
        gone["deletedDate"] = "2026-01-01T00:00:00Z".into();
        let mut far = r.clone();
        far["login"]["uris"] = json!([{ "uri": "https://www.other.test" }]);
        assert_eq!(of(&[gone, far], &[]).unwrap(), None);
        assert!(of(&[r], &[id_bytes(ID).unwrap()]).is_err(), "it has one of ours");
    }

    #[test]
    fn a_pin_is_for_one_request() {
        let (mut rush, t) = (crate::rush::Rush::default(), std::time::Instant::now());
        let at = |c| once("passkey", "library.test", c);
        rush.given(t, "i1", &at(CHALLENGE));
        // not another request's, nor another site's, nor a form's, nor to make one
        for (host, what) in [(at("b3RoZXItY2hhbGxlbmdlLTEyMw"), "passkey"), ("library.test".into(), "fill"), (once("passkey", "evil.test", CHALLENGE), "passkey"), (once("newPasskey", "library.test", CHALLENGE), "makePasskey")] {
            rush.given(t, "i1", &at(CHALLENGE));
            assert!(!rush.take(t, "i1", &host, what), "{host}");
        }
        rush.given(t, "i1", &at(CHALLENGE));
        assert!(rush.take(t, "i1", &at(CHALLENGE), "passkey"));
        assert!(!rush.take(t, "i1", &at(CHALLENGE), "passkey"), "once");
    }

    #[test]
    fn ids_named_but_unreadable_are_not_none() {
        assert!(ids(&json!(null)).is_empty() && ids(&json!([])).is_empty());
        assert_eq!(ids(&json!(["***"])), [vec![0]]);
        assert_eq!(ids(&json!(["AQID", "***"])), [vec![1, 2, 3]]);
        assert_eq!(counted(&login("library.test", "41"), ID, 42)["login"]["fido2Credentials"][0]["counter"], "42");
    }

    #[test]
    fn an_id_in_every_way_it_is_written() {
        let raw = id_bytes(ID).unwrap();
        assert_eq!((raw.len(), raw[0]), (16, 0x0f));
        let b = B64URL.encode(&raw);
        assert_eq!((id_bytes(&b), id_bytes(&format!("b64.{b}")), id_bytes("")), (Some(raw.clone()), Some(raw), None));
    }
}
