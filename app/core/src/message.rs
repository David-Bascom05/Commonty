//! A message as the inbox shows it (docs/design/email.md, Reading): its MIME
//! parts read on the device (multipart mixed, alternative, related, nested
//! messages; encoded headers and charsets), the text, the HTML cleaned for a
//! sandboxed frame, the links and attachments listed for the person to act
//! on, and member mail written with attachments.
//!
//! HTML is cleaned by ammonia to a short list of tags and attributes: no
//! scripts, styles, forms, frames or event handlers survive. Nothing remote
//! is ever loaded: an image is shown only when it is a part of the message
//! (`cid:`), decoded here and handed over as data; any other image is left
//! out and counted. Links lose their targets in the frame: each carries its
//! place in the message's links (`data-link`, a title shows the real
//! target), and the app's one script in the frame (`FRAME_SCRIPT`) tells the
//! page that place on a click; the app opens the link it parsed, after the
//! person says yes.
use crate::commands::People;
use ammonia::Builder;
use mail_builder::mime::MimePart;
use mail_parser::{Address, MessageParser, MimeHeaders, PartType};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// The largest message, as the mail Worker and the sealed format take it
/// (commonty_mail_core::stream::MOST)
pub const MOST: usize = 25 * 1024 * 1024;
pub const TOO_LARGE: &str = "too large: a message is at most 25 MB, files included, once encoded";
// past these, a message is shown as text only
const MOST_PARTS: usize = 1000;
const MOST_HTML: usize = 4 << 20;
// the HTML parser's work grows with the square of how deep tags nest, and
// they nest at most as deep as there are tags: past this many (a long
// newsletter has a few thousand) the HTML is shown as text
const MOST_TAGS: usize = 20_000;
const MOST_INLINE: usize = 8 << 20;
// its pictures as written into the frame, each time one is shown: a message
// can show one picture any number of times
const MOST_PLACED: usize = 32 << 20;
// addresses of pictures elsewhere, and how large one of them may be drawn
const MOST_REMOTE: usize = 100;
const MOST_PIXELS: u64 = 40_000_000;
// what the window is given of the text at most
const MOST_TEXT: usize = 1 << 20;
const MOST_LINKS: usize = 500;

/// The app's one script in the frame, never the message's: a click on a
/// link is kept in the frame and the page told the link's place
/// (`data-link`); and once the message was clicked the keys go to the frame,
/// so it tells the page which was pressed, for the page's own keys. Nothing
/// else. The page takes both only from the frame, and only a place among the
/// message's links (web/screens/mail/mail.js)
pub const FRAME_SCRIPT: &str = r#"document.addEventListener("click",function(e){var a=e.target instanceof Element?e.target.closest("a"):null;if(!a)return;e.preventDefault();var n=a.getAttribute("data-link");if(n!==null)parent.postMessage({link:Number(n)},"*")},true);document.addEventListener("keydown",function(e){if(e.isTrusted&&!e.ctrlKey&&!e.metaKey&&!e.altKey&&(e.key.length===1&&e.key!==" "||e.key==="Escape"))parent.postMessage({key:e.key},"*")},true);"#;

/// `FRAME_SCRIPT`'s hash, as content policies name it: the frame's policy
/// allows that script alone, and the window's (which a srcdoc frame
/// inherits, so it must allow it too) names it beside its own
pub const FRAME_SCRIPT_HASH: &str = "'sha256-qfasxWdPLw7HDlQ1/Lj03yZLWJYvWdMYSKDweDBz+aQ='";

/// The policy written into the frame's own document, on top of the
/// window's: the app's one script, and nothing but the message's own
/// images, as data
pub const FRAME_POLICY: &str =
    "default-src 'none'; script-src 'sha256-qfasxWdPLw7HDlQ1/Lj03yZLWJYvWdMYSKDweDBz+aQ='; img-src data:; form-action 'none'; base-uri 'none'";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    /// which attachment: what saving names
    pub index: usize,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// the name's real extension, shown on its own so a name cannot hide it
    pub ext: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub text: String,
    /// the frame's whole document, cleaned; none when there is no HTML or it
    /// cannot be shown safely (then `text` is the HTML as text)
    pub html: Option<String>,
    /// the links' real targets, http and https only, in order
    pub links: Vec<String>,
    pub attachments: Vec<Part>,
    /// images and other content from elsewhere, left out
    pub blocked: usize,
    /// where the pictures from elsewhere are, each once: what a press can have
    /// fetched
    #[serde(skip)]
    pub remote: Vec<String>,
    /// why the message is shown other than as sent
    pub note: Option<String>,
    /// a message shown as text, split where its links are: what the page
    /// draws, so it never finds a link of its own (empty with HTML)
    pub parts: Vec<TextPart>,
    /// the pictures of the sender's own emoji in the text, as data URIs: what
    /// a part's `emoji` names
    pub emoji: Vec<String>,
    /// which of `links` a mailing says it is left by: its own header's, that no
    /// text of the message has to show
    pub unsubscribe: Option<usize>,
    /// the mail it is left by, for one that names no web address
    pub unsubscribe_mail: Option<LeaveMail>,
}

/// What a mailing asks to be sent by who leaves it. Shown to the person before
/// it goes: its sender wrote every word
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LeaveMail {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// A piece of a text message: plain, the link `links[link]` (its text is
/// that link exactly), or the picture `emoji[emoji]` (its text is the name,
/// `:cat:`)
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TextPart {
    pub text: String,
    pub link: Option<usize>,
    pub emoji: Option<usize>,
}

fn parse(raw: &[u8]) -> Option<mail_parser::Message<'_>> {
    MessageParser::default().parse(raw)
}

