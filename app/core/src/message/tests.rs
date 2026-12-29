use super::*;

const ALTERNATIVE: &[u8] = include_bytes!("fixtures/alternative.eml");
const RELATED: &[u8] = include_bytes!("fixtures/related.eml");
const MIXED: &[u8] = include_bytes!("fixtures/mixed.eml");
const CHARSETS: &[u8] = include_bytes!("fixtures/charsets.eml");
const HOSTILE: &[u8] = include_bytes!("fixtures/hostile.eml");
const PIXEL: &[u8] = include_bytes!("fixtures/pixel.png");

// the frame's document body, apart from the head this module writes
fn body(s: &Shown) -> &str {
    let html = s.html.as_deref().expect("html shown");
    let at = html.find("<body>").expect("a body");
    &html[at..]
}

// every value of an attribute in cleaned HTML (always written quoted)
fn values<'a>(html: &'a str, attr: &str) -> Vec<&'a str> {
    let pat = format!(" {attr}=\"");
    html.match_indices(&pat)
        .map(|(i, _)| {
            let rest = &html[i + pat.len()..];
            &rest[..rest.find('"').unwrap()]
        })
        .collect()
}

fn to(one: &str) -> People {
    People { to: vec![one.into()], ..People::default() }
}

#[test]
fn alternative_shows_html_and_text_with_encoded_headers() {
    let s = show(ALTERNATIVE);
    assert!(s.text.contains("Grüße aus München!"), "{}", s.text);
    let b = body(&s);
    assert!(b.contains("<b>München</b>"), "{b}");
    assert_eq!(s.links, vec!["https://example.org/tickets?a=1&b=2"]);
    // in the frame the link has no target but the placeholder, and the real one as its title
    assert_eq!(values(b, "title"), vec!["https://example.org/tickets?a=1&amp;b=2"]);
    // in the frame a link points nowhere but carries its place
    assert_eq!(values(b, "href"), vec!["#"]);
    assert_eq!(values(b, "data-link"), vec!["0"]);
    assert!(s.attachments.is_empty());
    assert_eq!(s.blocked, 0);
    assert_eq!(decode_header("=?UTF-8?B?R3LDvMOfZSBhdXMgTcO8bmNoZW4=?="), "Grüße aus München");
    assert_eq!(display_name("=?UTF-8?Q?J=C3=BCrgen_M=C3=BCller?= <juergen@example.de>"), "Jürgen Müller");
}

#[test]
fn inline_images_are_the_messages_own_and_remote_ones_blocked() {
    let s = show(RELATED);
    let b = body(&s);
    let srcs = values(b, "src");
    assert_eq!(srcs.len(), 1, "{b}");
    assert!(srcs[0].starts_with("data:image/png;base64,"));
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(&srcs[0]["data:image/png;base64,".len()..]).unwrap();
    assert_eq!(bytes, PIXEL);
    // the banner and the tracking pixel: never loaded, counted
    assert_eq!(s.blocked, 2);
    assert!(!b.contains("shop.example/"), "{b}");
    // the inline image the HTML used is not listed as an attachment
    assert!(s.attachments.is_empty(), "{:?}", s.attachments);
    assert_eq!(s.text.trim(), "Our news, as text.");
    assert_eq!(count_attachments(RELATED), 0);
    assert_eq!(count_attachments(MIXED), 4);
    let head = &s.html.as_deref().unwrap()[..s.html.as_deref().unwrap().find("<body>").unwrap()];
    assert!(head.contains(FRAME_POLICY));
}

#[test]
fn attachments_listed_named_and_saved_as_sent() {
    let s = show(MIXED);
    assert!(s.text.contains("The papers"));
    assert!(s.html.is_none());
    let names: Vec<&str> = s.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, vec!["report.pdf", "résumé final.txt", "bashrc", "Minutes.eml"]);
    let pdf = &s.attachments[0];
    assert_eq!((pdf.mime.as_str(), pdf.size), ("application/pdf", 45));
    assert_eq!(s.attachments[3].mime, "message/rfc822");
    let (name, mime, bytes) = attachment(MIXED, 0).unwrap();
    assert_eq!((name.as_str(), mime.as_str()), ("report.pdf", "application/pdf"));
    assert!(bytes.starts_with(b"%PDF-1.4"));
    assert_eq!(attachment(MIXED, 1).unwrap().2, "résumé".as_bytes());
    // the forwarded message, whole, with its own attachment inside
    let fwd = attachment(MIXED, 3).unwrap().2;
    let inner = show(&fwd);
    assert_eq!(inner.attachments[0].name, "minutes.csv");
    assert!(attachment(MIXED, 4).is_none());
}

#[test]
fn charsets_decoded() {
    let s = show(CHARSETS);
    assert!(s.text.contains("明日の会議は十時からです。"), "{}", s.text);
    assert!(s.text.contains("Привет"), "{}", s.text);
    assert!(s.text.contains("Café – 20 €"), "{}", s.text);
    assert_eq!(decode_header("=?ISO-2022-JP?B?GyRCMnE1RCRON28bKEI=?="), "会議の件");
    assert_eq!(display_name("=?ISO-8859-1?Q?Fran=E7ois?= <francois@example.fr>"), "François");
    assert_eq!(decode_header("plain subject"), "plain subject");
    assert_eq!(decode_header("=?bogus"), "=?bogus");
}

