//! What a web link leads to (docs/design/pages.md, Web links): the page's title,
//! a line about it and its picture. It is asked for only when the person says "Show
//! preview", over this device's own connection and from public addresses only
//! (core/web); the site sees this device's address, as when the link is opened.
//! What comes back is text, and a picture drawn anew here from its points: nothing
//! the site sent is ever given to the window
use commonty_web::{begin, get, host_of, resolve, Fetch};
use std::time::Duration;

/// All of it together: the page, its redirects and the picture
pub const WAIT: Duration = Duration::from_secs(15);
// what is said of a page stands at its beginning
const PAGE_MOST: usize = 512 * 1024;
const PICTURE_MOST: usize = 5 * 1024 * 1024;
// as many points as a picture may have: what it takes to open it is known before
const POINTS_MOST: u64 = 16_000_000;
// a picture asked for by its own address: as it may come, and as large as a page shows one
const ALONE_MOST: usize = 15 * 1024 * 1024;
const ALONE: usize = 1600;
// how large it is kept: a card shows it at most half as wide
const WIDE: usize = 480;
const HIGH: usize = 480;
const TITLE_MOST: usize = 200;
const ABOUT_MOST: usize = 300;

#[derive(Debug, PartialEq)]
pub struct Preview {
    pub title: String,
    pub about: String,
    /// a JPEG made here
    pub picture: Option<Vec<u8>>,
}

/// The address a preview is asked at: https, whatever the link says
pub fn at(url: &str) -> Option<String> {
    let rest = url.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &url[8..]).or_else(|| url.get(..7).filter(|s| s.eq_ignore_ascii_case("http://")).map(|_| &url[7..]))?;
    let url = format!("https://{rest}");
    host_of(&url).filter(|h| commonty_web::domain_ok(h)).map(|_| url)
}

pub fn read(f: &dyn Fetch, url: &str) -> Result<Preview, String> {
    let url = at(url).ok_or("Only a website's address has a preview")?;
    let host = host_of(&url).unwrap_or_default();
    let (body, _, to) = begin(f, &url, PAGE_MOST).ok_or_else(|| format!("{host} gave no preview"))?;
    let said = told(&words(&body));
    let picture = said.picture.and_then(|p| resolve(&to, &p)).and_then(|p| get(f, &p, PICTURE_MOST)).and_then(|(b, _)| drawn(&b, WIDE, HIGH));
    let title = said.title.unwrap_or_else(|| short(url["https://".len()..].trim_end_matches('/'), TITLE_MOST));
    Ok(Preview { title, about: said.about.unwrap_or_default(), picture })
}

/// The picture at this address, for a page: what to call it, and a JPEG made here
pub fn picture(f: &dyn Fetch, url: &str) -> Result<(String, Vec<u8>), String> {
    let url = at(url).ok_or("Only a website's address leads to a picture")?;
    let host = host_of(&url).unwrap_or_default();
    let (b, to) = get(f, &url, ALONE_MOST).ok_or_else(|| format!("{host} gave no picture, or one of more than 15 MB"))?;
    let made = drawn(&b, ALONE, ALONE).ok_or("There is no JPEG or PNG picture at that address")?;
    let path = to.split(['?', '#']).next().unwrap_or_default();
    let last = path.splitn(4, '/').nth(3).and_then(|p| p.rsplit('/').next()).unwrap_or_default();
    let last = last.replace("%20", " ");
    let stem: String = last.rsplit_once('.').map_or(last.as_str(), |(s, _)| s).chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' }).take(60).collect();
    Ok((format!("{}.jpg", if stem.trim().is_empty() { "picture" } else { stem.trim() }), made))
}

// the page as text: UTF-8, or Latin where it says so; of another writing nothing is read
fn words(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(t) => t.to_string(),
        // (cut off within a letter)
        Err(e) if e.error_len().is_none() => String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned(),
        Err(_) => {
            let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_ascii_lowercase();
            if head.contains("charset=utf-8") || head.contains("charset=\"utf-8") { String::from_utf8_lossy(b).into_owned() }
            else if head.contains("8859-1") || head.contains("windows-1252") { b.iter().map(|c| char::from(*c)).collect() }
            else { String::new() }
        }
    }
}

#[derive(Default)]
struct Told { title: Option<String>, about: Option<String>, picture: Option<String> }