fn cut(mut s: String, most: usize) -> (String, bool) {
    if s.len() <= most {
        return (s, false);
    }
    let mut at = most;
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    s.truncate(at);
    (s, true)
}

/// A header's value with its encoded words (RFC 2047) and charset decoded,
/// on one line: for the summary's subject and From
pub fn decode_header(value: &str) -> String {
    if !value.contains("=?") {
        return value.to_string();
    }
    let raw = format!("Subject: {}\r\n\r\n", value.replace(['\r', '\n'], " "));
    parse(raw.as_bytes())
        .and_then(|m| m.subject().map(str::to_string))
        .unwrap_or_else(|| value.to_string())
}

/// What a message says about itself, for an inbox entry rebuilt from it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Headers {
    pub from: String,
    pub from_address: String,
    pub to: String,
    pub subject: String,
    pub date: String,
}

pub fn headers(raw: &[u8]) -> Headers {
    let Some(m) = parse(raw) else { return Headers::default() };
    let line = |s: &str| plain(s).trim().to_string();
    let address = |a: Option<&Address>| line(a.and_then(Address::first).and_then(|a| a.address()).unwrap_or_default()).to_lowercase();
    let from_address = address(m.from());
    let name = m.from().and_then(Address::first).and_then(|a| a.name()).map(line).unwrap_or_default();
    let from = if name.is_empty() { from_address.clone() } else { format!("{name} <{from_address}>") };
    Headers {
        from,
        from_address,
        to: address(m.to()),
        subject: line(m.subject().unwrap_or_default()),
        date: m.date().map(|d| d.to_rfc822()).unwrap_or_default(),
    }
}

/// Everyone a message names in To, Cc and Bcc: addresses, as they stand there
pub fn people(raw: &[u8]) -> People {
    let Some(m) = parse(raw) else { return People::default() };
    let all = |a: Option<&Address>| -> Vec<String> {
        let each = a.into_iter().flat_map(|a| a.iter()).filter_map(|a| a.address());
        each.map(|a| plain(a).trim().to_lowercase()).filter(|a| !a.is_empty()).take(MOST_PEOPLE).collect()
    };
    People { to: all(m.to()), cc: all(m.cc()), bcc: all(m.bcc()) }
}
/// The most a mail goes to
pub const MOST_PEOPLE: usize = 50;

/// The display name of a From header, decoded; empty when it has none
pub fn display_name(from: &str) -> String {
    let raw = format!("From: {}\r\n\r\n", from.replace(['\r', '\n'], " "));
    let m = parse(raw.as_bytes());
    let name = m
        .as_ref()
        .and_then(|m| m.from())
        .and_then(Address::first)
        .and_then(|a| a.name())
        .map(str::to_string);
    plain(&name.unwrap_or_default()).trim().to_string()
}

fn looks_like_address(s: &str) -> Option<String> {
    s.split(|c: char| c.is_whitespace() || "<>()\"'[],;:".contains(c))
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .find(|w| {
            let mut halves = w.splitn(2, '@');
            matches!((halves.next(), halves.next()), (Some(a), Some(d)) if !a.is_empty() && d.contains('.'))
        })
        .map(str::to_lowercase)
}

/// A display name dressed as an address other than the real one
/// ("support@bank.com" <x@elsewhere.net>): the inbox then shows the real
/// address first
pub fn spoofed(name: &str, address: &str) -> bool {
    looks_like_address(name).is_some_and(|a| a != address.trim().to_lowercase())
}

fn attachment_name(part: &mail_parser::MessagePart, index: usize) -> String {
    let name = part
        .attachment_name()
        .map(str::to_string)
        .or_else(|| part.message().and_then(|m| m.subject()).map(|s| format!("{s}.eml")));
    safe_file_name(&name.unwrap_or_else(|| format!("attachment-{}", index + 1)))
}

// Unicode's format characters (category Cf): bidi overrides and isolates,
// zero-width characters and the like, which make a name read otherwise
// than it is ("invoice\u{202e}fdp.exe" shows as "invoiceexe.pdf")
fn is_format(c: char) -> bool {
    matches!(c as u32,
        0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x890..=0x891 | 0x8E2 | 0x180E
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF
        | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3
        | 0x1D173..=0x1D17A | 0xE0001 | 0xE0020..=0xE007F)
}

/// A name as shown: no control or format characters
pub fn plain(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() && !is_format(*c)).collect()
}

/// The extension a file name really ends in, lower case; empty when none
pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 16 => ext.to_lowercase(),
        _ => String::new(),
    }
}

/// A name a file can be saved under: no folders, no control or format
/// characters, nothing a system would save under another name. What is
/// shown, its extension and where it is saved all come from this one name
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = plain(base)
        .chars()
        .filter(|c| !"<>:\"|?*".contains(*c))
        .take(120)
        .collect();
    // as Windows would save it: no trailing dots or spaces (it drops them,
    // so "x.exe." is saved as x.exe), no leading dots
    let clean = clean
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();
    if clean.is_empty() {
        return "attachment".into();
    }
    // Windows' device names, with any extension, name no file
    let stem = clean.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if device {
        format!("_{clean}")
    } else {
        clean
    }
}

fn mime_of(part: &mail_parser::MessagePart) -> String {
    match part.content_type() {
        Some(ct) => match ct.subtype() {
            Some(sub) => format!("{}/{}", ct.ctype(), sub),
            None => ct.ctype().to_string(),
        },
        None if part.message().is_some() => "message/rfc822".into(),
        None => "application/octet-stream".into(),
    }
    .to_lowercase()
}

