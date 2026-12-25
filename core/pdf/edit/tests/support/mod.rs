//! PDFs of our own making: no file from outside is in the repository
#![allow(dead_code)]
use commonty_pdf::{Cancel, Document, Limits};

pub fn open(b: Vec<u8>) -> Document {
    Document::open(b, Limits::default(), &Cancel::new()).unwrap()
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