#[test]
fn hostile_html_is_inert() {
    let s = show(HOSTILE);
    let b = body(&s).to_ascii_lowercase();
    for bad in [
        "<script", "onerror", "onload", "onclick", "ontoggle", "javascript:", "vbscript:", "<style", "style=",
        "<form", "<input", "<button", "<iframe", "<object", "<embed", "<video", "<audio", "<svg", "<math",
        "<link", "<base", "<meta", "background=", "srcset=", "ping=", "poster", "formaction", "<noscript",
        "<marquee", "<details", "data:text", "data:image/svg", "<!--", " id=", " class=",
    ] {
        assert!(!b.contains(bad), "{bad} survived: {b}");
    }
    // nothing points anywhere: no image source at all, links only placeholders
    assert!(values(&b, "src").is_empty(), "{b}");
    assert!(values(&b, "href").iter().all(|h| *h == "#"), "{b}");
    let places = values(&b, "data-link");
    assert_eq!(places, (0..s.links.len()).map(|i| i.to_string()).collect::<Vec<_>>(), "{b}");
    // the tracker's name appears only in the titles that show a link's real target
    let mut untitled = b.clone();
    for t in values(&b, "title") {
        untitled = untitled.replace(t, "");
    }
    assert!(!untitled.contains("tracker.example"), "{untitled}");
    // only http and https links are listed, the real target first-hand
    assert_eq!(s.links, vec!["https://real.example/login"]);
    assert_eq!(values(&b, "title"), vec!["https://real.example/login"], "the message's own title is dropped");
    assert!(b.contains("dear customer"));
    assert!(s.blocked >= 4, "{}", s.blocked);
    // the safe text too: the script's code is not shown as text
    assert!(!s.text.contains("fetch("), "{}", s.text);
}

#[test]
fn display_names_dressed_as_other_addresses() {
    assert!(spoofed("support@bank.example", "phish@tracker.example"));
    assert!(spoofed(&display_name("\"PayPal <service@paypal.com>\" <x@evil.example>"), "x@evil.example"));
    assert!(spoofed(&display_name("=?utf-8?q?service=40paypal=2Ecom?= <x@evil.example>"), "x@evil.example"));
    assert!(!spoofed("Bank of Example", "news@bank.example"));
    assert!(!spoofed("News@Bank.example", "news@bank.example"));
    assert!(!spoofed("", "a@b.example"));
    assert!(!spoofed("me @ home", "a@b.example"));
    assert_eq!(display_name(HOSTILE_FROM), "support@bank.example");
}

const HOSTILE_FROM: &str = "\"support@bank.example\" <phish@tracker.example>";

#[test]
fn file_names_stay_in_their_folder() {
    assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
    assert_eq!(safe_file_name("..\\..\\x.exe"), "x.exe");
    assert_eq!(safe_file_name("a\u{0}b\r\n.txt"), "ab.txt");
    assert_eq!(safe_file_name(".."), "attachment");
    assert_eq!(safe_file_name(""), "attachment");
    assert_eq!(safe_file_name("con?:*.txt"), "_con.txt");
    // what Windows would save under another name
    assert_eq!(safe_file_name("a.exe."), "a.exe");
    assert_eq!(safe_file_name("a.exe "), "a.exe");
    assert_eq!(safe_file_name("a.exe . . "), "a.exe");
    assert_eq!(extension(&safe_file_name("a.exe.")), "exe");
    for (n, want) in [("CON.txt", "_CON.txt"), ("nul", "_nul"), ("Com1.log", "_Com1.log"), ("LPT9", "_LPT9"), ("aux .tar.gz", "_aux .tar.gz")] {
        assert_eq!(safe_file_name(n), want);
    }
    for n in ["COM0.txt", "COM10", "console.txt", "LPT.txt"] {
        assert_eq!(safe_file_name(n), n);
    }
    assert_eq!(safe_file_name(". . ."), "attachment");
    assert_eq!(safe_file_name(&"a".repeat(500)).len(), 120);
}

#[test]
fn names_cannot_hide_their_extension() {
    // a right-to-left override shows "invoice\u{202e}fdp.exe" as "invoiceexe.pdf"
    assert_eq!(safe_file_name("invoice\u{202e}fdp.exe"), "invoicefdp.exe");
    assert_eq!(extension(&safe_file_name("invoice\u{202e}fdp.exe")), "exe");
    for c in ['\u{200b}', '\u{200c}', '\u{200d}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202d}', '\u{2066}', '\u{2069}', '\u{feff}', '\u{ad}'] {
        assert_eq!(safe_file_name(&format!("a{c}b.txt")), "ab.txt", "{:x}", c as u32);
    }
    assert_eq!(safe_file_name("résumé 履歴書.pdf"), "résumé 履歴書.pdf");
    assert_eq!((extension("archive.tar.gz"), extension(".bashrc"), extension("noext")), ("gz".into(), String::new(), String::new()));
    // as an attachment the real extension is listed apart from the name
    let raw = "From: a@b.example\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nhi\r\n--x\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename*=utf-8''invoice%E2%80%AEfdp.exe\r\n\r\nMZ\r\n--x--\r\n";
    let s = show(raw.as_bytes());
    assert_eq!((s.attachments[0].name.as_str(), s.attachments[0].ext.as_str()), ("invoicefdp.exe", "exe"));
    assert_eq!(attachment(raw.as_bytes(), 0).unwrap().0, "invoicefdp.exe");
    assert_eq!(display_name("\"Bank\u{202e}\" <a@b.example>"), "Bank");
}

