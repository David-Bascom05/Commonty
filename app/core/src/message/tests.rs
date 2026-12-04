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

#[test]
fn alternative_shows_html_and_text_with_encoded_headers() {
    let s = show(ALTERNATIVE);
    assert!(s.text.contains("Grüße aus München!"), "{}", s.text);
    let b = body(&s);
    assert!(b.contains("<b>München</b>"), "{b}");
    assert_eq!(s.links, vec!["https://example.org/tickets?a=1&b=2"]);
    // in the frame the link has no target but the placeholder, and the real one as its title
    assert_eq!(values(b, "title"), vec!["https://example.org/tickets?a=1&amp;b=2"]);
    assert!(values(b, "href").iter().all(|h| h.starts_with("#m")));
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
    assert!(values(&b, "href").iter().all(|h| h.starts_with("#m")), "{b}");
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
    let raw = compose("ann@commonty.org", "bob@commonty.org", "Fotos für dich", 1_700_000_000, "Hallo Bob", &files, "abc").unwrap();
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
    let err = compose("a@commonty.org", "b@commonty.org", "x", 0, "", &[big], "i").unwrap_err();
    assert!(err.contains("25 MB"), "{err}");
    let ok = Attached { name: "ok".into(), mime: "application/octet-stream".into(), bytes: vec![1u8; 18 << 20] };
    assert!(fits(std::slice::from_ref(&ok), "hello"));
    assert!(compose("a@commonty.org", "b@commonty.org", "x", 0, "hello", &[ok], "i").unwrap().len() <= MOST);
    assert!(compose("a@commonty.org", "b@commonty.org", "x\r\nBcc: c@d", 0, "", &[], "i").is_err());
}

#[test]
fn not_mime_at_all() {
    let s = show(b"\xff\xfe\x00garbage without headers");
    assert!(s.html.is_none() && s.attachments.is_empty());
    assert_eq!(text_of(b"Subject: x\r\n\r\nhello there"), "hello there");
}

#[test]
fn most_matches_the_sealed_format() {
    assert_eq!(MOST as u64, commonty_mail_core::stream::MOST);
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
