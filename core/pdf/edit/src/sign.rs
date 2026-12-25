//! Signing with a key of our own, and what a file's signatures still say
//! (12.8; RFC 5652, RFC 5280). A signature shows whether the bytes under it
//! changed. Who made it is not found out: nobody vouches for our key, and
//! nobody is asked about another's.
use crate::append::{append, check, may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::der::{all, tlv, Reader, Value, BITS, INT, OCTETS, OID, SEQ, SET};
use crate::marks::{annotations, key, name, said, text, Out};
use crate::Refused;
use commonty_pdf::{Cancel, Dict, Document, Object, PdfString};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use ring::signature as rs;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

/// One signature of a file
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    /// what the signer's certificate calls them: not checked with anyone
    pub name: String,
    /// the day the signer's own clock said: "2026-03-01"
    pub day: Option<String>,
    pub state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// it is over the whole file, and nothing of it changed
    Whole,
    /// what it is over is unchanged, and something was added to the file after it
    Added,
    /// what it is over changed, or it is damaged
    Broken,
    /// made in a way that is not read here
    Unknown,
}

/// The most signatures read of a file: each is over all of it
const MOST_SIGNED: usize = 20;
/// The longest name one may sign with, in letters
const MOST_NAME: usize = 100;
// room for the signature in the file, in bytes; a name of 100 letters is up to 400, twice
const ROOM: usize = 4096;
const WIDEST: i64 = 9_999_999_999;

// object identifiers, as DER has them
const SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];
const DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
const CONTENT_TYPE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x03];
const MESSAGE_DIGEST: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04];
const SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
const SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];
const EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const RSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];

// ---- making one

fn oid(o: &[u8]) -> Vec<u8> {
    tlv(OID, o)
}

// a certificate that says the name and the key, signed by that key itself
fn certificate(key: &SigningKey, who: &str) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let public = key.verifying_key().to_encoded_point(false);
    let bits = |b: &[u8]| tlv(BITS, &[&[0], b].concat());
    // the same for the same key and name; above 0, as it must be
    let mut serial = Sha256::digest([public.as_bytes(), who.as_bytes()].concat())[..16].to_vec();
    serial[0] = serial[0] & 0x7f | 0x40;
    let serial = tlv(INT, &serial);
    let whom = all(SEQ, &[all(SET, &[all(SEQ, &[oid(COMMON_NAME), tlv(0x0c, who.as_bytes())])])]);
    let by = all(SEQ, &[oid(ECDSA_SHA256)]);
    // no end is known (RFC 5280, 4.1.2.5)
    let valid = all(SEQ, &[tlv(0x17, b"200101000000Z"), tlv(0x18, b"99991231235959Z")]);
    // for signing, and what one stands by: critical
    let usage = all(SEQ, &[oid(KEY_USAGE), tlv(1, &[0xff]), tlv(OCTETS, &tlv(BITS, &[6, 0xc0]))]);
    let body = all(SEQ, &[
        tlv(0xa0, &tlv(INT, &[2])), serial.clone(), by.clone(), whom.clone(), valid, whom.clone(),
        all(SEQ, &[all(SEQ, &[oid(EC), oid(P256)]), bits(public.as_bytes())]),
        tlv(0xa3, &all(SEQ, &[usage])),
    ]);
    let signed: Signature = key.sign(&body);
    (all(SEQ, &[body, by, bits(signed.to_der().as_bytes())]), whom, serial)
}

// the signature over bytes with this digest
fn message(key: &SigningKey, who: &str, digest: &[u8]) -> Vec<u8> {
    let (cert, whom, serial) = certificate(key, who);
    let sha = all(SEQ, &[oid(SHA256)]);
    let one = |id: &[u8], v: Vec<u8>| all(SEQ, &[oid(id), tlv(SET, &v)]);
    let said = [one(CONTENT_TYPE, oid(DATA)), one(MESSAGE_DIGEST, tlv(OCTETS, digest))].concat();
    let signed: Signature = key.sign(&tlv(SET, &said));
    let signer = all(SEQ, &[
        tlv(INT, &[1]), all(SEQ, &[whom, serial]), sha.clone(), tlv(0xa0, &said),
        all(SEQ, &[oid(ECDSA_SHA256)]), tlv(OCTETS, signed.to_der().as_bytes()),
    ]);
    let data = all(SEQ, &[tlv(INT, &[1]), tlv(SET, &sha), all(SEQ, &[oid(DATA)]), tlv(0xa0, &cert), tlv(SET, &signer)]);
    all(SEQ, &[oid(SIGNED_DATA), tlv(0xa0, &data)])
}

