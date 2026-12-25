//! Signing with a key made for the one file, and what a file's signatures still say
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
use p256::elliptic_curve::zeroize::Zeroizing;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature as rs;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet, VecDeque};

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

/// What the signatures of a file say, in their order
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signatures {
    /// the last ones, which are over those before
    pub list: Vec<Signed>,
    /// there are earlier ones, which were not read
    pub more: bool,
}

/// The most signatures read of a file: each is over all of it
const MOST_SIGNED: usize = 20;
/// The longest name one may sign with, in letters
const MOST_NAME: usize = 100;
// how much is worked on between two looks at whether to stop
const PART: usize = 1 << 20;
// room for the signature in the file, in bytes; a name of 100 letters is up to 400, twice
const ROOM: usize = 4096;
/// The largest signature read, in bytes, and the longest number of a certificate or a key
const MOST_BYTES: usize = 1 << 20;
const MOST_NUMBER: usize = 64;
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
const RSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b];
const RSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0c];
const RSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0d];
const MGF1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x08];
const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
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
    // the key is new each time, so this is too; above 0, as it must be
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

// a P-256 key that nobody has had and nobody will have again
fn fresh() -> Result<SigningKey, Refused> {
    let mut secret = Zeroizing::new([0u8; 32]);
    // nearly every number is a key: another one is as good as never needed
    for _ in 0..8 {
        SystemRandom::new().fill(&mut secret[..]).map_err(|_| Refused::ReadBack("the key"))?;
        if let Ok(k) = SigningKey::from_slice(&secret[..]) {
            return Ok(k);
        }
    }
    Err(Refused::ReadBack("the key"))
}

/// `doc` signed as `who`, after its own bytes, read back. The key is made
/// here for this one signature and forgotten when it is done, so no two files
/// can be told to be of one person, and nobody can sign again as this one.
/// `when`: seconds since 1970, by the signer's own clock. The signature is over the whole file and
/// is nowhere to be seen on a page
pub fn sign(doc: &Document, who: &str, when: u64, cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (who, when) = (who.trim(), stamp(when));
    if who.chars().count() > MOST_NAME || who.chars().any(char::is_control) {
        return Err(Refused::TooMuch);
    }
    let who = &plain(who);
    if who.is_empty() {
        return Err(Refused::TooMuch);
    }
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
    let taken = signatures_in(doc).1 + 1;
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
    let mut digest = Sha256::new();
    for part in [&file[..from], &file[to..]].into_iter().flat_map(|p| p.chunks(PART)) {
        cancel.check()?;
        digest.update(part);
    }
    let mut made = message(&fresh()?, who, &digest.finalize());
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
    if !same || !signatures(&new, cancel)?.list.iter().any(|s| s.state == State::Whole && s.name == *who) {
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

// the last signature dictionaries of the form's fields, in their order, and how many there are
fn signatures_in(doc: &Document) -> (Vec<Dict>, usize) {
    let (mut last, mut count) = (VecDeque::new(), 0);
    let Some(form) = doc.root().and_then(|r| doc.get(r).ok()).and_then(|c| doc.dict_get(c.as_dict()?, "AcroForm")) else { return (vec![], 0) };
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
            last.push_back(v);
            count += 1;
            if last.len() > MOST_SIGNED {
                last.pop_front();
            }
        }
        next.extend(kids(d, "Kids").into_iter().filter(|k| k.as_ref().is_some()).rev());
    }
    (last.into(), count)
}

/// What the signatures of a file still say: the last `MOST_SIGNED`
pub fn signatures(doc: &Document, cancel: &Cancel) -> Result<Signatures, Refused> {
    let (last, count) = signatures_in(doc);
    let list = last.iter().map(|sig| {
        cancel.check()?;
        let says = text(doc, sig, "Name");
        let (found, state) = verified(doc, sig, cancel)?;
        Ok(Signed { name: plain(&found.unwrap_or(says)).chars().take(MOST_NAME).collect(), day: day(&text(doc, sig, "M")), state })
    }).collect::<Result<Vec<_>, Refused>>()?;
    Ok(Signatures { more: count > list.len(), list })
}

// a name in one line, without letters that are not seen or that turn the
// writing round: it cannot pass for the words beside it
fn plain(name: &str) -> String {
    let unseen = |c: char| c.is_control() || matches!(c, '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}');
    let words = name.split_whitespace().map(|w| w.chars().filter(|c| !unseen(*c)).collect::<String>());
    words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

// the day of a PDF's date, "D:20260301120000Z", if there was such a day
fn day(m: &str) -> Option<String> {
    let d = m.strip_prefix("D:").unwrap_or(m).get(..8).filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?;
    let (year, month, day): (u32, u32, u32) = (d[..4].parse().ok()?, d[4..6].parse().ok()?, d[6..].parse().ok()?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month { 2 => 28 + u32::from(leap), 4 | 6 | 9 | 11 => 30, 1..=12 => 31, _ => 0 };
    (year > 0 && (1..=last).contains(&day)).then(|| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]))
}

