//! Signatures made by others, some to do harm: what is said of each
mod support;
use commonty_pdf::{Cancel, Document, Error, Limits};
use commonty_pdf_edit::{signatures, Refused, Signed, State};
use sha2::{Digest, Sha256};
use std::time::Instant;
use support::{objects, table};

fn tlv(tag: u8, b: &[u8]) -> Vec<u8> {
    let len = b.len() as u32;
    let mut out = if len < 128 { vec![tag, len as u8] } else { [&[tag, 0x84][..], &len.to_be_bytes()].concat() };
    out.extend_from_slice(b);
    out
}
fn seq(parts: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}
fn oid(hex: &str) -> Vec<u8> {
    let b: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    tlv(6, &b)
}
const SHA256: &str = "608648016503040201";

/// What a made-up signature is like where it is not the usual one
struct Made {
    name: String,
    serial: Vec<u8>,
    // more of the certificate, and more of them before it
    long: usize,
    others: usize,
    by: Vec<u8>,
    modulus: Vec<u8>,
    exponent: Vec<u8>,
    // the key's own number, in place of the certificate's
    key_id: Option<Vec<u8>>,
    digest: Option<Vec<u8>>,
    after: Vec<u8>,
}

impl Default for Made {
    fn default() -> Made {
        Made { name: "Tom Vale".into(), serial: vec![5], long: 0, others: 0, by: seq(&[&oid("2a864886f70d01010b")]), modulus: vec![0xc5; 256], exponent: vec![1, 0, 1], key_id: None, digest: None, after: vec![] }
    }
}

impl Made {
    fn cms(&self, digest: &[u8]) -> Vec<u8> {
        let name = seq(&[&tlv(0x31, &seq(&[&oid("550403"), &tlv(12, self.name.as_bytes())]))]);
        let key = seq(&[&tlv(2, &[&[0], &self.modulus[..]].concat()), &tlv(2, &self.exponent)]);
        let key = seq(&[&seq(&[&oid("2a864886f70d010101"), &[5, 0]]), &tlv(3, &[&[0], &key[..]].concat())]);
        let serial = tlv(2, &self.serial);
        let sha = seq(&[&oid(SHA256)]);
        let cert = |serial: &[u8]| {
            let more = tlv(0xa3, &vec![0x55; self.long]);
            let body = seq(&[&tlv(0xa0, &tlv(2, &[2])), serial, &sha, &name, &seq(&[]), &name, &key, &more]);
            seq(&[&body, &sha, &tlv(3, &[0; 9])])
        };
        let certs = [cert(&tlv(2, &[99])).repeat(self.others), cert(&serial)].concat();
        let said = [
            seq(&[&oid("2a864886f70d010903"), &tlv(0x31, &oid("2a864886f70d010701"))]),
            seq(&[&oid("2a864886f70d010904"), &tlv(0x31, &tlv(4, self.digest.as_deref().unwrap_or(digest)))]),
        ].concat();
        let whose = match &self.key_id { Some(k) => tlv(0x80, k), None => seq(&[&name, &serial]) };
        let signer = seq(&[&tlv(2, &[1]), &whose, &sha, &tlv(0xa0, &said), &self.by, &tlv(4, &[7; 256])]);
        let data = seq(&[&tlv(2, &[1]), &tlv(0x31, &sha), &seq(&[&oid("2a864886f70d010701")]), &tlv(0xa0, &certs), &tlv(0x31, &signer)]);
        [seq(&[&oid("2a864886f70d010702"), &tlv(0xa0, &data)]), self.after.clone()].concat()
    }

    /// A file with this signature over all of it
    fn file(&self, day: &str) -> Vec<u8> {
        let room = self.cms(&[0; 32]).len() + 20;
        let mut o = objects(1);
        let n = o.iter().map(|(n, _)| *n).max().unwrap() + 1;
        let root = o.iter_mut().find(|(_, b)| b.contains("/Catalog")).unwrap();
        root.1 = root.1.replacen("<<", &format!("<< /AcroForm << /Fields [{n} 0 R] >>"), 1);
        o.push((n, format!("<< /FT /Sig /T (s) /V {} 0 R >>", n + 1)));
        let hole = "0".repeat(2 * room);
        o.push((n + 1, format!("<< /Type /Sig /SubFilter /adbe.pkcs7.detached /M ({day}) /ByteRange [0 AAAAAAAAA BBBBBBBBB CCCCCCCCC] /Contents <{hole}> >>")));
        let mut f = table(&o);
        let from = find(&f, b"/Contents <") + 10;
        let to = from + 2 * room + 2;
        let at = find(&f, b"AAAAAAAAA");
        let real = format!("{from:09} {to:09} {:09}", f.len() - to);
        f[at..at + real.len()].copy_from_slice(real.as_bytes());
        let digest = Sha256::new().chain_update(&f[..from]).chain_update(&f[to..]).finalize();
        let hex: String = self.cms(&digest).iter().map(|b| format!("{b:02x}")).collect();
        f[from + 1..from + 1 + hex.len()].copy_from_slice(hex.as_bytes());
        f
    }
    fn says(&self) -> Signed {
        let (mut list, _) = read(&open(self.file("D:20260301")));
        assert_eq!(list.len(), 1);
        list.remove(0)
    }
    fn state(&self) -> State {
        self.says().state
    }
}