// only the image formats a browser decodes plainly, and only when the bytes
// are what they say: never SVG
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// A fetched picture for `show_with`: only bytes that are one of the kinds
/// drawn here, whatever its server calls them, and none that is small to
/// send and vast to draw
pub fn picture(bytes: &[u8]) -> Option<String> {
    let kind = image_type(bytes)?;
    let (w, h) = pixels(kind, bytes)?;
    (u64::from(w) * u64::from(h) <= MOST_PIXELS).then(|| format!("data:{kind};base64,{}", base64(bytes)))
}

// its width and height, as its first bytes say
fn pixels(kind: &str, b: &[u8]) -> Option<(u32, u32)> {
    let be = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let be16 = |i: usize| Some(u32::from(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?)));
    let le = |i: usize| Some(u32::from(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?)));
    let le24 = |i: usize| Some(le(i)? | u32::from(*b.get(i + 2)?) << 16);
    match kind {
        "image/png" => Some((be(16)?, be(20)?)),
        "image/gif" => Some((le(6)?, le(8)?)),
        "image/webp" => match b.get(12..16)? {
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            b"VP8L" => {
                let v = le(21)? | le(23)? << 16;
                Some(((v & 0x3fff) + 1, (v >> 14 & 0x3fff) + 1))
            }
            b"VP8 " => Some((le(26)? & 0x3fff, le(28)? & 0x3fff)),
            _ => None,
        },
        _ => {
            // a JPEG: the frame's header is behind any number of others
            let mut i = 2;
            loop {
                while *b.get(i)? == 0xff && *b.get(i + 1)? == 0xff {
                    i += 1;
                }
                let (mark, len) = ((*b.get(i)? == 0xff).then(|| b.get(i + 1))??, be16(i + 2)? as usize);
                if (0xc0..=0xcf).contains(mark) && ![0xc4, 0xc8, 0xcc].contains(mark) {
                    return Some((be16(i + 7)?, be16(i + 5)?));
                }
                i += 2 + len;
            }
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&#39;")
}

fn cid_key(s: &str) -> String {
    s.trim().trim_start_matches('<').trim_end_matches('>').to_lowercase()
}

struct Cleaned {
    html: String,
    links: Vec<String>,
    blocked: usize,
    remote: Vec<String>,
    used: HashSet<String>,
    /// how much of `html` is pictures
    placed: usize,
}

/// What of a message's pictures goes into the frame, and what does not
#[derive(Default)]
struct Pictures {
    placed: Vec<String>,
    size: usize,
    used: HashSet<String>,
    blocked: usize,
    remote: Vec<String>,
}

// the address a picture elsewhere is asked for at: https, also where the
// message says http
fn picture_address(src: &str) -> Option<String> {
    let lower = src.get(..8.min(src.len())).unwrap_or_default().to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &src[8..]
    } else if lower.starts_with("http://") {
        &src[7..]
    } else {
        src.strip_prefix("//")?
    };
    let rest = rest.split('#').next()?;
    if rest.is_empty() || rest.len() > 4096 || rest.chars().any(char::is_control) {
        return None;
    }
    let mut url = String::from("https://");
    for b in rest.bytes() {
        if b.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&b) { url.push(b as char) } else { url.push_str(&format!("%{b:02X}")) }
    }
    Some(url)
}