fn nested(depth: usize) -> Vec<u8> {
    let mut m = String::from("From: a@b.example\r\nSubject: deep\r\nMIME-Version: 1.0\r\n");
    for i in 0..depth {
        m.push_str(&format!("Content-Type: multipart/mixed; boundary=\"b{i}\"\r\n\r\n--b{i}\r\n"));
    }
    m.push_str("Content-Type: text/plain\r\n\r\nbottom\r\n");
    for i in (0..depth).rev() {
        m.push_str(&format!("--b{i}--\r\n"));
    }
    m.into_bytes()
}

// on a thread with a small stack, as the app's command threads have: no
// message may overflow it
fn small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(1 << 20).spawn(f).unwrap().join().expect("no overflow")
}

#[test]
fn nested_multipart_bombs_are_shown_as_text() {
    let s = small_stack(|| show(&nested(20_000)));
    assert!(s.note.as_deref().unwrap_or_default().contains("parts"), "{s:?}");
    assert!(s.attachments.is_empty() && s.html.is_none());
    // a modest depth is shown as it is
    let s = show(&nested(50));
    assert_eq!(s.text.trim(), "bottom");
    assert_eq!(s.note, None);
}

#[test]
fn wide_multipart_bombs_are_shown_as_text() {
    let mut m = String::from("From: a@b.example\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n");
    for _ in 0..5000 {
        m.push_str("--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=a\r\n\r\nA\r\n");
    }
    m.push_str("--x--\r\n");
    let s = show(m.as_bytes());
    assert!(s.attachments.is_empty() && s.note.is_some());
    assert!(attachment(m.as_bytes(), 0).is_none());
}

#[test]
fn deeply_nested_html_is_shown_as_text() {
    // the HTML parser's work grows with the square of the nesting: past
    // MOST_TAGS a message is shown as text, which reads it in one pass
    let deep = format!(
        "From: a@b.example\r\nContent-Type: text/html\r\n\r\n{}deep down{}",
        "<div><span>".repeat(200_000),
        "</span></div>".repeat(200_000)
    );
    let s = small_stack(move || show(deep.as_bytes()));
    assert!(s.html.is_none());
    assert!(s.note.as_deref().unwrap_or_default().contains("as text"), "{s:?}");
    assert!(s.text.contains("deep down"));
    // a long newsletter of ordinary tables is shown
    let table = format!(
        "From: a@b.example\r\nContent-Type: text/html\r\n\r\n<table>{}</table>",
        "<tr><td>a</td><td><b>b</b></td></tr>".repeat(3_000)
    );
    assert!(show(table.as_bytes()).html.is_some());
}

#[test]
fn many_links_are_capped() {
    let html = format!("From: a@b.example\r\nContent-Type: text/html\r\n\r\n{}", "<a href=\"https://a.example/\">a</a>".repeat(2000));
    assert_eq!(show(html.as_bytes()).links.len(), MOST_LINKS);
}

#[test]
fn composed_with_attachments_reads_back() {
    let files = vec![
        Attached { name: "notes.txt".into(), mime: mime_for("notes.txt").into(), bytes: b"line one\r\n".to_vec() },
        Attached { name: "../photo é.png".into(), mime: mime_for("photo.PNG").into(), bytes: PIXEL.to_vec() },
        Attached { name: "big.bin".into(), mime: mime_for("big.bin").into(), bytes: (0..1_000_000u32).map(|i| i as u8).collect() },
    ];
    let raw = compose("ann@commonty.org", &to("bob@commonty.org"), "Fotos für dich", 1_700_000_000, "Hallo Bob", &files, &[], &called("abc")).unwrap();
    let text = String::from_utf8_lossy(&raw);
    assert!(text.contains("Message-ID: <abc@commonty>"), "{text}");
    assert!(!text.contains("Subject: Fotos für"), "the subject is encoded");
    let s = show(&raw);
    assert_eq!(s.text.trim(), "Hallo Bob");
    let listed: Vec<(&str, &str, u64)> = s.attachments.iter().map(|a| (a.name.as_str(), a.mime.as_str(), a.size)).collect();
    assert_eq!(
        listed,
        vec![("notes.txt", "text/plain", 10), ("photo é.png", "image/png", PIXEL.len() as u64), ("big.bin", "application/octet-stream", 1_000_000)]
    );
    for (i, f) in files.iter().enumerate() {
        assert_eq!(attachment(&raw, i).unwrap().2, f.bytes);
    }
    let m = MessageParser::default().parse(&raw).unwrap();
    assert_eq!(m.subject(), Some("Fotos für dich"));
    assert!(fits(&files, "Hallo Bob"));
}