// what the page says of itself, in its <meta> lines first
fn told(html: &str) -> Told {
    let low = html.to_ascii_lowercase();
    // (of what was said twice, the first; by the name that counts most)
    let mut found: [Option<(usize, String)>; 3] = Default::default();
    let mut put = |which: usize, rank: usize, v: &str| {
        let v = crate::pages_md::unescape(v);
        let v = if which == 2 { v.trim().to_string() } else { short(&v, if which == 0 { TITLE_MOST } else { ABOUT_MOST }) };
        if !v.is_empty() && found[which].as_ref().is_none_or(|(r, _)| rank < *r) { found[which] = Some((rank, v)); }
    };
    let mut i = 0;
    while let Some(n) = low[i..].find('<') {
        i += n + 1;
        let rest = &low[i..];
        if rest.starts_with("!--") {
            let Some(end) = rest.find("-->") else { break };
            i += end;
        } else if let Some(skip) = ["script", "style"].into_iter().find(|t| named(rest, t)) {
            let Some(end) = rest.find(&format!("</{skip}")) else { break };
            i += end;
        } else if named(rest, "title") {
            let Some(from) = rest.find('>') else { break };
            let Some(end) = rest[from..].find("</title") else { break };
            put(0, 9, &html[i + from + 1..i + from + end]);
            i += from + end;
        } else if named(rest, "meta") {
            let (all, end) = attributes(&html[i + 4..]);
            i += 4 + end;
            let of = |k: &str| all.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            let (Some(name), Some(v)) = (of("property").or(of("name")), of("content")) else { continue };
            match name.trim().to_ascii_lowercase().as_str() {
                "og:title" => put(0, 0, v),
                "twitter:title" => put(0, 1, v),
                "og:description" => put(1, 0, v),
                "twitter:description" => put(1, 1, v),
                "description" => put(1, 2, v),
                "og:image" | "og:image:url" => put(2, 1, v),
                "og:image:secure_url" => put(2, 0, v),
                "twitter:image" | "twitter:image:src" => put(2, 2, v),
                _ => {}
            }
        } else if named(rest, "body") { break }
    }
    let [title, about, picture] = found.map(|x| x.map(|(_, v)| v));
    Told { title, about, picture }
}

fn named(rest: &str, tag: &str) -> bool {
    rest.strip_prefix(tag).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/'))
}