/// `doc` signed as `who` with a P-256 key, after its own bytes, read back.
/// `when`: seconds since 1970, by the signer's own clock. The signature is over the whole file and
/// is nowhere to be seen on a page
pub fn sign(doc: &Document, who: &str, when: u64, secret: &[u8; 32], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (who, when) = (who.trim(), stamp(when));
    if who.is_empty() || who.chars().count() > MOST_NAME || who.chars().any(char::is_control) {
        return Err(Refused::TooMuch);
    }
    let secret = SigningKey::from_slice(secret).map_err(|_| Refused::ReadBack("the key"))?;
    let (_, pages) = whole_tree(doc, cancel)?;
    let first = pages.first().ok_or(Refused::OtherFile)?;
    let mut clean = Clean::new(doc, cancel);
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };

    // a field without a size, on the first page
    let mut page = dict_of(doc, first.id)?;
    let mut list = annotations(doc, first);
    if list.is_empty() && !matches!(page.get(&key("Annots")).map(|a| doc.resolve(a)).as_deref(), None | Some(Object::Null | Object::Array(_))) {
        return Err(Refused::Damaged("an object to change was not read whole"));
    }
    if let Some(Object::Ref(r)) = page.get(&key("Annots")) {
        whole(clean.is(r.num))?;
    }
    let taken = signatures_in(doc).len() + 1;
    let field = Dict::from([
        (key("Type"), name("Annot")), (key("Subtype"), name("Widget")), (key("FT"), name("Sig")),
        (key("T"), said(&format!("Signature {taken} {when}"))), (key("Rect"), Object::Array(vec![Object::Int(0); 4])),
        // printed and locked
        (key("F"), Object::Int(4 | 128)), (key("P"), Object::Ref(first.id)),
    ]);
    let widget = out.add(Object::Dict(field.clone()))?;
    list.push(widget.clone());
    page.insert(key("Annots"), Object::Array(list));
    whole(clean.is(first.id.num))?;
    out.changed.insert(first.id.num, Object::Dict(page));

    // the form it is a field of, which may have to be made
    let root = doc.root().ok_or(Refused::OtherFile)?;
    let mut catalog = out.changed.get(&root.num).and_then(Object::as_dict).cloned().map_or_else(|| dict_of(doc, root), Ok)?;
    let held = catalog.get(&key("AcroForm")).cloned();
    let mut form = held.as_ref().and_then(|f| doc.resolve(f).as_dict().cloned()).unwrap_or_default();
    let mut fields = match form.get(&key("Fields")).map(|f| doc.resolve(f)).as_deref() {
        None | Some(Object::Null) => vec![],
        Some(Object::Array(a)) => a.clone(),
        Some(_) => return Err(Refused::Damaged("an object to change was not read whole")),
    };
    if let Some(Object::Ref(r)) = form.get(&key("Fields")) {
        whole(clean.is(r.num))?;
    }
    fields.push(widget.clone());
    form.insert(key("Fields"), Object::Array(fields));
    // there are signatures, and the file is only to be added to
    form.insert(key("SigFlags"), Object::Int(3));
    match held {
        Some(Object::Ref(r)) => {
            whole(clean.is(r.num))?;
            out.changed.insert(r.num, Object::Dict(form));
        }
        _ => {
            whole(clean.is(root.num))?;
            catalog.insert(key("AcroForm"), Object::Dict(form));
            out.changed.insert(root.num, Object::Dict(catalog));
        }
    }

    // the signature, first with room for what is known only when all is written
    let ranges = |r: [i64; 3]| Object::Array([0, r[0], r[1], r[2]].map(Object::Int).to_vec());
    let hex = |b: Vec<u8>| Object::String(PdfString { bytes: b, hex: true });
    let mut sig = Dict::from([
        (key("Type"), name("Sig")), (key("Filter"), name("Adobe.PPKLite")), (key("SubFilter"), name("adbe.pkcs7.detached")),
        (key("ByteRange"), ranges([WIDEST; 3])), (key("Contents"), hex(vec![0; ROOM])),
        (key("M"), said(&format!("D:{when}Z"))), (key("Name"), said(who)),
    ]);
    let value = out.add(Object::Dict(sig.clone()))?;
    let (num, at) = (value.as_ref().map_or(0, |r| r.num), widget.as_ref().map_or(0, |r| r.num));
    let mut field = field;
    field.insert(key("V"), value);
    out.changed.insert(at, Object::Dict(field));
    let mut file = append(doc, &out.changed);
    let lost = Refused::ReadBack("the signature's place");
    let find = |from: usize, what: &[u8]| file[from..].windows(what.len()).position(|w| w == what).map(|i| i + from);
    let begin = format!("\n{num} 0 obj\n<< /ByteRange ");
    // the last of them: a string before it may say the same
    let begin = file.windows(begin.len()).rposition(|w| w == begin.as_bytes()).map(|i| i + begin.len()).ok_or(lost.clone())?;
    let from = find(begin, b"/Contents <").ok_or(lost.clone())? + 10;
    let to = from + 2 * ROOM + 2;
    let old = format!("[0 {WIDEST} {WIDEST} {WIDEST}]");
    let real = [from, to, file.len() - to].map(|n| n as i64);
    let new = format!("{:<1$}", format!("[0 {} {} {}]", real[0], real[1], real[2]), old.len());
    if file.get(begin..begin + old.len()) != Some(old.as_bytes()) || new.len() != old.len() || file.get(to - 1) != Some(&b'>') {
        return Err(lost);
    }
    file[begin..begin + old.len()].copy_from_slice(new.as_bytes());
    cancel.check()?;
    let digest = Sha256::new().chain_update(&file[..from]).chain_update(&file[to..]).finalize();
    let mut made = message(&secret, who, &digest);
    if made.len() > ROOM {
        return Err(Refused::TooMuch);
    }
    made.resize(ROOM, 0);
    let spelt: String = made.iter().map(|b| format!("{b:02X}")).collect();
    file[from + 1..to - 1].copy_from_slice(spelt.as_bytes());
    sig.insert(key("ByteRange"), ranges(real));
    sig.insert(key("Contents"), hex(made));
    out.changed.insert(num, Object::Dict(sig));

    let new = Document::open(file, doc.limits().clone(), cancel)?;
    check(doc, &new, &out.changed)?;
    let same = whole_tree(&new, cancel).is_ok_and(|(_, p)| p.iter().map(|p| p.id).eq(pages.iter().map(|p| p.id)));
    if !same || !signatures(&new, cancel)?.iter().any(|s| s.state == State::Whole && s.name == who) {
        return Err(Refused::ReadBack("the signature"));
    }
    Ok(new)
}