#[test]
fn oversized_attachments_refused() {
    let big = Attached { name: "big".into(), mime: "application/octet-stream".into(), bytes: vec![1u8; 19 << 20] };
    assert!(!fits(std::slice::from_ref(&big), ""));
    let err = compose("a@commonty.org", &to("b@commonty.org"), "x", 0, "", &[big], &[], &called("i")).unwrap_err();
    assert!(err.contains("25 MB"), "{err}");
    let ok = Attached { name: "ok".into(), mime: "application/octet-stream".into(), bytes: vec![1u8; 18 << 20] };
    assert!(fits(std::slice::from_ref(&ok), "hello"));
    assert!(compose("a@commonty.org", &to("b@commonty.org"), "x", 0, "hello", &[ok], &[], &called("i")).unwrap().len() <= MOST);
    assert!(compose("a@commonty.org", &to("b@commonty.org"), "x\r\nBcc: c@d", 0, "", &[], &[], &called("i")).is_err());
}

#[test]
fn not_mime_at_all() {
    let s = show(b"\xff\xfe\x00garbage without headers");
    assert!(s.html.is_none() && s.attachments.is_empty());
    assert_eq!(text_of(b"Subject: x\r\n\r\nhello there"), "hello there");
}

#[test]
fn text_mail_links_in_order() {
    let text = "See https://a.example/x. Or (http://b.example/y?q=1), not ftp://c, \"https://d.example/'z'\" and http:// alone.";
    assert_eq!(text_links(text), vec!["https://a.example/x", "http://b.example/y?q=1", "https://d.example/"]);
    let s = show(b"Subject: x\r\nContent-Type: text/plain\r\n\r\nGo to https://e.example/p now");
    assert_eq!(s.links, vec!["https://e.example/p"]);
}

// the page draws only these parts, and asks to open a link by its place:
// every link part's text is exactly the link that place opens, and the parts
// are the whole text, whatever separates them (a quote or Unicode space
// inside what looks like a URL included)
#[test]
fn text_parts_are_the_links_exactly() {
    let text = "a https://x.example/a\u{2003}https://evil.example b \
                https://y.example/p\u{00a0}q c https://z.example/\"https://evil.example/ \
                d https://w.example/\u{feff}https://evil.example e (https://v.example/v).";
    let (parts, links) = text_parts(text);
    assert_eq!(parts.iter().map(|p| p.text.as_str()).collect::<String>(), text);
    let mut n = 0;
    for p in &parts {
        if let Some(i) = p.link {
            assert_eq!(i, n, "in order");
            assert_eq!(p.text, links[i], "the part shown is the link opened");
            n += 1;
        } else {
            assert!(!p.text.contains("http"), "a plain part holds no link: {:?}", p.text);
        }
    }
    assert_eq!(n, links.len());
    assert_eq!(&links[..3], ["https://x.example/a", "https://evil.example", "https://y.example/p"]);
}

// what the window is shown and what openLink opens come from one show() of
// the message: the part drawn at a place is the link opened for that place
#[test]
fn the_link_shown_is_the_link_opened() {
    let raw = "Subject: x\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nPay at https://bank.example/pay\u{2003}https://evil.example/x or \"https://a.example/\"q\r\n";
    let shown = show(raw.as_bytes());
    let opened = show(raw.as_bytes()).links;
    let drawn: Vec<(usize, &str)> = shown.parts.iter().filter_map(|p| Some((p.link?, p.text.as_str()))).collect();
    assert_eq!(drawn.len(), opened.len());
    for (i, text) in drawn {
        assert_eq!(text, opened[i]);
    }
    assert_eq!(opened, vec!["https://bank.example/pay", "https://evil.example/x", "https://a.example/"]);
}