// a tag's attributes from behind its name, and where the tag ends
fn attributes(t: &str) -> (Vec<(String, String)>, usize) {
    let (b, mut i, mut out) = (t.as_bytes(), 0, Vec::new());
    while i < b.len() && b[i] != b'>' {
        if b[i].is_ascii_whitespace() || b[i] == b'/' { i += 1; continue; }
        let from = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') { i += 1; }
        let name = t[from..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
        if b.get(i) != Some(&b'=') {
            // (a sign that is no name's: past it)
            if i == from { i += 1; }
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
        let value = match b.get(i) {
            Some(q @ (b'"' | b'\'')) => {
                let from = i + 1;
                i = b[from..].iter().position(|c| c == q).map_or(b.len(), |n| from + n);
                let v = &t[from..i];
                i = (i + 1).min(b.len());
                v
            }
            _ => {
                let from = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' { i += 1; }
                &t[from..i]
            }
        };
        out.push((name, value.to_string()));
    }
    (out, i)
}

/// Said in one line: no signs that are not seen, or that turn the writing round
pub(crate) fn short(t: &str, most: usize) -> String {
    let unseen = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let t = t.chars().map(|c| if unseen(c) { ' ' } else { c }).collect::<String>();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= most { return t; }
    let cut: String = t.chars().take(most - 1).collect();
    format!("{}…", cut.trim_end())
}

// ---- its picture ----

// a JPEG or a PNG opened, made small, and written as a new JPEG; None: not a picture
// that can be shown
fn drawn(b: &[u8], wide: usize, high: usize) -> Option<Vec<u8>> {
    let (rgb, w, h) = if b.starts_with(&[0xff, 0xd8, 0xff]) { jpeg(b)? } else if b.starts_with(b"\x89PNG\r\n\x1a\n") { png(b)? } else { return None };
    // (a point that only counts who looked is no picture)
    if w < 32 || h < 32 { return None; }
    let (small, w, h) = smaller(&rgb, (w, h), (wide, high));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode(&small, w as u32, h as u32, image::ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

fn may(w: u32, h: u32) -> bool { w > 0 && h > 0 && u64::from(w) * u64::from(h) <= POINTS_MOST }

fn jpeg(b: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    use image::ImageDecoder;
    let d = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(b)).ok()?;
    let (w, h) = d.dimensions();
    if !may(w, h) { return None; }
    Some((image::DynamicImage::from_decoder(d).ok()?.to_rgb8().into_raw(), w as usize, h as usize))
}

// what can be seen through stands on white
fn png(b: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    let mut d = png::Decoder::new_with_limits(std::io::Cursor::new(b), png::Limits { bytes: POINTS_MOST as usize * 8 });
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().ok()?;
    let (w, h) = (r.info().width, r.info().height);
    if !may(w, h) { return None; }
    let mut buf = vec![0; r.output_buffer_size()?];
    let one = r.next_frame(&mut buf).ok()?;
    let on_white = |c: u8, a: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
    let rgb: Vec<u8> = match one.color_type {
        png::ColorType::Rgb => { buf.truncate(one.buffer_size()); buf }
        png::ColorType::Rgba => buf[..one.buffer_size()].as_chunks::<4>().0.iter().flat_map(|p| [on_white(p[0], p[3]), on_white(p[1], p[3]), on_white(p[2], p[3])]).collect(),
        png::ColorType::Grayscale => buf[..one.buffer_size()].iter().flat_map(|g| [*g; 3]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..one.buffer_size()].as_chunks::<2>().0.iter().flat_map(|p| [on_white(p[0], p[1]); 3]).collect(),
        png::ColorType::Indexed => return None,
    };
    (rgb.len() == w as usize * h as usize * 3).then_some((rgb, w as usize, h as usize))
}

// each point the mean of those it stands for
fn smaller(rgb: &[u8], (w, h): (usize, usize), (wide, high): (usize, usize)) -> (Vec<u8>, usize, usize) {
    let by = (w as f64 / wide as f64).max(h as f64 / high as f64);
    if by <= 1.0 { return (rgb.to_vec(), w, h); }
    let (nw, nh) = (((w as f64 / by) as usize).max(1), ((h as f64 / by) as usize).max(1));
    let mut out = Vec::with_capacity(nw * nh * 3);
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1));
            let mut sum = [0u64; 3];
            for row in y0..y1 { for p in rgb[(row * w + x0) * 3..(row * w + x1) * 3].as_chunks::<3>().0 { for k in 0..3 { sum[k] += u64::from(p[k]); } } }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    (out, nw, nh)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn drawn_small(b: &[u8]) -> Option<Vec<u8>> { super::drawn(b, WIDE, HIGH) }
    use commonty_web::Fetched;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake(Vec<(String, u16, Option<String>, Vec<u8>)>, Mutex<Vec<String>>);
    impl Fake { fn page(mut self, url: &str, status: u16, to: Option<&str>, body: &[u8]) -> Fake { self.0.push((url.into(), status, to.map(String::from), body.into())); self } }
    impl Fetch for Fake {
        fn get(&self, url: &str, max: usize) -> Result<Fetched, String> {
            self.1.lock().unwrap().push(url.into());
            let p = self.0.iter().find(|p| p.0 == url).ok_or("no route")?;
            Ok(Fetched { status: p.1, location: p.2.clone(), body: p.3[..p.3.len().min(max + 1)].to_vec() })
        }
    }

    fn a_png(w: u32, h: u32, kind: png::ColorType, point: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(kind);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&point.repeat((w * h) as usize)).unwrap();
        out
    }
    fn a_jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode(&[200, 30, 30].repeat((w * h) as usize), w, h, image::ExtendedColorType::Rgb8).unwrap();
        out
    }
    fn seen(b: &[u8]) -> ([u8; 3], usize, usize) { let (p, w, h) = jpeg(b).unwrap(); ([p[0], p[1], p[2]], w, h) }

    #[test]
    fn a_page_says_what_it_is() {
        let html = r#"<!doctype html><head><title>Site: Tiles &amp; more</title><!-- <meta property="og:title" content="no"> -->
            <script>document.write('<meta property="og:title" content="no">')</script>
            <META content='All about&#32;tiles,
              and grout' name=description><meta property="og:title" content="Tiles &amp; &quot;grout&quot;"><meta property="og:image" content="/i.png?a=1&amp;b=2"></head>
            <body><meta property="og:title" content="late">"#;
        let f = Fake::default().page("https://example.com/tiles", 301, Some("https://www.example.com/tiles/"), b"").page("https://www.example.com/tiles/", 200, None, html.as_bytes())
            .page("https://www.example.com/i.png?a=1&b=2", 200, None, &a_png(960, 480, png::ColorType::Rgb, &[10, 200, 10]));
        // (a link with http is asked with https)
        let p = read(&f, "http://example.com/tiles").unwrap();
        assert_eq!((p.title.as_str(), p.about.as_str()), ("Tiles & \"grout\"", "All about tiles, and grout"));
        let (c, w, h) = seen(&p.picture.unwrap());
        assert_eq!((w, h), (480, 240));
        assert!(c[1] > 180 && c[0] < 40, "{c:?}");
        assert!(f.1.lock().unwrap().iter().all(|u| u.starts_with("https://")));
    }

    #[test]
    fn a_page_that_says_little() {
        let f = Fake::default().page("https://e.com/a", 200, None, b"<title>\n Only \xe2\x80\xae this </title>").page("https://e.com/b/", 200, None, b"%PDF-1.7 \xff\xfe")
            .page("https://e.com/l", 200, None, b"<meta charset=iso-8859-1><title>Caf\xe9</title>").page("https://e.com/no", 404, None, b"<title>no</title>");
        assert_eq!(read(&f, "https://e.com/a").unwrap(), Preview { title: "Only this".into(), about: "".into(), picture: None });
        assert_eq!(read(&f, "https://e.com/b/").unwrap().title, "e.com/b");
        assert_eq!(read(&f, "https://e.com/l").unwrap().title, "Café");
        assert_eq!(read(&f, "https://e.com/no").unwrap_err(), "e.com gave no preview");
        assert_eq!(short(&"ab ".repeat(100), 10), "ab ab ab…");
        // broken off anywhere it is still read
        let html = "<title a='>x</title><meta name=description content=\"ä<b\"><meta = content><meta property=og:title content=é>";
        for i in 0..=html.len() { told(&words(&html.as_bytes()[..i])); }
    }

    #[test]
    fn only_websites_are_asked() {
        let f = Fake::default().page("https://e.com/", 200, None, br#"<meta property="og:image" content="https://192.168.0.1/i.png"><title>x</title>"#);
        for bad in ["https://localhost/", "https://127.0.0.1/", "http://[::1]/", "https://10.0.0.4/x", "https://box.local/", "https://e.com:8080/", "https://a:b@e.com/", "file:///etc/passwd", "ftp://e.com/", "httpsé//", "e.com"] {
            assert!(read(&f, bad).is_err(), "{bad}");
        }
        assert!(f.1.lock().unwrap().is_empty());
        assert_eq!(read(&f, "HTTPS://e.com/").unwrap().picture, None);
        assert_eq!(*f.1.lock().unwrap(), ["https://e.com/"]);
    }

    #[test]
    fn a_picture_is_drawn_anew() {
        assert_eq!(seen(&drawn_small(&a_jpeg(100, 960)).unwrap()).1, 50);
        // see-through on white, and grey
        assert_eq!(seen(&drawn_small(&a_png(40, 40, png::ColorType::Rgba, &[0, 0, 0, 0])).unwrap()), ([255; 3], 40, 40));
        assert_eq!(seen(&drawn_small(&a_png(40, 40, png::ColorType::GrayscaleAlpha, &[0, 255])).unwrap()).0, [0; 3]);
        // what a file has beside its points does not come along
        let mut noted = a_jpeg(64, 64);
        noted.extend_from_slice(b"<script>GPS 52.1");
        assert!(!drawn_small(&noted).unwrap().windows(8).any(|w| w == b"<script>"));
        // not one: too small, broken, of another kind
        let whole = a_png(64, 64, png::ColorType::Rgb, &[1, 2, 3]);
        for bad in [&a_png(1, 1, png::ColorType::Rgb, &[1, 2, 3])[..], &whole[..60], b"<svg/>", b"GIF89a", b""] { assert!(drawn_small(bad).is_none()); }
        // more points than may be, said by a small file: refused before it is opened
        let mut huge = whole.clone();
        huge[16..24].copy_from_slice(&[0, 0, 0x40, 0, 0, 0, 0x40, 0]);
        let mut crc = !0u32;
        for b in &huge[12..29] { crc ^= u32::from(*b); for _ in 0..8 { crc = if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 } } }
        huge[29..33].copy_from_slice(&(!crc).to_be_bytes());
        assert!(drawn_small(&huge).is_none());
        assert!(!may(4001, 4000) && may(4000, 4000));
    }

    #[test]
    fn a_picture_by_its_address_is_drawn_anew_and_named() {
        let f = Fake::default().page("https://example.com/a", 302, Some("https://cdn.example.com/x/Our%20house.png?w=2"), b"")
            .page("https://cdn.example.com/x/Our%20house.png?w=2", 200, None, &a_png(3200, 1600, png::ColorType::Rgb, &[10, 200, 10]))
            .page("https://example.com/", 200, None, &a_jpeg(64, 64)).page("https://example.com/page", 200, None, b"<html>");
        let (name, b) = picture(&f, "http://example.com/a").unwrap();
        assert_eq!((name.as_str(), seen(&b).1, seen(&b).2), ("Our house.jpg", 1600, 800));
        assert_eq!(picture(&f, "https://example.com/").unwrap().0, "picture.jpg");
        assert_eq!(picture(&f, "https://example.com/page").unwrap_err(), "There is no JPEG or PNG picture at that address");
        assert!(picture(&f, "https://example.com/gone").unwrap_err().starts_with("example.com gave no picture"));
        for bad in ["ftp://example.com/a.png", "https://127.0.0.1/a.png", "https://localhost/a.png", "a.png"] { assert!(picture(&f, bad).is_err(), "{bad}"); }
        assert!(f.1.lock().unwrap().iter().all(|u| u.contains("example.com")), "nobody else was asked");
    }
}