// the time in UTC as a PDF writes it: "20260301120000" (Hinnant's days to a date)
fn stamp(secs: u64) -> String {
    // a clock past the year 9999 is wrong anyway
    let secs = secs.min(253_402_300_799);
    let (days, s) = (secs / 86_400 + 719_468, secs % 86_400);
    let (era, d) = (days / 146_097, days % 146_097);
    let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
    let of_year = d - (365 * y + y / 4 - y / 100);
    let m = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    format!("{:04}{month:02}{day:02}{:02}{:02}{:02}", era * 400 + y + u64::from(month <= 2), s / 3600, s / 60 % 60, s % 60)
}

fn whole(is: bool) -> Result<(), Refused> {
    if is { Ok(()) } else { Err(Refused::Damaged("an object to change was not read whole")) }
}

// ---- reading them

// the signature dictionaries of the form's fields, in their order
fn signatures_in(doc: &Document) -> Vec<Dict> {
    let mut out = vec![];
    let Some(form) = doc.root().and_then(|r| doc.get(r).ok()).and_then(|c| doc.dict_get(c.as_dict()?, "AcroForm")) else { return out };
    let kids = |d: &Dict, k: &str| doc.dict_get(d, k).and_then(|a| a.as_array().map(<[Object]>::to_vec)).unwrap_or_default();
    let mut next: Vec<Object> = form.as_dict().map(|f| kids(f, "Fields")).unwrap_or_default();
    next.reverse();
    let mut met = HashSet::new();
    while let Some(o) = next.pop() {
        // each once: a form can lead back to itself
        if o.as_ref().is_some_and(|r| !met.insert(r)) || met.len() > 100_000 {
            continue;
        }
        let o = doc.resolve(&o);
        let Some(d) = o.as_dict() else { continue };
        if let Some(v) = doc.dict_get(d, "V").and_then(|v| v.as_dict().cloned()).filter(|v| v.contains_key(&key("ByteRange"))) {
            out.push(v);
            if out.len() == MOST_SIGNED {
                break;
            }
        }
        next.extend(kids(d, "Kids").into_iter().filter(|k| k.as_ref().is_some()).rev());
    }
    out
}