/// HTML cleaned for the frame: `images` are the message's own, by content
/// id, as data URIs; `fetched` those from elsewhere, by address
fn clean_html(html: &str, images: &HashMap<String, String>, fetched: &HashMap<String, String>) -> Cleaned {
    let mut nonce = [0u8; 8];
    // the links' placeholders cannot be guessed by the message
    if getrandom::getrandom(&mut nonce).is_err() {
        nonce = [7; 8];
    }
    let marker = format!("#m{}-", nonce.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let links = Arc::new(Mutex::new(Vec::<String>::new()));
    let pictures = Arc::new(Mutex::new(Pictures::default()));
    let (l, p, imgs, came, m) = (links.clone(), pictures.clone(), images.clone(), fetched.clone(), marker.clone());

    let tags: HashSet<&str> = [
        "a", "abbr", "b", "blockquote", "br", "caption", "center", "cite", "code", "col", "colgroup", "dd", "del",
        "div", "dl", "dt", "em", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "ins", "kbd", "li", "mark",
        "ol", "p", "pre", "q", "s", "small", "span", "strike", "strong", "sub", "sup", "table", "tbody", "td",
        "tfoot", "th", "thead", "tr", "tt", "u", "ul",
    ]
    .into_iter()
    .collect();
    let mut attrs: HashMap<&str, HashSet<&str>> = HashMap::new();
    attrs.insert("a", ["href"].into_iter().collect());
    attrs.insert("img", ["src", "alt", "width", "height"].into_iter().collect());
    for t in ["td", "th"] {
        attrs.insert(t, ["colspan", "rowspan", "align", "valign", "width"].into_iter().collect());
    }
    attrs.insert("table", ["width", "border", "cellpadding", "cellspacing", "align"].into_iter().collect());
    for t in ["p", "div", "h1", "h2", "h3", "h4", "h5", "h6"] {
        attrs.insert(t, ["align"].into_iter().collect());
    }
    attrs.insert("ol", ["start"].into_iter().collect());
    // dropped with everything inside them
    let gone: HashSet<&str> = [
        "script", "style", "title", "noscript", "template", "iframe", "frame", "frameset", "object", "embed",
        "applet", "svg", "math", "select", "textarea", "xmp", "noembed", "noframes", "head", "button", "audio",
        "video", "canvas", "map",
    ]
    .into_iter()
    .collect();
    let cleaned = Builder::default()
        .tags(tags)
        .clean_content_tags(gone)
        .generic_attributes(["title", "lang", "dir"].into_iter().collect())
        .tag_attributes(attrs)
        .generic_attribute_prefixes(HashSet::new())
        .url_schemes(["http", "https", "cid"].into_iter().collect())
        .url_relative(ammonia::UrlRelative::PassThrough)
        .link_rel(Some("noopener noreferrer"))
        .strip_comments(true)
        .attribute_filter(move |element, attribute, value| match (element, attribute) {
            // a title of the message's own on a link would hide the real target
            ("a", "title") => None,
            ("a", "href") => {
                let v = value.trim();
                let lower = v.to_ascii_lowercase();
                if !(lower.starts_with("https://") || lower.starts_with("http://")) {
                    return None;
                }
                let mut l = l.lock().unwrap_or_else(|e| e.into_inner());
                if l.len() >= MOST_LINKS {
                    return None;
                }
                l.push(v.to_string());
                Some(Cow::Owned(format!("{m}{}", l.len() - 1)))
            }
            ("img", "src") => {
                let v = value.trim();
                let mut p = p.lock().unwrap_or_else(|e| e.into_inner());
                let own = v.get(..4).filter(|s| s.eq_ignore_ascii_case("cid:")).map(|_| cid_key(&v[4..]));
                let data = match &own {
                    Some(key) => imgs.get(key),
                    None => picture_address(v).and_then(|url| {
                        if p.remote.len() < MOST_REMOTE && !p.remote.contains(&url) {
                            p.remote.push(url.clone());
                        }
                        came.get(&url)
                    }),
                };
                // its place, as a link's: the picture itself comes last
                match data.filter(|d| p.size + d.len() <= MOST_PLACED) {
                    Some(data) => {
                        p.size += data.len();
                        p.placed.push(data.clone());
                        p.used.extend(own);
                        Some(Cow::Owned(format!("{m}p{}", p.placed.len() - 1)))
                    }
                    None => {
                        p.blocked += 1;
                        None
                    }
                }
            }
            _ => Some(Cow::Borrowed(value)),
        })
        .clean(html)
        .to_string();
    let links = links.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // each placeholder written back as the link's place, with its real
    // target as the title; the href only keeps it a link to the eye and
    // the keyboard (FRAME_SCRIPT keeps the click in the frame)
    let mut html = cleaned;
    for (i, target) in links.iter().enumerate().rev() {
        let at = format!("href=\"{marker}{i}\"");
        html = html.replace(&at, &format!("href=\"#\" data-link=\"{i}\" title=\"{}\"", escape(target)));
    }
    let Pictures { placed, size, used, blocked, remote } = std::mem::take(&mut *pictures.lock().unwrap_or_else(|e| e.into_inner()));
    if !placed.is_empty() {
        let mark = format!("{marker}p");
        let mut whole = String::with_capacity(html.len() + size);
        let mut pieces = html.split(mark.as_str());
        whole.push_str(pieces.next().unwrap_or_default());
        for piece in pieces {
            let end = piece.find(|c: char| !c.is_ascii_digit()).unwrap_or(piece.len());
            if let Some(data) = piece[..end].parse::<usize>().ok().and_then(|i| placed.get(i)) {
                whole.push_str(data);
            }
            whole.push_str(&piece[end..]);
        }
        html = whole;
    }
    Cleaned { html, links, blocked, remote, used, placed: size }
}

/// The frame's whole document around a cleaned body: its policy first, then
/// the app's one script
pub fn frame_document(body: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{FRAME_POLICY}\">\
         <meta name=\"referrer\" content=\"no-referrer\"><script>{FRAME_SCRIPT}</script></head><body>{body}</body></html>"
    )
}

/// The one style of a printed message, the app's own
const PRINT_STYLE: &str = "@page{margin:16mm}html{font:11pt/1.45 sans-serif;color:#000;background:#fff}body{margin:0}h1{font-size:15pt;line-height:1.25;margin:0 0 8pt;overflow-wrap:anywhere}dl{margin:0 0 14pt;padding:0 0 10pt;border-bottom:1pt solid #000;display:grid;grid-template-columns:auto 1fr;gap:2pt 10pt;font-size:9.5pt}dt{font-weight:700}dd{margin:0;overflow-wrap:anywhere}h1,dl{break-inside:avoid;break-after:avoid}p,li,blockquote,pre,main{orphans:3;widows:3}h2,h3,h4,h5,h6{break-after:avoid;break-inside:avoid}img{max-width:100%;break-inside:avoid}img:not([height]){height:auto}table{max-width:100%}tr:not(:has(p,div,table,h1,h2,h3,ul,ol)){break-inside:avoid}pre,.text{white-space:pre-wrap;overflow-wrap:anywhere}a{color:inherit}.own{height:1.4em;vertical-align:-0.3em}";

/// The policy of a printed message's page (`print_page`): the pictures written
/// into it and that one style, and no script at all
pub const PRINT_POLICY: &str =
    "default-src 'none'; img-src data:; style-src 'sha256-4x9jOMUED8CQrCrreoU5+11SF72FlQyZ6SAV46QlcsA='; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