fn find(b: &[u8], what: &[u8]) -> usize {
    b.windows(what.len()).position(|w| w == what).unwrap()
}
fn open(b: Vec<u8>) -> Document {
    Document::open(b, Limits::default(), &Cancel::new()).unwrap()
}
fn read(d: &Document) -> (Vec<Signed>, bool) {
    let s = signatures(d, &Cancel::new()).unwrap();
    (s, false) // to be (s.list, s.more)
}

#[test]
fn a_huge_certificate_or_number_is_not_read_and_takes_no_time() {
    let t = Instant::now();
    assert_eq!(Made { long: 4 << 20, ..Made::default() }.state(), State::Unknown);
    // each just within the size: a long number looked for in long certificates, and in many
    let id = || Some(vec![0x55; 300_000]);
    assert_eq!(Made { long: 600_000, key_id: id(), ..Made::default() }.state(), State::Unknown);
    assert_eq!(Made { others: 900, key_id: id(), ..Made::default() }.state(), State::Unknown);
    assert_eq!(Made { serial: vec![5; 65], ..Made::default() }.state(), State::Unknown);
    // of the longest number that is read, one that can be told
    assert_eq!(Made { serial: vec![5; 64], ..Made::default() }.state(), State::Broken);
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
}

#[test]
fn reading_them_can_be_stopped() {
    let d = open(Made::default().file("D:20260301"));
    let c = Cancel::new();
    c.stop();
    assert_eq!(signatures(&d, &c).err(), Some(Refused::Pdf(Error::Cancelled)));
}

#[test]
fn a_name_has_no_marks_that_turn_the_line_round() {
    let name = "Tom\u{202e}\u{2066} \u{200f}Vale\u{61c}\u{2028}\n  Nothing was changed since.";
    assert_eq!(Made { name: name.into(), ..Made::default() }.says().name, "Tom Vale Nothing was changed since.");
    // these are letters' own
    assert_eq!(Made { name: "علی\u{200c}رضا".into(), ..Made::default() }.says().name, "علی\u{200c}رضا");
}

#[test]
fn a_signature_that_cannot_be_checked_is_not_called_changed() {
    let pss = |hash: &str, salt: u8| {
        let alg = |h: &str| seq(&[&oid(h)]);
        let mgf = seq(&[&oid("2a864886f70d010108"), &alg(hash)]);
        seq(&[&oid("2a864886f70d01010a"), &seq(&[&tlv(0xa0, &alg(hash)), &tlv(0xa1, &mgf), &tlv(0xa2, &tlv(2, &[salt]))])])
    };
    let by = |by| Made { by, ..Made::default() };
    // made the usual way it is checked, and this one is made up
    assert_eq!(by(pss(SHA256, 32)).state(), State::Broken);
    assert_eq!(Made::default().state(), State::Broken);
    for odd in [pss(SHA256, 20), pss("608648016503040202", 32), seq(&[&oid("2a864886f70d01010a")]), seq(&[&oid("2a864886f70d010105")])] {
        assert_eq!(by(odd.clone()).state(), State::Unknown);
        // the bytes do not match what was signed: that is known however it was signed
        assert_eq!(Made { by: odd, digest: Some(vec![9; 32]), ..Made::default() }.state(), State::Broken);
    }
    for exponent in [vec![1], vec![2], vec![4, 0, 0, 0, 1]] {
        assert_eq!(Made { exponent, ..Made::default() }.state(), State::Unknown);
    }
    assert_eq!(Made { modulus: vec![0xc5; 128], ..Made::default() }.state(), State::Unknown);
}

#[test]
fn what_follows_a_signature_in_its_place_is_zeros() {
    let odd = || seq(&[&oid("2a864886f70d010105")]);
    assert_eq!(Made { by: odd(), ..Made::default() }.state(), State::Unknown);
    assert_eq!(Made { by: odd(), after: vec![0, 0, 1], ..Made::default() }.state(), State::Broken);
}

#[test]
fn a_day_that_never_was_is_not_shown() {
    let day = |m: &str| read(&open(Made::default().file(m))).0.remove(0).day;
    assert_eq!(day("D:20240229120000Z").as_deref(), Some("2024-02-29"));
    for m in ["D:20230229", "D:20261301", "D:20260001", "D:20260431", "D:20260100", "D:00000101", "D:2026", "soon"] {
        assert_eq!(day(m), None, "{m}");
    }
}
