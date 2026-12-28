use commonty_pdf::crypt::{aes_cbc_encrypt, md5, rc4};
use commonty_pdf::{Cancel, Document, Error, Limits};

const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C,
    0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

// a file encrypted by the standard handler with the empty user password: V, R, key bits, whether the streams and strings are AES
fn make(v: i64, r: i64, bits: usize, aes: bool, break_u: bool) -> Vec<u8> {
    let o = [0x55u8; 32];
    let p: i32 = -4;
    let id0 = [0xAAu8; 16];
    let n = if r == 2 { 5 } else { bits / 8 };
    let mut input = PAD.to_vec();
    input.extend_from_slice(&o);
    input.extend_from_slice(&(p as u32).to_le_bytes());
    input.extend_from_slice(&id0);
    let mut h = md5(&input);
    if r >= 3 {
        for _ in 0..50 {
            h = md5(&h[..n]);
        }
    }
    let key = h[..n].to_vec();
    let mut u = if r == 2 {
        rc4(&key, &PAD)
    } else {
        let mut seed = PAD.to_vec();
        seed.extend_from_slice(&id0);
        let mut x = rc4(&key, &md5(&seed));
        for i in 1..=19u8 {
            x = rc4(&key.iter().map(|b| b ^ i).collect::<Vec<_>>(), &x);
        }
        x.extend_from_slice(&[0u8; 16]);
        x
    };
    if break_u {
        u[0] ^= 0xff;
    }
    let enc = |num: u32, data: &[u8]| -> Vec<u8> {
        let mut k = key.clone();
        k.extend_from_slice(&num.to_le_bytes()[..3]);
        k.extend_from_slice(&[0, 0]);
        if aes {
            k.extend_from_slice(b"sAlT");
        }
        let ok = md5(&k)[..(n + 5).min(16)].to_vec();
        if aes { aes_cbc_encrypt(&ok, [3; 16], data).unwrap() } else { rc4(&ok, data) }
    };
    let content = b"BT /F1 24 Tf 72 700 Td (Secret) Tj ET";
    let ec = enc(4, content);
    let title = enc(6, b"Quarterly");
    let mut f = b"%PDF-1.6\n".to_vec();
    let add = |f: &mut Vec<u8>, body: &[u8]| f.extend_from_slice(body);
    add(&mut f, b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    add(&mut f, b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    add(&mut f, b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n");
    add(&mut f, format!("4 0 obj\n<< /Length {} >>\nstream\n", ec.len()).as_bytes());
    add(&mut f, &ec);
    add(&mut f, b"\nendstream\nendobj\n");
    add(&mut f, b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n");
    add(&mut f, format!("6 0 obj\n<< /Title <{}> >>\nendobj\n", hex(&title)).as_bytes());
    let cf = if v == 4 { format!("/CF << /StdCF << /CFM /{} /AuthEvent /DocOpen /Length 16 >> >> /StmF /StdCF /StrF /StdCF ", if aes { "AESV2" } else { "V2" }) } else { String::new() };
    add(&mut f, format!("7 0 obj\n<< /Filter /Standard /V {v} /R {r} /Length {bits} {cf}/O <{}> /U <{}> /P {p} >>\nendobj\n", hex(&o), hex(&u)).as_bytes());
    add(&mut f, format!("trailer\n<< /Root 1 0 R /Info 6 0 R /Encrypt 7 0 R /ID [<{}> <{}>] /Size 8 >>\n%%EOF\n", hex(&id0), hex(&id0)).as_bytes());
    f
}

fn check(file: Vec<u8>) {
    let d = Document::open(file, Limits::default(), &Cancel::new()).unwrap();
    assert_eq!(d.title().as_deref(), Some("Quarterly"));
    let p = d.pages(&Cancel::new()).unwrap();
    assert_eq!(d.page_text(&p[0], &Cancel::new()).unwrap().plain(), "Secret");
    // and it draws
    let b = d.render_page(&p[0], 1.0, &Cancel::new()).unwrap();
    assert!((0..b.height).any(|y| (0..b.width).any(|x| b.pixel(x, y)[0] < 128)));
}

#[test]
fn rc4_40_bits_rc4_128_bits_and_aes_128_open_with_the_empty_password() {
    check(make(1, 2, 40, false, false));
    check(make(2, 3, 128, false, false));
    check(make(2, 3, 64, false, false));
    check(make(4, 4, 128, false, false));
    check(make(4, 4, 128, true, false));
}

#[test]
fn a_file_that_wants_a_password_stays_locked() {
    for (v, r, bits, aes) in [(1, 2, 40, false), (2, 3, 128, false), (4, 4, 128, true)] {
        let r = Document::open(make(v, r, bits, aes, true), Limits::default(), &Cancel::new());
        assert!(matches!(r, Err(Error::Encrypted)));
    }
    // a handler this does not read is said as such: no password would open it
    let mut f = make(2, 3, 128, false, false);
    let s = String::from_utf8_lossy(&f).replace("/Filter /Standard", "/Filter /Other___");
    f = s.into_bytes();
    assert!(matches!(Document::open(f, Limits::default(), &Cancel::new()), Err(Error::Cipher)));
}

// another program's files, each way of locking there is: name, the user's password, the owner's, the file
fn locked() -> Vec<(&'static str, &'static str, &'static str, Vec<u8>)> {
    include_str!("support/locked.txt").lines().skip(1).map(|l| {
        let [name, user, owner, file] = l.split('|').collect::<Vec<_>>()[..] else { panic!("{l}") };
        (name, user, owner, (0..file.len()).step_by(2).map(|i| u8::from_str_radix(&file[i..i + 2], 16).unwrap()).collect())
    }).collect()
}

#[test]
fn a_password_opens_what_qpdf_locked_the_users_and_the_owners() {
    let all = locked();
    assert_eq!(all.len(), 7);
    for (name, user, owner, file) in all {
        let open = |p: &str| Document::open_with(file.clone(), p, Limits::default(), &Cancel::new());
        for p in [user, owner] {
            let d = open(p).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(d.title().as_deref(), Some("Quarterly"), "{name}");
            let pages = d.pages(&Cancel::new()).unwrap();
            assert_eq!(d.page_text(&pages[0], &Cancel::new()).unwrap().plain(), "Secret", "{name}");
            // the file is as it was, still locked, and what is said of it holds no key
            assert_eq!(d.data(), &file[..]);
        }
        for p in ["", "open Sesame", "open sesame ", &"x".repeat(5000)] {
            assert_eq!(open(p).err(), Some(Error::Encrypted), "{name}");
        }
    }
}

#[test]
fn damaged_encrypted_files_never_panic() {
    damaged(make(4, 4, 128, true, false), "", 300);
    for (_, user, _, file) in locked() {
        damaged(file, user, 60);
    }
}

fn damaged(base: Vec<u8>, password: &str, times: usize) {
    let mut seed = 77u64;
    let mut next = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for _ in 0..times {
        let mut b = base.clone();
        for _ in 0..(1 + next() % 6) {
            let i = (next() as usize) % b.len();
            match next() % 3 { 0 => b[i] = next() as u8, 1 => { b.remove(i); } _ => b.insert(i, next() as u8) }
        }
        if let Ok(d) = Document::open_with(b, password, Limits::default(), &Cancel::new()) {
            if let Ok(p) = d.pages(&Cancel::new()) {
                if let Some(p) = p.first() {
                    let _ = d.page_text(p, &Cancel::new());
                }
            }
        }
    }
}