/// A message as a page of its own for paper: `heading` (what each line is
/// called, and what it says) under the subject, then what `show` cleaned. No
/// script, and nothing from elsewhere
pub fn print_page(subject: &str, heading: &[(&str, String)], shown: &Shown) -> String {
    let lines: String = heading.iter().map(|(name, said)| format!("<dt>{}</dt><dd>{}</dd>", escape(name), escape(said))).collect();
    let cleaned = shown.html.as_deref().and_then(|h| h.split_once("<body>")).and_then(|(_, b)| b.strip_suffix("</body></html>"));
    let body = match cleaned {
        Some(b) => format!("<main>{b}</main>"),
        None => {
            let said = |p: &TextPart| match p.emoji.and_then(|i| shown.emoji.get(i)) {
                Some(data) => format!("<img class=\"own\" alt=\"{}\" src=\"{}\">", escape(&p.text), escape(data)),
                None => escape(&p.text),
            };
            let text = if shown.parts.is_empty() { escape(&shown.text) } else { shown.parts.iter().map(said).collect() };
            format!("<main class=\"text\">{text}</main>")
        }
    };
    let subject = escape(subject);
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\
         <title>{subject}</title><style>{PRINT_STYLE}</style></head><body><h1>{subject}</h1><dl>{lines}</dl>{body}</body></html>",
        // (a meta cannot say who may frame it)
        PRINT_POLICY.trim_end_matches("; frame-ancestors 'none'")
    )
}

/// The link a click in the frame names, as the app opens it: from the
/// message parsed again, its `index`th link, a web address only
pub fn link(raw: &[u8], index: usize) -> Result<String, String> {
    let link = show(raw).links.get(index).cloned().ok_or("no such link")?;
    let lower = link.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || link.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("only web links open".into());
    }
    Ok(link)
}

/// A text message split at its http and https links, and the links in
/// order: the one rule, here only. A link runs to the next whitespace,
/// quote or angle bracket, less what ends a sentence
pub fn text_parts(text: &str) -> (Vec<TextPart>, Vec<String>) {
    let mut parts = Vec::new();
    let mut links = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(at) = ["http://", "https://"].iter().filter_map(|p| rest.find(p)).min() {
        plain.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .unwrap_or(tail.len());
        let link = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
        if link.len() > link.find("://").map_or(0, |i| i + 3) {
            if !plain.is_empty() {
                parts.push(TextPart { text: std::mem::take(&mut plain), ..TextPart::default() });
            }
            parts.push(TextPart { text: link.to_string(), link: Some(links.len()), emoji: None });
            links.push(link.to_string());
            plain.push_str(&tail[link.len()..end]);
        } else {
            plain.push_str(&tail[..end]);
        }
        rest = &tail[end..];
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        parts.push(TextPart { text: plain, ..TextPart::default() });
    }
    (parts, links)
}

pub fn text_links(text: &str) -> Vec<String> {
    text_parts(text).1
}

// Where a mailing is left (RFC 2369): the first web address in its header. It
// may be folded over several lines, so nothing in it is a space
fn unsubscribe(m: &mail_parser::Message) -> Option<String> {
    let all: String = m.header_raw("List-Unsubscribe")?.chars().filter(|c| !c.is_whitespace()).take(8192).collect();
    let one = |s: &str| s.split_once('>').map(|(link, _)| link.to_string()).filter(|link| link.len() <= 2048 && !link.chars().any(char::is_control) && text_links(link) == [link.as_str()]);
    all.split('<').skip(1).find_map(one)
}

// The first address to write to in the same header (RFC 6068): its subject and
// its text, and no other of its fields. One that is cut would leave nothing,
// so what is too long is none
fn unsubscribe_mail(m: &mail_parser::Message) -> Option<LeaveMail> {
    let all: String = m.header_raw("List-Unsubscribe")?.chars().filter(|c| !c.is_whitespace()).take(8192).collect();
    let one = |s: &str| {
        let (scheme, rest) = s.split_once('>')?.0.split_once(':')?;
        let (to, fields) = rest.split_once('?').unwrap_or((rest, ""));
        let to = unescaped(to)?;
        let (who, domain) = to.split_once('@')?;
        let plain = |s: &str, more: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
        if !scheme.eq_ignore_ascii_case("mailto") || to.len() > 254 || !plain(who, ".!#$%&'*+/=?^_`{|}~-") || !plain(domain, ".-") || !domain.contains('.') {
            return None;
        }
        let mut mail = LeaveMail { to, ..LeaveMail::default() };
        for (name, value) in fields.split('&').filter_map(|f| f.split_once('=')) {
            let value = || unescaped(value).map(|v| v.replace("\r\n", "\n")).filter(|v| v.len() <= 2000);
            if name.eq_ignore_ascii_case("subject") {
                mail.subject = value().filter(|v| !v.chars().any(char::is_control))?;
            } else if name.eq_ignore_ascii_case("body") {
                mail.body = value().filter(|v| !v.chars().any(|c| c.is_control() && c != '\n'))?;
            }
        }
        Some(mail)
    };
    all.split('<').skip(1).find_map(one)
}

// %20 and its like; None when that is no text
fn unescaped(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().filter(|h| h.iter().all(u8::is_ascii_hexdigit));
        match hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()) {
            Some(byte) => { out.push(byte); i += 3; }
            None => { out.push(b[i]); i += 1; }
        }
    }
    String::from_utf8(out).ok()
}

/// What the inbox shows of a message
pub fn show(raw: &[u8]) -> Shown {
    show_with(raw, &HashMap::new())
}

