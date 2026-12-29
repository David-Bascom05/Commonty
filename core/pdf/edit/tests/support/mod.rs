//! PDFs of our own making: no file from outside is in the repository
#![allow(dead_code)]
use commonty_pdf::{Cancel, Document, Limits};

pub fn open(b: Vec<u8>) -> Document {
    Document::open(b, Limits::default(), &Cancel::new()).unwrap()
}

/// What another program says of a PDF, given in place of "FILE". None where it is not installed, which
/// `COMMONTY_PDF_TOOLS=1` (GitHub's runs, app.yml) does not allow. One that finds a fault fails the test
pub fn other(pdf: &[u8], program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("a.pdf");
    std::fs::write(&at, pdf).unwrap();
    let out = std::process::Command::new(program).args(args.iter().map(|a| if *a == "FILE" { at.to_str().unwrap() } else { a })).output();
    let out = match out {
        Ok(out) => out,
        Err(e) => {
            assert!(e.kind() == std::io::ErrorKind::NotFound && std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "{program}: {e}");
            return None;
        }
    };
    assert!(out.status.success(), "{program}: {}", String::from_utf8_lossy(&out.stderr));
    Some(out.stdout)
}
/// The same as text
pub fn told(pdf: &[u8], program: &str, args: &[&str]) -> Option<String> {
    other(pdf, program, args).map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// Every object of a PDF as qpdf takes them apart
pub fn apart(pdf: &[u8]) -> Option<String> {
    told(pdf, "qpdf", &["--qdf", "--object-streams=disable", "FILE", "-"])
}

/// Page `n` in red, green and blue as poppler draws it, `scale` dots to a point, and how many dots wide
pub fn poppler(d: &Document, n: usize, scale: u32) -> Option<(usize, Vec<u8>)> {
    let (r, p) = ((72 * scale).to_string(), (n + 1).to_string());
    let out = other(d.data(), "pdftoppm", &["-r", &r, "-cropbox", "-f", &p, "-l", &p, "FILE"])?;
    let head = out.iter().enumerate().filter(|(_, b)| **b == b'\n').nth(2).unwrap().0 + 1;
    let w = String::from_utf8_lossy(&out[..head]).split_whitespace().nth(1).unwrap().parse().unwrap();
    Some((w, out[head..].to_vec()))
}

/// A PNG of dots `colors` bytes each, `kind` its colour type
pub fn png(data: &[u8], w: u32, h: u32, kind: u8, colors: usize) -> Vec<u8> {
    let rows: Vec<u8> = data.chunks(w as usize * colors).flat_map(|r| [&[0], r].concat()).collect();
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    std::io::Write::write_all(&mut z, &rows).unwrap();
    let part = |name: &[u8], data: &[u8]| {
        let body = [name, data].concat();
        let crc = body.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
        [&(data.len() as u32).to_be_bytes(), &body[..], &(!crc).to_be_bytes()].concat()
    };
    let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, kind, 0, 0, 0]].concat();
    [b"\x89PNG\r\n\x1a\n".to_vec(), part(b"IHDR", &head), part(b"tEXt", b"Comment\0WHERE IT WAS"), part(b"IDAT", &z.finish().unwrap()), part(b"IEND", b"")].concat()
}

/// What each page says and how it is turned, in order
pub fn shown(d: &Document) -> Vec<(String, i32)> {
    let c = Cancel::new();
    d.pages(&c).unwrap().iter().map(|p| (d.page_text(p, &c).unwrap().lines().iter().map(|l| l.text.clone()).collect::<String>(), p.rotate)).collect()
}