fn verified(doc: &Document, sig: &Dict, cancel: &Cancel) -> Result<(Option<String>, State), Refused> {
    let file = doc.data();
    let kind = doc.dict_get(sig, "SubFilter").and_then(|s| s.as_name().and_then(|n| n.as_str().map(str::to_string)));
    if !matches!(kind.as_deref(), Some("adbe.pkcs7.detached" | "ETSI.CAdES.detached")) {
        return Ok((None, State::Unknown));
    }
    let ranges: Option<Vec<usize>> = doc.dict_get(sig, "ByteRange").and_then(|r| r.as_array()?.iter().map(|n| usize::try_from(doc.resolve(n).as_i64()?).ok()).collect());
    let Some(&[0, from, to, more]) = ranges.as_deref() else { return Ok((None, State::Broken)) };
    let Some(end) = to.checked_add(more).filter(|e| *e <= file.len() && from < to && more > 0) else { return Ok((None, State::Broken)) };
    // all but the signature itself is under it, and that is the one looked at
    // (in hex, between its < and >)
    if to - from > 2 * MOST_BYTES + 2 {
        return Ok((None, State::Unknown));
    }
    let gap = file[from..to].strip_prefix(b"<").and_then(|g| g.strip_suffix(b">")).and_then(unhex);
    let Some(made) = gap else { return Ok((None, State::Broken)) };
    match doc.dict_get(sig, "Contents").as_deref() {
        Some(Object::String(s)) if s.bytes == made => {}
        _ => return Ok((None, State::Broken)),
    }
    let Some(found) = Message::read(&made) else { return Ok((None, State::Unknown)) };
    let state = match found.holds(&file[..from], &file[to..end], cancel)? {
        Some(true) if file[end..].iter().all(u8::is_ascii_whitespace) => State::Whole,
        Some(true) => State::Added,
        Some(false) => State::Broken,
        None => State::Unknown,
    };
    Ok((found.name(), state))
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
    // what stands after it in its place: zeros, or somebody put something there
    clean: bool,
    // what the signer said of the bytes, where the signature is over that
    said: Option<Value<'a>>,
    by: Value<'a>,
    signature: &'a [u8],
    // the certificate's name, and its key with what kind it is
    subject: Value<'a>,
    key: Value<'a>,
}

impl<'a> Message<'a> {
    fn read(b: &'a [u8]) -> Option<Message<'a>> {
        let mut all = Reader(b);
        let mut outer = all.want(SEQ)?.inside();
        let clean = all.0.iter().all(|b| *b == 0);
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
        // a number longer than any there is (RFC 5280 has 20 bytes) would be looked for a long time
        if whose.tag != SEQ && whose.content.len() > MOST_NUMBER {
            return None;
        }
        let digest = signer.want(SEQ)?.inside().want(OID)?.content;
        let said = signer.maybe(0xa0);
        let by = signer.want(SEQ)?;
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
                return Some(Message { digest, clean, said, by, signature, subject, key });
            }
        }
        None
    }

    // whether it is over these bytes; none where it cannot be told. That the
    // bytes are others is known without the signature being checked
    fn holds(&self, a: &[u8], b: &[u8], cancel: &Cancel) -> Result<Option<bool>, Refused> {
        if !self.clean {
            return Ok(Some(false));
        }
        let Some(said) = &self.said else {
            let Some((how, key)) = self.way() else { return Ok(None) };
            cancel.check()?;
            return Ok(Some(rs::UnparsedPublicKey::new(how, key).verify(&[a, b].concat(), self.signature).is_ok()));
        };
        let with = match self.digest {
            SHA256 => &ring::digest::SHA256,
            SHA384 => &ring::digest::SHA384,
            SHA512 => &ring::digest::SHA512,
            _ => return Ok(None),
        };
        let mut now = ring::digest::Context::new(with);
        for part in [a, b].into_iter().flat_map(|p| p.chunks(PART)) {
            cancel.check()?;
            now.update(part);
        }
        let Some(digests) = digests(*said) else { return Ok(None) };
        // it is said once
        if !matches!(digests[..], [d] if d == now.finish().as_ref()) {
            return Ok(Some(false));
        }
        let Some((how, key)) = self.way() else { return Ok(None) };
        // signed as a set, though it is written with another tag (RFC 5652, 5.4)
        let mut as_set = said.whole.to_vec();
        as_set[0] = SET;
        Ok(Some(rs::UnparsedPublicKey::new(how, key).verify(&as_set, self.signature).is_ok()))
    }

    // how it is checked and with which key, where `ring` checks what was
    // signed so: else a good signature would be called a changed file
    fn way(&self) -> Option<(&'static dyn rs::VerificationAlgorithm, &'a [u8])> {
        let mut parts = self.key.inside();
        let mut kind = parts.want(SEQ)?.inside();
        let (kind, curve) = (kind.want(OID)?.content, kind.maybe(OID).map(|c| c.content));
        let bits = parts.want(BITS)?.content.strip_prefix(&[0])?;
        let mut by = self.by.inside();
        let (by, more) = (by.want(OID)?.content, by);
        if kind == EC {
            // a point written in full, signed in the way its digest says
            let (size, how): (usize, &'static dyn rs::VerificationAlgorithm) = match (curve?, self.digest) {
                (P256, SHA256) => (65, &rs::ECDSA_P256_SHA256_ASN1),
                (P256, SHA384) => (65, &rs::ECDSA_P256_SHA384_ASN1),
                (P384, SHA256) => (97, &rs::ECDSA_P384_SHA256_ASN1),
                (P384, SHA384) => (97, &rs::ECDSA_P384_SHA384_ASN1),
                _ => return None,
            };
            let same = by == EC || by == if self.digest == SHA256 { ECDSA_SHA256 } else { ECDSA_SHA384 };
            return (same && bits.len() == size && bits[0] == 4).then_some((how, bits));
        }
        if kind != RSA || !rsa_read(bits) {
            return None;
        }
        let how: &'static dyn rs::VerificationAlgorithm = match self.digest {
            SHA256 if by == RSA_PSS => &rs::RSA_PSS_2048_8192_SHA256,
            SHA384 if by == RSA_PSS => &rs::RSA_PSS_2048_8192_SHA384,
            SHA512 if by == RSA_PSS => &rs::RSA_PSS_2048_8192_SHA512,
            SHA256 if [RSA, RSA_SHA256].contains(&by) => &rs::RSA_PKCS1_2048_8192_SHA256,
            SHA384 if [RSA, RSA_SHA384].contains(&by) => &rs::RSA_PKCS1_2048_8192_SHA384,
            SHA512 if [RSA, RSA_SHA512].contains(&by) => &rs::RSA_PKCS1_2048_8192_SHA512,
            _ => return None,
        };
        (by != RSA_PSS || pss_usual(more, self.digest)?).then_some((how, bits))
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