/// The same with pictures from elsewhere, by their addresses in
/// `Shown::remote`, as `picture` made them
pub fn show_with(raw: &[u8], fetched: &HashMap<String, String>) -> Shown {
    let Some(m) = parse(raw) else {
        let (text, cut_off) = cut(String::from_utf8_lossy(raw).into_owned(), MOST_TEXT);
        return Shown {
            text,
            note: cut_off.then(|| "Only the start of this message is shown.".into()),
            ..Shown::default()
        };
    };
    if m.parts.len() > MOST_PARTS {
        let (text, _) = cut(m.body_text(0).map(Cow::into_owned).unwrap_or_default(), MOST_TEXT);
        return Shown {
            text,
            note: Some(format!("This message has more than {MOST_PARTS} parts: only its first text is shown.")),
            ..Shown::default()
        };
    }

    let text: String = (0..m.text_body.len())
        .filter_map(|i| m.body_text(i))
        .collect::<Vec<_>>()
        .join("\n");
    let (text, text_cut) = cut(text, MOST_TEXT);

    // the message's own images, by content id, as data
    let mut images = HashMap::new();
    let mut inline_size = 0;
    for &id in &m.attachments {
        let Some(part) = m.part(id) else { continue };
        let (Some(cid), Some(kind)) = (part.content_id(), image_type(part.contents())) else {
            continue;
        };
        inline_size += part.contents().len();
        if inline_size > MOST_INLINE {
            break;
        }
        images.insert(cid_key(cid), format!("data:{kind};base64,{}", base64(part.contents())));
    }

    // written here with the sender's own emoji: shown as any text of a
    // member is, the pictures in their lines
    let own = own_emoji(&m);
    let has_html = own.is_empty() && m
        .html_body
        .iter()
        .any(|&id| matches!(m.part(id).map(|p| &p.body), Some(PartType::Html(_))));
    let mut shown = Shown { text, ..Shown::default() };
    let mut used = HashSet::new();
    if has_html {
        let html: String = m
            .html_body
            .iter()
            .filter_map(|&id| match &m.part(id)?.body {
                PartType::Html(h) => Some(h.to_string()),
                PartType::Text(t) => Some(format!("<pre>{}</pre>", escape(t))),
                _ => None,
            })
            .collect();
        let tags = html.as_bytes().windows(2).filter(|w| w[0] == b'<' && w[1].is_ascii_alphabetic()).count();
        let c = if tags <= MOST_TAGS && html.len() <= MOST_HTML {
            clean_html(&html, &images, fetched)
        } else {
            Cleaned { html: String::new(), links: vec![], blocked: 0, remote: vec![], used: HashSet::new(), placed: 0 }
        };
        if tags <= MOST_TAGS && c.html.len() - c.placed.min(c.html.len()) <= MOST_HTML {
            shown.html = Some(frame_document(&c.html));
            shown.links = c.links;
            shown.blocked = c.blocked;
            shown.remote = c.remote;
            used = c.used;
        } else {
            shown.note = Some("This message's HTML is too large to show safely: it is shown as text.".into());
        }
    }
    if text_cut && shown.html.is_none() {
        shown.note = Some("Only the start of this message is shown.".into());
    }
    if shown.html.is_none() {
        let names: Vec<&str> = own.iter().map(|(name, _, _)| name.as_str()).collect();
        (shown.parts, shown.links) = with_emoji(&shown.text, &names);
    }
    if let Some(link) = unsubscribe(&m) {
        shown.unsubscribe = Some(shown.links.len());
        shown.links.push(link);
    } else {
        shown.unsubscribe_mail = unsubscribe_mail(&m);
    }
    for (_, cid, data) in own {
        shown.emoji.push(data);
        used.insert(cid);
    }
    // attachments: everything that is not a body part shown, inline images
    // the HTML used left out
    for (index, &id) in m.attachments.iter().enumerate() {
        let Some(part) = m.part(id) else { continue };
        if part.content_id().is_some_and(|c| used.contains(&cid_key(c))) {
            continue;
        }
        let name = attachment_name(part, index);
        shown.attachments.push(Part {
            index,
            ext: extension(&name),
            name,
            mime: mime_of(part),
            size: part.contents().len() as u64,
        });
    }
    shown
}

/// The text search and the spam filter read: the decoded text parts
pub fn text_of(raw: &[u8]) -> String {
    match parse(raw) {
        Some(m) if m.parts.len() <= MOST_PARTS => {
            (0..m.text_body.len()).filter_map(|i| m.body_text(i)).collect::<Vec<_>>().join("\n")
        }
        Some(m) => m.body_text(0).map(Cow::into_owned).unwrap_or_default(),
        None => String::from_utf8_lossy(raw).into_owned(),
    }
}

/// Between a message's text and the names of its files in `searched`
pub const FILES: char = '\u{1c}';

/// What a search looks through: its text, and after `FILES` what its
/// attachments are called
pub fn searched(raw: &[u8]) -> String {
    let mut text = text_of(raw).replace(FILES, " ");
    let Some(m) = parse(raw).filter(|m| m.parts.len() <= MOST_PARTS) else { return text };
    for (i, part) in m.attachments.iter().enumerate().filter_map(|(i, &id)| Some((i, m.part(id)?))) {
        text.push(if i == 0 { FILES } else { '\n' });
        text += &attachment_name(part, i);
    }
    text
}

/// How many attachments a message carries, for the inbox list: images
/// with a content id are taken as the HTML's own and not counted
pub fn count_attachments(raw: &[u8]) -> u32 {
    match parse(raw) {
        Some(m) if m.parts.len() <= MOST_PARTS => m
            .attachments
            .iter()
            .filter_map(|&id| m.part(id))
            .filter(|p| !(p.content_id().is_some() && image_type(p.contents()).is_some()))
            .count() as u32,
        _ => 0,
    }
}