/// `n` pages that say "Page 1" and on, hung in nodes of three which give them
/// their font, their size and, the second node, a quarter turn
pub fn objects(n: usize) -> Vec<(usize, String)> {
    let nodes = n.div_ceil(3);
    // 1 catalog, 2 root, 3 font, 4 information, then nodes, then pages and contents by turns
    let (node, page) = (|i: usize| 5 + i, |i: usize| 5 + nodes + 2 * i);
    let refs = |v: Vec<usize>| v.iter().map(|x| format!("{x} 0 R")).collect::<Vec<_>>().join(" ");
    let mut o = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, format!("<< /Type /Pages /Kids [{}] /Count {n} >>", refs((0..nodes).map(node).collect()))),
        (3, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into()),
        (4, "<< /Title (Pages \\(ours\\)) >>".into()),
    ];
    for i in 0..nodes {
        let kids: Vec<usize> = (i * 3..n.min(i * 3 + 3)).collect();
        let turn = if i == 1 { " /Rotate 90" } else { "" };
        let count = kids.len();
        o.push((node(i), format!("<< /Type /Pages /Parent 2 0 R /Kids [{}] /Count {count} /MediaBox [0 0 {} 400] /Resources << /Font << /F1 3 0 R >> >>{turn} >>", refs(kids.into_iter().map(page).collect()), 300 + i)));
    }
    for i in 0..n {
        let text = format!("BT /F1 24 Tf 40 300 Td (Page {}) Tj ET", i + 1);
        o.push((page(i), format!("<< /Type /Page /Parent {} 0 R /Contents {} 0 R /Note (a\\rb) >>", node(i / 3), page(i) + 1)));
        o.push((page(i) + 1, format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len())));
    }
    o
}

const ID: &str = "/ID [<00112233445566778899AABBCCDDEEFF> <00112233445566778899AABBCCDDEEFF>]";

/// With a cross-reference table, as files were first written
pub fn table(objects: &[(usize, String)]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut at = vec![];
    for (n, body) in objects {
        at.push(out.len());
        out.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let (size, xref) = (objects.len() + 1, out.len());
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for a in at {
        out.extend_from_slice(format!("{a:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {size} /Root 1 0 R /Info 4 0 R {ID} >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    out
}

/// With a cross-reference stream, and all but the page contents in an object stream
pub fn stream(objects: &[(usize, String)]) -> Vec<u8> {
    let mut out = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let (os, xs) = (objects.len() + 1, objects.len() + 2);
    let mut rows = vec![[0u8; 6]; xs + 1];
    rows[0][5] = 255;
    let row = |kind: u8, a: usize, b: usize| {
        let a = (a as u32).to_be_bytes();
        [kind, a[0], a[1], a[2], a[3], b as u8]
    };
    let (mut head, mut packed, mut i) = (String::new(), String::new(), 0);
    for (n, body) in objects {
        if body.contains("stream") {
            rows[*n] = row(1, out.len(), 0);
            out.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
        } else {
            rows[*n] = row(2, os, i);
            head += &format!("{n} {} ", packed.len());
            packed += &format!("{body} ");
            i += 1;
        }
    }
    rows[os] = row(1, out.len(), 0);
    out.extend_from_slice(format!("{os} 0 obj\n<< /Type /ObjStm /N {i} /First {} /Length {} >>\nstream\n{head}{packed}\nendstream\nendobj\n", head.len(), head.len() + packed.len()).as_bytes());
    let xref = out.len();
    rows[xs] = row(1, xref, 0);
    let size = xs + 1;
    out.extend_from_slice(format!("{xs} 0 obj\n<< /Type /XRef /Size {size} /W [1 4 1] /Root 1 0 R /Info 4 0 R {ID} /Length {} >>\nstream\n", size * 6).as_bytes());
    out.extend(rows.concat());
    out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{xref}\n%%EOF").as_bytes());
    out
}

/// The same bytes elsewhere: the offsets still hold
pub fn swap(file: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let at = file.windows(from.len()).position(|w| w == from.as_bytes()).expect(from);
    let mut out = file.to_vec();
    out[at..at + to.len()].copy_from_slice(to.as_bytes());
    out
}