// the digests among what the signer said
fn digests(said: Value<'_>) -> Option<Vec<&[u8]>> {
    let (mut list, mut out) = (said.inside(), vec![]);
    while !list.0.is_empty() {
        let mut one = list.want(SEQ)?.inside();
        if one.want(OID)?.content == MESSAGE_DIGEST {
            out.push(one.want(SET)?.inside().want(OCTETS)?.content);
        }
    }
    Some(out)
}

// an RSA key as `ring` takes it: of 2048 to 8192 bits, both numbers odd and
// written as short as they can be, the second from 3 and under 2 to the 33rd
fn rsa_read(key: &[u8]) -> bool {
    let read = || {
        let mut both = Reader(key).want(SEQ)?.inside();
        let (n, e) = (number(both.want(INT)?)?, number(both.want(INT)?)?);
        let bits = |b: &[u8]| b.len() * 8 - b[0].leading_zeros() as usize;
        let odd = |b: &[u8]| b.last().is_some_and(|l| l & 1 == 1);
        Some(both.0.is_empty() && odd(n) && odd(e) && n.len() * 8 >= 2048 && bits(n) <= 8192 && (2..=33).contains(&bits(e)))
    };
    read().unwrap_or(false)
}

// a number above 0, without the zero that only says so
fn number(v: Value<'_>) -> Option<&[u8]> {
    match v.content {
        [0, rest @ ..] => rest.first().is_some_and(|b| b & 0x80 != 0).then_some(rest),
        [first, ..] if first & 0x80 == 0 => Some(v.content),
        _ => None,
    }
}

// PSS with one digest throughout and salt as long as it, which is all that is checked here (RFC 4055)
fn pss_usual(mut more: Reader<'_>, digest: &[u8]) -> Option<bool> {
    let mut said = more.want(SEQ)?.inside();
    let same = |v: Value<'_>| v.inside().want(OID).is_some_and(|o| o.content == digest);
    let hash = same(said.want(0xa0)?.inside().want(SEQ)?);
    let mut mask = said.want(0xa1)?.inside().want(SEQ)?.inside();
    let mask = mask.want(OID)?.content == MGF1 && same(mask.want(SEQ)?);
    let long: u8 = match digest { SHA256 => 32, SHA384 => 48, _ => 64 };
    let salt = said.want(0xa2)?.inside().want(INT)?.content == [long];
    let end = said.maybe(0xa3).is_none_or(|t| t.inside().want(INT).is_some_and(|t| t.content == [1]));
    Some(hash && mask && salt && end && said.0.is_empty())
}

// who issued it with its number, as a signer names it; its subject; its key
fn certificate_read(cert: Value<'_>) -> Option<(Vec<u8>, Value<'_>, Value<'_>)> {
    let mut body = Some(cert).filter(|c| c.tag == SEQ)?.inside().want(SEQ)?.inside();
    body.maybe(0xa0);
    let serial = body.want(INT).filter(|n| n.content.len() <= MOST_NUMBER)?;
    body.want(SEQ)?;
    let issuer = body.want(SEQ)?;
    body.want(SEQ)?;
    let subject = body.want(SEQ)?;
    let key = body.want(SEQ)?;
    Some(([issuer.whole, serial.whole].concat(), subject, key))
}