/// One attachment, decoded: its name, type and bytes
pub fn attachment(raw: &[u8], index: usize) -> Option<(String, String, Vec<u8>)> {
    let m = parse(raw)?;
    if m.parts.len() > MOST_PARTS {
        return None;
    }
    let part = m.part(*m.attachments.get(index)?)?;
    Some((attachment_name(part, index), mime_of(part), part.contents().to_vec()))
}

/// Every attachment, by the name it is saved under
pub fn attachments(raw: &[u8]) -> Vec<(String, Vec<u8>)> {
    let Some(m) = parse(raw).filter(|m| m.parts.len() <= MOST_PARTS) else { return Vec::new() };
    let all = m.attachments.iter().enumerate();
    all.filter_map(|(i, at)| m.part(*at).map(|p| (attachment_name(p, i), p.contents().to_vec()))).collect()
}

/// A file attached to member mail
#[derive(Debug, Clone, PartialEq)]
pub struct Attached {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

impl Attached {
    pub fn view(&self, index: usize) -> Part {
        Part {
            index,
            name: self.name.clone(),
            mime: self.mime.clone(),
            size: self.bytes.len() as u64,
            ext: extension(&self.name),
        }
    }
}

/// The type a file is sent as, by its name
pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "txt" => "text/plain",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "zip" => "application/zip",
        "csv" => "text/csv",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "odt" => "application/vnd.oasis.opendocument.text",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
}

/// Room left for files: what a message of `MOST` holds once they are
/// encoded (base64, a third larger) beside the text
pub fn fits(files: &[Attached], body: &str) -> bool {
    let encoded: usize = files.iter().map(|f| f.bytes.len().div_ceil(57) * 78 + 512).sum();
    encoded + body.len() * 3 + 16 * 1024 <= MOST
}

/// One of the sender's own emoji (docs/design/app.md, Emoji): its name, and
/// the small PNG that goes with the message
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub name: String,
    pub png: Vec<u8>,
}

// what tells such a picture's content id, and ends the Message-ID of a mail
// written here. The id holds the name, in hex
const EMOJI_CID: &str = ".emoji@commonty";
pub const WRITTEN_HERE: &str = "@commonty";

// (name, content id, data URI) of each, in a message written here; none of
// any other
fn own_emoji(m: &mail_parser::Message) -> Vec<(String, String, String)> {
    if !m.message_id().is_some_and(|id| id.ends_with(WRITTEN_HERE)) {
        return vec![];
    }
    m.attachments
        .iter()
        .filter_map(|&id| m.part(id))
        .filter_map(|p| {
            let cid = cid_key(p.content_id()?);
            let name = name_in(cid.strip_suffix(EMOJI_CID)?)?;
            let name = crate::emoji::a_name(&name).ok()?;
            crate::emoji::a_picture(p.contents()).then(|| (name, cid, format!("data:image/png;base64,{}", base64(p.contents()))))
        })
        .collect()
}

/// `text_parts`, split also at the names between colons, `:cat:`, that are in
/// `names`: the one rule for sending and showing (the window has the same,
/// screens/mail/mail.js). A name right behind a letter or a number is none,
/// nor is one in a link or a quoted line
pub fn with_emoji(text: &str, names: &[&str]) -> (Vec<TextPart>, Vec<String>) {
    let (parts, links) = text_parts(text);
    if names.is_empty() {
        return (parts, links);
    }
    // whether the line that a part begins in is a quoted one
    let mut quoted = text.starts_with('>');
    let parts = parts.into_iter().flat_map(|p| {
        let was = quoted;
        if let Some((_, last)) = p.text.rsplit_once('\n') {
            quoted = last.starts_with('>');
        }
        if p.link.is_some() { vec![p] } else { named_in(&p.text, names, was) }
    });
    (parts.collect(), links)
}

// `quoted`: the line that it begins in is
fn named_in(text: &str, names: &[&str], quoted: bool) -> Vec<TextPart> {
    let mut parts = Vec::new();
    let mut plain = String::new();
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let quoted = if i == 0 { quoted } else { line.starts_with('>') };
        let mut rest = line;
        let mut before = None;
        while let Some(at) = rest.find(':').filter(|_| !quoted) {
            let (head, tail) = rest.split_at(at);
            let free = !head.chars().next_back().or(before).is_some_and(char::is_alphanumeric);
            plain.push_str(head);
            before = Some(':');
            let end = tail[1..].find(':').map(|e| e + 1);
            let found = end.filter(|_| free).and_then(|e| Some((e, names.iter().position(|n| *n == &tail[1..e])?)));
            let Some((end, which)) = found else {
                plain.push(':');
                rest = &tail[1..];
                continue;
            };
            if !plain.is_empty() {
                parts.push(TextPart { text: std::mem::take(&mut plain), ..TextPart::default() });
            }
            parts.push(TextPart { text: tail[..=end].to_string(), link: None, emoji: Some(which) });
            rest = &tail[end + 1..];
        }
        plain.push_str(rest);
    }
    if !plain.is_empty() {
        parts.push(TextPart { text: plain, ..TextPart::default() });
    }
    parts
}