/// What the signatures of a file still say
pub fn signatures(doc: &Document, cancel: &Cancel) -> Result<Vec<Signed>, Refused> {
    signatures_in(doc).iter().map(|sig| {
        cancel.check()?;
        let says = text(doc, sig, "Name");
        let m = text(doc, sig, "M");
        let m = m.strip_prefix("D:").unwrap_or(&m);
        let day = m.get(..8).filter(|d| d.bytes().all(|b| b.is_ascii_digit())).map(|d| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]));
        let (found, state) = verified(doc, sig);
        Ok(Signed { name: found.unwrap_or(says).chars().filter(|c| !c.is_control()).take(MOST_NAME).collect(), day, state })
    }).collect()
}

fn verified(doc: &Document, sig: &Dict) -> (Option<String>, State) {
    let file = doc.data();
    let kind = doc.dict_get(sig, "SubFilter").and_then(|s| s.as_name().and_then(|n| n.as_str().map(str::to_string)));
    if !matches!(kind.as_deref(), Some("adbe.pkcs7.detached" | "ETSI.CAdES.detached")) {
        return (None, State::Unknown);
    }
    let ranges: Option<Vec<usize>> = doc.dict_get(sig, "ByteRange").and_then(|r| r.as_array()?.iter().map(|n| usize::try_from(doc.resolve(n).as_i64()?).ok()).collect());
    let Some(&[0, from, to, more]) = ranges.as_deref() else { return (None, State::Broken) };
    let Some(end) = to.checked_add(more).filter(|e| *e <= file.len() && from < to && more > 0) else { return (None, State::Broken) };
    // all but the signature itself is under it, and that is the one looked at
    let gap = file[from..to].strip_prefix(b"<").and_then(|g| g.strip_suffix(b">")).and_then(unhex);
    let Some(made) = gap else { return (None, State::Broken) };
    match doc.dict_get(sig, "Contents").as_deref() {
        Some(Object::String(s)) if s.bytes == made => {}
        _ => return (None, State::Broken),
    }
    let Some(found) = Message::read(&made) else { return (None, State::Unknown) };
    let state = match found.holds(&file[..from], &file[to..end]) {
        Some(true) if file[end..].iter().all(u8::is_ascii_whitespace) => State::Whole,
        Some(true) => State::Added,
        Some(false) => State::Broken,
        None => State::Unknown,
    };
    (found.name(), state)
}

fn unhex(s: &[u8]) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16).map(|d| d as u8);
    if s.len() % 2 == 1 {
        return None;
    }
    s.chunks_exact(2).map(|p| Some(digit(p[0])? << 4 | digit(p[1])?)).collect()
}

struct Message<'a> {
    digest: &'a [u8],
    // what the signer said of the bytes, where the signature is over that
    said: Option<Value<'a>>,
    by: &'a [u8],
    signature: &'a [u8],
    // the certificate's name, and its key with what kind it is
    subject: Value<'a>,
    key: Value<'a>,
}