// SHA-256, for the script's hash the content policies name (no crate for
// one test)
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
        0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
        0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
        0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut m = data.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in m.chunks(64) {
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(block.chunks(4)) {
            *word = u32::from_be_bytes(bytes.try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for (k, wi) in K.iter().zip(w) {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(*k).wrapping_add(wi);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

#[test]
fn the_policies_allow_the_apps_script_by_its_hash() {
    assert_eq!(&base64(&sha256(b"abc"))[..12], "ungWv48Bz+pB");
    assert_eq!(FRAME_SCRIPT_HASH, format!("'sha256-{}'", base64(&sha256(FRAME_SCRIPT.as_bytes()))));
    let script = FRAME_POLICY.split(';').map(str::trim).find(|d| d.starts_with("script-src")).unwrap();
    assert_eq!(script, format!("script-src {FRAME_SCRIPT_HASH}"), "the frame allows that script alone");
    assert!(FRAME_POLICY.starts_with("default-src 'none';"));
    // the window's policy, which the frame inherits, names it too
    assert_eq!(crate::audit::expected_csp(&serde_json::json!({})).unwrap().matches(FRAME_SCRIPT_HASH).count(), 1);
}

// the names of every attribute in cleaned HTML
fn attribute_names(html: &str) -> Vec<String> {
    let mut names = vec![];
    for tag in html.split('<').skip(1) {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let mut rest = tag.split_once(char::is_whitespace).map(|(_, r)| r).unwrap_or("");
        while let Some(eq) = rest.find("=\"") {
            names.push(rest[..eq].trim().to_ascii_lowercase());
            let after = &rest[eq + 2..];
            rest = &after[after.find('"').map(|i| i + 1).unwrap_or(after.len())..];
        }
    }
    names
}

// the frame's document holds one script, the app's, in its head: whatever a
// message writes, its own scripts, event handlers and javascript: links are
// gone, and it cannot write a link's place
#[test]
fn a_message_never_brings_a_script() {
    let payloads = [
        "<script>parent.postMessage({link:0},'*')</script>",
        "<SCRIPT SRC=http://x.example/x.js></SCRIPT>",
        "<scr<script>ipt>parent.postMessage({link:0},'*')</scr</script>ipt>",
        "<script/x>alert(1)</script>",
        "<script>document.addEventListener(\"click\",function(e){var a=e.target instanceof Element?e.target.closest(\"a\"):null;if(!a)return;e.preventDefault();var n=a.getAttribute(\"data-link\");if(n!==null)parent.postMessage({link:Number(n)},\"*\")},true);</script>",
        "<svg><script>alert(1)</script></svg>",
        "<math><mtext><table><mglyph><style><img src=x onerror=alert(1)>",
        "<noscript><p title=\"</noscript><script>alert(1)</script>\">",
        "<template><script>alert(1)</script></template>",
        "<a href=\"https://ok.example/\" onclick=\"parent.postMessage({link:0},'*')\" onmouseover=\"x()\">ok</a>",
        "<img src=x onerror=alert(1)><body onload=alert(1)><table><tr><td onmouseover=1>c</td></tr></table>",
        "<div onpointerdown=\"1\"><p OnClIcK=\"1\">p</p></div><details open ontoggle=alert(1)><summary>s</summary></details>",
        "<a href=\"javascript:parent.postMessage({link:0},'*')\">a</a><a href=\"  JaVaScRiPt:alert(1)\">b</a>",
        "<a href=\"jav&#x09;ascript:alert(1)\">c</a><a href=\"&#106;avascript:alert(1)\">d</a><img src=\"javascript:alert(1)\">",
        "<a href=\"data:text/html,<script>alert(1)</script>\">e</a><iframe srcdoc=\"<script>alert(1)</script>\"></iframe>",
        "<object data=\"javascript:alert(1)\"></object><embed src=\"javascript:alert(1)\">",
        "<meta http-equiv=\"refresh\" content=\"0;url=javascript:alert(1)\"><base href=\"javascript:alert(1)//\">",
        "<form><button formaction=\"javascript:alert(1)\">b</button></form><isindex action=javascript:alert(1) type=image>",
        "<a href=\"https://ok.example/\" data-link=\"7\" data-x=\"1\">ok</a><span data-link=\"0\">s</span>",
    ];
    for p in payloads {
        let raw = format!("From: x@example.com\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>hi</p>{p}\r\n");
        let s = show(raw.as_bytes());
        let html = s.html.as_deref().expect("html shown");
        let b = body(&s).to_ascii_lowercase();
        assert_eq!(html.matches("<script").count(), 1, "{p}: {html}");
        assert!(html.contains(&format!("<script>{FRAME_SCRIPT}</script></head><body>")), "{p}: {html}");
        for bad in ["<script", "javascript:", "srcdoc", "<iframe", "<object", "<embed", "<meta", "<base", "<form", "<svg", "<math"] {
            assert!(!b.contains(bad), "{p}: {bad} survived: {b}");
        }
        let names = attribute_names(body(&s));
        assert!(names.iter().all(|n| !n.starts_with("on")), "{p}: an event handler survived: {names:?}");
        // a link's place is the app's alone: one per link kept
        assert_eq!(values(body(&s), "data-link"), (0..s.links.len()).map(|i| i.to_string()).collect::<Vec<_>>(), "{p}");
        assert!(names.iter().filter(|n| n.starts_with("data-")).all(|n| n == "data-link"), "{p}: {names:?}");
        assert!(s.links.iter().all(|l| l == "https://ok.example/"), "{p}: {:?}", s.links);
    }
}

fn cat() -> Picture {
    let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &128u32.to_be_bytes(), &128u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    Picture { name: "größe_cat".into(), png }
}

// the text stays words for programs that show text, the picture is in the
// message itself, and it is no attachment
#[test]
fn a_persons_own_emoji_goes_inside_the_message() {
    let body = "Hi  <you> :größe_cat:\nx:größe_cat: 10:30:45 http://a.example/:größe_cat:\n> :größe_cat:";
    let file = Attached { name: "a.txt".into(), mime: "text/plain".into(), bytes: b"x".to_vec() };
    for files in [vec![], vec![file]] {
        let raw = compose("a@commonty.org", &to("b@commonty.org"), "x", 0, body, &files, &[cat()], &called("i")).unwrap();
        let m = parse(&raw).unwrap();
        assert_eq!(m.body_text(0).unwrap().replace("\r\n", "\n").trim_end(), body);
        let html = m.body_html(0).unwrap();
        assert_eq!(html.matches("<img src=\"cid:").count(), 1, "{html}");
        assert!(html.contains("Hi&nbsp; &lt;you&gt; ") && html.contains("alt=\":größe_cat:\""), "{html}");
        // as another program reads it: the HTML asks for a part that is there
        let elsewhere = String::from_utf8_lossy(&raw).replace("<i@commonty>", "<i@else.example>");
        let other = show(elsewhere.as_bytes());
        assert!(other.html.unwrap().contains("src=\"data:image/png;base64,") && other.blocked == 0 && other.attachments.len() == files.len() && other.emoji.is_empty());
        // here: text, with the picture in its line
        let shown = show(&raw);
        assert!(shown.html.is_none() && shown.emoji.len() == 1 && shown.emoji[0].starts_with("data:image/png;base64,"));
        assert_eq!(shown.parts.iter().filter(|p| p.emoji == Some(0)).map(|p| p.text.as_str()).collect::<Vec<_>>(), [":größe_cat:"]);
        assert_eq!(shown.parts.iter().map(|p| p.text.as_str()).collect::<String>().replace("\r\n", "\n").trim_end(), body);
        assert_eq!((shown.links.len(), shown.attachments.len(), count_attachments(&raw) as usize), (1, files.len(), files.len()));
        if !files.is_empty() { assert_eq!(attachment(&raw, shown.attachments[0].index).unwrap().2, b"x"); }
    }
}

#[test]
fn a_mail_without_emoji_is_plain_text_as_before() {
    let raw = compose("a@commonty.org", &to("b@commonty.org"), "x", 0, "at 10:30: :nobody:", &[], &[], &called("i")).unwrap();
    let said = String::from_utf8(raw.clone()).unwrap();
    assert!(!said.contains("multipart") && !said.contains("text/html"), "{said}");
    let shown = show(&raw);
    assert!(shown.emoji.is_empty() && shown.parts.iter().all(|p| p.emoji.is_none()));
}

#[test]
fn names_between_colons_are_found_by_one_rule() {
    let of = |t: &str| with_emoji(t, &["cat", "30"]).0.iter().map(|p| format!("{}{}", p.text, p.emoji.map_or(String::new(), |i| format!("={i}")))).collect::<Vec<_>>().join("|");
    for (text, parts) in [("", ""), (":cat:", ":cat:=0"), (":cat::cat:!", ":cat:=0|:cat:=0|!"), ("a :dog:cat: b", "a :dog:cat: b"), (":x :cat:", ":x |:cat:=0"), ("at 10:30:45", "at 10:30:45"), ("(:30:)", "(|:30:=1|)"), (":cat", ":cat"), ("> :cat:\n:cat:", "> :cat:\n|:cat:=0"), ("::cat::", ":|:cat:=0|:"), ("> see http://a.example :cat:\nhttp://b.example/:cat: :cat:", "> see |http://a.example| :cat:\n|http://b.example/:cat|: |:cat:=0")] {
        assert_eq!(of(text), parts, "{text}");
    }
}

fn called(id: &str) -> Called {
    Called { id: format!("{id}{WRITTEN_HERE}"), ..Called::default() }
}

#[test]
fn an_answer_names_the_conversation_it_is_in() {
    let theirs = b"From: Dan <dan@example.net>\r\nReply-To: Desk <desk@example.net>\r\nMessage-ID: <c@example.net>\r\nReferences: <a@commonty.org>\r\n <b@example.net>\r\nSubject: Re: Hi\r\n\r\nYes";
    assert_eq!(after(theirs), ["a@commonty.org", "b@example.net", "c@example.net"]);
    assert_eq!(answer_to(theirs), ["desk@example.net"]);
    assert_eq!(answer_to(b"From: Dan <Dan@example.net>\r\n\r\nx"), ["dan@example.net"]);
    let id = "0123456789abcdef0123456789abcdef".to_string();
    let mine = Called { id: "d@commonty.org".into(), after: after(theirs), outside: vec![(id.clone(), "dan@example.net".into())] };
    let raw = compose("ann@commonty.org", &to("dan@example.net"), "Re: Hi", 0, "Caf\u{e9}\n.\n", &[], &[], &mine).unwrap();
    let text = String::from_utf8(raw.clone()).unwrap();
    assert!(text.contains("Message-ID: <d@commonty.org>\r\n") && text.contains("In-Reply-To: <c@example.net>\r\n"), "{text}");
    assert_eq!(after(&raw), ["a@commonty.org", "b@example.net", "c@example.net", "d@commonty.org"]);
    assert_eq!(outside(&raw), [(id, "dan@example.net".to_string())]);
    // as a relay takes it: plain lines, each ended by both signs
    assert!(raw.is_ascii() && !text.replace("\r\n", "").contains(['\r', '\n']), "{text}");
    // a long one keeps its first and its newest
    let long = format!("Message-ID: <last@x>\r\nReferences: {}\r\n\r\n", (0..60).map(|i| format!("<{i}@x>")).collect::<Vec<_>>().join("\r\n "));
    let kept = after(long.as_bytes());
    assert_eq!((kept.len(), kept[0].as_str(), kept[19].as_str()), (20, "0@x", "last@x"));
}

#[test]
fn a_mailing_says_where_it_is_left() {
    let of = |header: &str, body: &str| {
        let raw = format!("From: Shop <news@shop.example>\r\n{header}Content-Type: text/html\r\n\r\n{body}");
        let s = show(raw.as_bytes());
        // opened by its place, as every link of a message
        s.unsubscribe.map(|i| link(raw.as_bytes(), i).unwrap())
    };
    let body = "<a href=\"https://shop.example/a\">Look</a>";
    let left = |header: &str| of(header, body);
    assert_eq!(left("List-Unsubscribe: <mailto:off@shop.example?subject=x>, <https://shop.example/off?u=1&t=2>\r\n").as_deref(), Some("https://shop.example/off?u=1&t=2"));
    assert_eq!(left("List-Unsubscribe: <mailto:off@shop.example>,\r\n <https://shop.example/off/a-long\r\n -way>\r\n").as_deref(), Some("https://shop.example/off/a-long-way"));
    // nothing but an address to write to, nothing at all, and what is no web address
    for none in ["", "List-Unsubscribe: <mailto:off@shop.example>\r\n", "List-Unsubscribe: https://shop.example/off\r\n", "List-Unsubscribe: <javascript:alert(1)>, <file:///etc/passwd>\r\n", "List-Unsubscribe: <https://>\r\n", "List-Unsubscribe: <x https://shop.example/off>\r\n", "List-Unsubscribe: <https://shop.example/\"onclick=x>\r\n", "List-Unsubscribe:\r\n"] {
        assert_eq!(left(none), None, "{none}");
    }
    assert_eq!(left(&format!("List-Unsubscribe: <https://shop.example/{}>\r\n", "a".repeat(3000))), None);
    // the message's own links keep their places
    let raw = format!("List-Unsubscribe: <https://shop.example/off>\r\nContent-Type: text/html\r\n\r\n{body}");
    assert_eq!(show(raw.as_bytes()).links, ["https://shop.example/a", "https://shop.example/off"]);
}

#[test]
fn a_mailing_says_the_mail_it_is_left_by() {
    let left = |header: &str| show(format!("From: Shop <news@shop.example>\r\nList-Unsubscribe: {header}\r\n\r\nNews").as_bytes()).unsubscribe_mail;
    let mail = |to: &str, subject: &str, body: &str| Some(LeaveMail { to: to.into(), subject: subject.into(), body: body.into() });
    assert_eq!(left("<mailto:off@shop.example>"), mail("off@shop.example", "", ""));
    assert_eq!(left("<MAILTO:off%2Bann@shop.example?Subject=leave%20caf%C3%A9&body=a%0D%0Ab&cc=eve@else.example&bcc=x@y.example>"), mail("off+ann@shop.example", "leave café", "a\nb"));
    assert_eq!(left("<mailto:off@shop.example?subject=a-long\r\n -one>"), mail("off@shop.example", "a-long-one", ""));
    // a page is the shorter way
    assert_eq!(left("<mailto:off@shop.example>, <https://shop.example/off>"), None);
    // several people, no address, another field's line smuggled in, no text, too long
    for none in ["<mailto:a@shop.example,b@shop.example>", "<mailto:a@shop.example%2Cb@shop.example>", "<mailto:off>", "<mailto:>", "<mailto:off@local>", "<mailto:off@shop.example%0D%0ABcc:x>", "<mailto:off@shop.example?subject=a%0D%0ABcc:x@y.example>", "<mailto:off@shop.example?body=%00>", "<mailto:off@shop.example?subject=%FF>", "mailto:off@shop.example", "<tel:off@shop.example>"] {
        assert_eq!(left(none), None, "{none}");
    }
    assert_eq!(left(&format!("<mailto:off@shop.example?subject={}>", "a".repeat(3000))), None);
}

fn html_mail(body: &str) -> Vec<u8> {
    format!("From: Shop <news@shop.example>\r\nContent-Type: text/html\r\n\r\n{body}").into_bytes()
}

#[test]
fn pictures_from_elsewhere_are_named_and_only_the_fetched_are_drawn() {
    let raw = html_mail("<p>Hi</p><img src=\"http://a.example/one.png?u=1&amp;v=2#x\"><img src=\"HTTPS://a.example/two words.png\"><img src=\"//a.example/three\"><img src=\"http://a.example/one.png?u=1&amp;v=2\">\
        <img src=\"cid:none\"><img src=\"four.png\"><img src=\"data:image/svg+xml,x\"><img src=\"ftp://a.example/x\"><img src=\"https://\"><a href=\"https://a.example/\">a</a>");
    let s = show(&raw);
    assert_eq!(s.remote, ["https://a.example/one.png?u=1&v=2", "https://a.example/two%20words.png", "https://a.example/three"]);
    let bare = s.html.unwrap();
    // (an address of another kind than these is dropped before it is counted)
    assert!(!bare.contains("<img src"), "{bare}");
    let none = s.blocked;
    let dot = picture(b"GIF89a\x01\x00\x01\x00rest").unwrap();
    let came = HashMap::from([("https://a.example/one.png?u=1&v=2".to_string(), dot.clone()), ("https://never.example/".to_string(), "data:text/html,x".to_string())]);
    let s = show_with(&raw, &came);
    let html = s.html.unwrap();
    assert_eq!((s.blocked, html.matches(&format!("src=\"{dot}\"")).count(), html.matches("<img src=").count()), (none - 2, 2, 2), "{html}");
    assert!(html.contains("data-link=\"0\"") && !html.contains("text/html,x") && !html.contains("#m"), "{html}");
}

// one picture shown any number of times: the page has an end all the same
#[test]
fn a_picture_shown_often_is_counted_each_time() {
    let mut big = b"GIF89a\x01\x00\x01\x00".to_vec();
    big.resize(1 << 20, 7);
    let boundary = "Content-Type: multipart/related; boundary=b\r\n\r\n--b\r\nContent-Type: text/html\r\n\r\n";
    let raw = format!("{boundary}{}\r\n--b\r\nContent-Type: image/gif\r\nContent-ID: <p>\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--b--\r\n", "<img src=\"cid:p\">".repeat(5000), base64(&big));
    let s = show(raw.as_bytes());
    let html = s.html.expect("shown as it is");
    let shown = html.matches("src=\"data:").count();
    assert_eq!(shown, MOST_PLACED / picture(&big).unwrap().len());
    assert_eq!(s.blocked, 5000 - shown);
    assert!(html.len() < MOST_PLACED + (1 << 20));
}

#[test]
fn a_fetched_picture_is_one_by_its_bytes_and_of_a_size_to_draw() {
    let png = |w: u32, h: u32| [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &w.to_be_bytes(), &h.to_be_bytes(), b"\x08\x06"].concat();
    assert!(picture(&png(600, 400)).unwrap().starts_with("data:image/png;base64,"));
    let jpeg = |w: u16, h: u16| [&b"\xff\xd8\xff\xe0\x00\x04ab\xff\xff\xc2\x00\x11\x08"[..], &h.to_be_bytes(), &w.to_be_bytes(), b"\x03"].concat();
    assert_eq!(pixels("image/jpeg", &jpeg(300, 200)), Some((300, 200)));
    assert!(picture(&jpeg(300, 200)).is_some());
    let webp = |kind: &[u8], rest: &[u8]| [&b"RIFF\0\0\0\0WEBP"[..], kind, b"\0\0\0\0", rest].concat();
    assert_eq!(pixels("image/webp", &webp(b"VP8X", b"\0\0\0\0\x2b\x01\0\xc7\0\0")), Some((300, 200)));
    assert_eq!(pixels("image/webp", &webp(b"VP8L", &[0x2f, 0x2b, 0xc1, 0x31, 0])), Some((300, 200)));
    assert_eq!(pixels("image/webp", &webp(b"VP8 ", b"\0\0\0\x9d\x01\x2a\x2c\x01\xc8\0")), Some((300, 200)));
    for no in [png(100_000, 100_000), jpeg(65_000, 65_000), b"\x89PNG\r\n\x1a\n".to_vec(), b"\xff\xd8\xff".to_vec(), b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(), b"\0\0\x01\0\x01\0\x10\x10".to_vec(), vec![]] {
        assert_eq!(picture(&no), None, "{:?}", &no[..no.len().min(8)]);
    }
}

#[test]
fn a_printed_message_is_a_page_that_runs_and_loads_nothing() {
    let html = "From: x@example.com\r\nSubject: s\r\nContent-Type: text/html\r\n\r\n<style>h1{display:none}</style><script>alert(1)</script><p style=\"position:fixed\" onclick=\"x()\">Dear <b>Ann</b></p><img src=\"https://t.example/a.png\"><a href=\"https://a.example/\">here</a><form action=\"https://b.example\"><input></form></main></body></html><h1>Not the subject</h1>";
    let page = print_page("Bill <b>1</b>", &[("From", "Eve <eve@example.com>".into()), ("Attached", "a.pdf".into())], &show(html.as_bytes()));
    assert!(page.contains("<h1>Bill &lt;b&gt;1&lt;/b&gt;</h1><dl><dt>From</dt><dd>Eve &lt;eve@example.com&gt;</dd><dt>Attached</dt><dd>a.pdf</dd></dl><main>"), "{page}");
    assert!(page.contains("Dear <b>Ann</b>") && page.ends_with("</main></body></html>"));
    // the message ends no part of the page, nor styles, runs or fetches
    for (what, times) in [("<main", 1), ("</main>", 1), ("<body>", 1), ("<style>", 1), ("<meta", 2)] {
        assert_eq!(page.matches(what).count(), times, "{what}: {page}");
    }
    for never in ["<script", "onclick", "position:fixed", "t.example", "<form", "<input", "<iframe", "display:none"] {
        assert!(!page.contains(never), "{never}: {page}");
    }
    assert_eq!(PRINT_POLICY.split("; ").nth(2).unwrap(), format!("style-src 'sha256-{}'", base64(&sha256(PRINT_STYLE.as_bytes()))));
    assert!(!PRINT_POLICY.contains("script-src") && !PRINT_POLICY.contains("http") && !PRINT_POLICY.contains("unsafe"));

    let text = print_page("s", &[], &show(b"Subject: s\r\n\r\nOne <two>\r\n  three & https://a.example/\r\n"));
    assert!(text.contains("<main class=\"text\">One &lt;two&gt;") && text.contains("  three &amp; https://a.example/"), "{text}");
}