// the text for programs that show HTML, each emoji a picture of the message's own
fn html_with(body: &str, emoji: &[Picture]) -> String {
    let names: Vec<&str> = emoji.iter().map(|e| e.name.as_str()).collect();
    let said = with_emoji(body, &names).0.into_iter().map(|p| match p.emoji {
        Some(i) => format!("<img src=\"cid:{}\" alt=\"{t}\" title=\"{t}\" width=\"20\" height=\"20\">", emoji_cid(names[i]), t = escape(&p.text)),
        // spaces that HTML would run together, and the ends of lines
        None => escape(&p.text).replace("\r\n", "\n").replace("  ", "&nbsp; ").replace('\n', "<br>\n"),
    });
    format!("<div style=\"font-family:sans-serif\">{}</div>", said.collect::<String>())
}

fn emoji_cid(name: &str) -> String {
    format!("{}{EMOJI_CID}", name.bytes().map(|b| format!("{b:02x}")).collect::<String>())
}

fn name_in(hex: &str) -> Option<String> {
    let bytes = hex.as_bytes().chunks(2).map(|b| u8::from_str_radix(std::str::from_utf8(b).ok()?, 16).ok());
    String::from_utf8(bytes.collect::<Option<Vec<u8>>>()?).ok()
}

/// What a message is called, and what it answers
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Called {
    /// the Message-ID, without its brackets
    pub id: String,
    /// the Message-IDs of the conversation it answers, the one answered last
    pub after: Vec<String>,
    /// in the sender's own copy: who of outside it went to, and under which
    /// id the mail service knows it
    pub outside: Vec<(String, String)>,
}

const OUTSIDE: &str = "X-Commonty-Outside";

/// The same, read from the sender's own copy: ids and addresses
pub fn outside(raw: &[u8]) -> Vec<(String, String)> {
    let Some(m) = parse(raw) else { return vec![] };
    let one = |h: &mail_parser::Header| {
        let (id, to) = h.value().as_text()?.trim().split_once(' ')?;
        (h.name().eq_ignore_ascii_case(OUTSIDE) && id.len() == 32).then(|| (id.to_string(), plain(to).trim().to_string()))
    };
    m.headers().iter().filter_map(one).take(MOST_PEOPLE).collect()
}

/// What an answer to a message names: those it names itself, then its own
pub fn after(raw: &[u8]) -> Vec<String> {
    let Some(m) = parse(raw) else { return vec![] };
    let ids = |v: &mail_parser::HeaderValue| v.as_text_list().map(|l| l.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap_or_default();
    let mut all = ids(m.references());
    all.extend(m.message_id().map(str::to_string));
    all.retain(|id| id.len() <= 250 && id.bytes().all(|b| b.is_ascii_graphic() && !b"<>".contains(&b)));
    // the first, and the newest: as others cut a long conversation
    if all.len() > 20 {
        all.drain(1..all.len() - 19);
    }
    all
}

/// Where its sender wants an answer to go: Reply-To, else From
pub fn answer_to(raw: &[u8]) -> Vec<String> {
    let Some(m) = parse(raw) else { return vec![] };
    let of = |a: Option<&Address>| -> Vec<String> { a.into_iter().flat_map(|a| a.iter()).filter_map(|a| a.address()).map(|a| plain(a).trim().to_lowercase()).filter(|a| !a.is_empty()).take(5).collect() };
    let wanted = of(m.reply_to());
    if wanted.is_empty() { of(m.from()) } else { wanted }
}

/// Mail as sent: plain text, the files attached; headers encoded
/// where they need to be.
/// The sender's own emoji that the text names go inside the message, beside
/// the text a second time as HTML: any mail program shows them
#[allow(clippy::too_many_arguments)]
pub fn compose(
    from: &str,
    people: &People,
    subject: &str,
    date: u64,
    body: &str,
    files: &[Attached],
    emoji: &[Picture],
    called: &Called,
) -> Result<Vec<u8>, String> {
    if subject.chars().any(char::is_control) {
        return Err("the subject is one line".into());
    }
    let mut b = mail_builder::MessageBuilder::new()
        .from(from)
        .subject(subject)
        .date(date)
        .message_id(called.id.as_str());
    if let Some(last) = called.after.last() {
        b = b.in_reply_to(last.as_str()).references(called.after.clone());
    }
    for (id, to) in &called.outside {
        b = b.header(OUTSIDE, mail_builder::headers::raw::Raw::new(format!("{id} {to}")));
    }
    let line = |l: &[String]| l.to_vec();
    if !people.to.is_empty() {
        b = b.to(line(&people.to));
    }
    if !people.cc.is_empty() {
        b = b.cc(line(&people.cc));
    }
    if !people.bcc.is_empty() {
        b = b.bcc(line(&people.bcc));
    }
    if emoji.is_empty() {
        b = b.text_body(body);
        for f in files {
            b = b.attachment(f.mime.as_str(), safe_file_name(&f.name), f.bytes.as_slice());
        }
    } else {
        let mut pictured = vec![MimePart::new("text/html", html_with(body, emoji))];
        pictured.extend(emoji.iter().map(|e| MimePart::new("image/png", e.png.as_slice()).inline().cid(emoji_cid(&e.name))));
        let said = MimePart::new("multipart/alternative", vec![MimePart::new("text/plain", body), MimePart::new("multipart/related", pictured)]);
        b = b.body(if files.is_empty() { said } else {
            let mut all = vec![said];
            all.extend(files.iter().map(|f| MimePart::new(f.mime.as_str(), f.bytes.as_slice()).attachment(safe_file_name(&f.name))));
            MimePart::new("multipart/mixed", all)
        });
    }
    let raw = b.write_to_vec().map_err(|e| e.to_string())?;
    if raw.len() > MOST {
        return Err(TOO_LARGE.into());
    }
    Ok(raw)
}

#[cfg(test)]
mod tests;