impl<'a> Message<'a> {
    fn read(b: &'a [u8]) -> Option<Message<'a>> {
        let mut outer = Reader(b).want(SEQ)?.inside();
        outer.want(OID).filter(|o| o.content == SIGNED_DATA)?;
        let mut data = outer.want(0xa0)?.inside().want(SEQ)?.inside();
        data.want(INT)?;
        data.want(SET)?;
        let mut content = data.want(SEQ)?.inside();
        content.want(OID)?;
        // the bytes are the file's, not some that came along
        if !content.0.is_empty() {
            return None;
        }
        let certs = data.maybe(0xa0)?;
        data.maybe(0xa1);
        let mut signers = data.want(SET)?.inside();
        let mut signer = signers.want(SEQ)?.inside();
        if !signers.0.is_empty() {
            return None;
        }
        signer.want(INT)?;
        let whose = signer.any()?;
        let digest = signer.want(SEQ)?.inside().want(OID)?.content;
        let said = signer.maybe(0xa0);
        let by = signer.want(SEQ)?.inside().want(OID)?.content;
        let signature = signer.want(OCTETS)?.content;
        let mut certs = certs.inside();
        while let Some(cert) = certs.any() {
            let Some((id, subject, key)) = certificate_read(cert) else { continue };
            // named by who issued it and its number, or by the key's own number, which stands in it
            let it = match whose.tag {
                SEQ => whose.content == id.as_slice(),
                0x80 => !whose.content.is_empty() && cert.content.windows(whose.content.len()).any(|w| w == whose.content),
                _ => false,
            };
            if it {
                return Some(Message { digest, said, by, signature, subject, key });
            }
        }
        None
    }

    // whether it is over these bytes; none where it cannot be told
    fn holds(&self, a: &[u8], b: &[u8]) -> Option<bool> {
        let with = match self.digest {
            SHA256 => &ring::digest::SHA256,
            SHA384 => &ring::digest::SHA384,
            SHA512 => &ring::digest::SHA512,
            _ => return None,
        };
        let mut parts = self.key.inside();
        let mut kind = parts.want(SEQ)?.inside();
        let (kind, curve) = (kind.want(OID)?.content, kind.maybe(OID).map(|c| c.content));
        let bits = parts.want(BITS)?.content.strip_prefix(&[0])?;
        let how: &dyn rs::VerificationAlgorithm = match (kind, curve, self.digest) {
            (EC, Some(P256), SHA256) => &rs::ECDSA_P256_SHA256_ASN1,
            (EC, Some(P256), SHA384) => &rs::ECDSA_P256_SHA384_ASN1,
            (EC, Some(P384), SHA256) => &rs::ECDSA_P384_SHA256_ASN1,
            (EC, Some(P384), SHA384) => &rs::ECDSA_P384_SHA384_ASN1,
            // a short key proves nothing, and one of over 8192 bits is not read
            (RSA, _, _) if !(256..=1100).contains(&bits.len()) => return None,
            (RSA, _, SHA256) if self.by == RSA_PSS => &rs::RSA_PSS_2048_8192_SHA256,
            (RSA, _, SHA384) if self.by == RSA_PSS => &rs::RSA_PSS_2048_8192_SHA384,
            (RSA, _, SHA512) if self.by == RSA_PSS => &rs::RSA_PSS_2048_8192_SHA512,
            (RSA, _, SHA256) => &rs::RSA_PKCS1_2048_8192_SHA256,
            (RSA, _, SHA384) => &rs::RSA_PKCS1_2048_8192_SHA384,
            (RSA, _, SHA512) => &rs::RSA_PKCS1_2048_8192_SHA512,
            _ => return None,
        };
        let key = rs::UnparsedPublicKey::new(how, bits);
        let Some(said) = &self.said else { return Some(key.verify(&[a, b].concat(), self.signature).is_ok()) };
        let mut now = ring::digest::Context::new(with);
        now.update(a);
        now.update(b);
        // each thing said once
        let mut list = said.inside();
        let mut digests = vec![];
        while !list.0.is_empty() {
            let mut one = list.want(SEQ)?.inside();
            if one.want(OID)?.content == MESSAGE_DIGEST {
                digests.push(one.want(SET)?.inside().want(OCTETS)?.content);
            }
        }
        let [digest] = digests[..] else { return Some(false) };
        // signed as a set, though it is written with another tag (RFC 5652, 5.4)
        let mut as_set = said.whole.to_vec();
        as_set[0] = SET;
        Some(digest == now.finish().as_ref() && key.verify(&as_set, self.signature).is_ok())
    }

    fn name(&self) -> Option<String> {
        let mut parts = self.subject.inside();
        while let Some(set) = parts.any() {
            let mut one = set.inside().want(SEQ)?.inside();
            if one.want(OID)?.content == COMMON_NAME {
                let v = one.any()?;
                return match v.tag {
                    // UTF-16
                    0x1e => Some(String::from_utf16_lossy(&v.content.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())),
                    _ => Some(String::from_utf8_lossy(v.content).into_owned()),
                };
            }
        }
        None
    }
}

// who issued it with its number, as a signer names it; its subject; its key
fn certificate_read(cert: Value<'_>) -> Option<(Vec<u8>, Value<'_>, Value<'_>)> {
    let mut body = Some(cert).filter(|c| c.tag == SEQ)?.inside().want(SEQ)?.inside();
    body.maybe(0xa0);
    let serial = body.want(INT)?;
    body.want(SEQ)?;
    let issuer = body.want(SEQ)?;
    body.want(SEQ)?;
    let subject = body.want(SEQ)?;
    let key = body.want(SEQ)?;
    Some(([issuer.whole, serial.whole].concat(), subject, key))
}
