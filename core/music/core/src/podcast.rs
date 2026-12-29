//! Podcasts (music.md, Sources beyond the library): an RSS 2.0 feed read into
//! its show and episodes, and an OPML list of subscriptions read into feed
//! addresses. No I/O and no XML library: the few tags that matter are read
//! by a bounded scanner that takes CDATA and entities and nothing else (no
//! external entity, no DTD, nothing fetched). Bounded: text of at most
//! `MOST_FEED`, `MOST_EPISODES` episodes kept, every field cut to a length.

pub const MOST_FEED: usize = 8 << 20;
pub const MOST_EPISODES: usize = 2000;
pub const MOST_FEEDS: usize = 500;
const MOST_FIELD: usize = 4000;
/// A description before its tags are left out.
const MOST_MARKUP: usize = 30_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Show {
    pub title: String,
    pub author: String,
    pub description: String,
    pub image: Option<String>,
    pub episodes: Vec<Episode>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Episode {
    /// the feed's own id for it (`guid`), else its address
    pub id: String,
    pub title: String,
    pub description: String,
    /// seconds since 1970, where the date reads
    pub published: Option<i64>,
    /// the audio's address: http or https only
    pub audio: String,
    pub bytes: Option<u64>,
    pub mime: Option<String>,
    pub seconds: Option<u64>,
}

fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find(';').filter(|e| *e <= 10) else { out.push('&'); rest = &tail[1..]; continue };
        let ent = &tail[1..end];
        let ch = match ent {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some(' '),
            _ => ent.strip_prefix("#x").and_then(|h| u32::from_str_radix(h, 16).ok()).or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok())).and_then(char::from_u32),
        };
        match ch { Some(c) => out.push(c), None => out.push_str(&tail[..=end]) }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Text with CDATA taken whole and the rest unescaped, controls dropped, cut.
fn text(raw: &str) -> String { text_to(raw, MOST_FIELD) }
fn text_to(raw: &str, most: usize) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(i) = rest.find("<![CDATA[") {
        out.push_str(&entities(&rest[..i]));
        let after = &rest[i + 9..];
        let end = after.find("]]>").unwrap_or(after.len());
        out.push_str(&after[..end]);
        rest = after.get(end + 3..).unwrap_or("");
    }
    out.push_str(&entities(rest));
    let clean: String = out.chars().filter(|c| !c.is_control() || *c == '\n').collect();
    clean.trim().chars().take(most).collect()
}

/// What a description says, as plain lines: many are written as HTML. Tags are
/// left out, a paragraph or a list's point begins a line, nothing is fetched
/// and no address behind a word is shown.
fn words(raw: &str) -> String {
    let all = text_to(raw, MOST_MARKUP);
    let marked = all.contains("</") || all.contains("<br") || all.contains("<p>");
    let (mut out, mut rest) = (String::with_capacity(all.len()), all.as_str());
    while marked {
        let Some(i) = rest.find('<') else { break };
        out.extend(rest[..i].chars().map(|c| if c == '\n' { ' ' } else { c }));
        let tail = &rest[i + 1..];
        // a sign, not a tag: "< 5"
        if !tail.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') { out.push('<'); rest = tail; continue; }
        let Some(end) = tail.find('>') else { rest = ""; break };
        let name: String = tail[..end].trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        rest = &tail[end + 1..];
        match name.as_str() {
            "li" if !tail.starts_with('/') => out.push_str("\n• "),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => out.push_str("\n\n"),
            "br" | "div" | "ul" | "ol" | "tr" | "hr" => out.push('\n'),
            "script" | "style" if !tail.starts_with('/') => rest = rest.find(&format!("</{name}")).map_or("", |e| &rest[e..]),
            _ => {}
        }
    }
    if marked { out.extend(rest.chars().map(|c| if c == '\n' { ' ' } else { c })); } else { out.push_str(rest); }
    let mut lines: Vec<String> = Vec::new();
    for l in (if marked { entities(&out) } else { out }).lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        // one empty line between paragraphs, none at the start
        if !l.is_empty() || lines.last().is_some_and(|p| !p.is_empty()) { lines.push(l); }
    }
    lines.join("\n").trim().chars().take(MOST_FIELD).collect()
}

/// The inside of the first `<name ...>…</name>` (case as given) of `s`.
fn inner<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = s[from..].find(&format!("<{name}")) {
        let at = from + i + name.len() + 1;
        let next = s[at..].chars().next()?;
        if next == '>' || next.is_whitespace() || next == '/' {
            let open_end = s[at..].find('>')? + at;
            if s[..open_end].ends_with('/') { return Some(""); }
            let close = s[open_end..].find(&format!("</{name}>"))? + open_end;
            return Some(&s[open_end + 1..close]);
        }
        from = at;
    }
    None
}

/// An attribute's value in the first `<name …>` tag of `s`.
fn attr(s: &str, name: &str, key: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = s[from..].find(&format!("<{name}")) {
        let at = from + i + name.len() + 1;
        let next = s[at..].chars().next()?;
        if next.is_whitespace() || next == '/' || next == '>' {
            let tag = &s[at..s[at..].find('>')? + at];
            let mut t = tag;
            while let Some(k) = t.find(&format!("{key}=")) {
                let before = t[..k].chars().last();
                if before.is_none_or(|c| c.is_whitespace()) {
                    let v = &t[k + key.len() + 1..];
                    let q = v.chars().next().filter(|c| *c == '"' || *c == '\'')?;
                    let end = v[1..].find(q)?;
                    return Some(entities(&v[1..1 + end]));
                }
                t = &t[k + key.len() + 1..];
            }
            return None;
        }
        from = at;
    }
    None
}

fn web(u: &str) -> Option<String> {
    let u = u.trim();
    (u.len() <= 2048 && (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(|c| c.is_control() || c == ' ')).then(|| u.to_string())
}

/// "1:02:03", "12:34" or plain seconds.
fn duration(d: &str) -> Option<u64> {
    let parts: Option<Vec<u64>> = d.trim().split(':').map(|p| p.trim().parse().ok()).collect();
    let p = parts?;
    match p.as_slice() {
        [s] => Some(*s),
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

/// RFC 822 as RSS gives it: "Tue, 10 Jun 2025 04:00:00 +0200" (zone as +hhmm or GMT/UTC).
fn rfc822(d: &str) -> Option<i64> {
    let d = d.trim();
    let d = d.split_once(", ").map_or(d, |(_, r)| r);
    let mut it = d.split_whitespace();
    let day: i64 = it.next()?.parse().ok()?;
    let mon = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| it.clone().next().is_some_and(|x| x.to_lowercase().starts_with(m)))? as i64 + 1;
    it.next();
    let year: i64 = it.next()?.parse().ok()?;
    let time = it.next().unwrap_or("00:00:00");
    let zone = it.next().unwrap_or("GMT");
    let hms: Vec<i64> = time.split(':').map(|p| p.parse().unwrap_or(0)).collect();
    let (h, m, s) = (*hms.first()?, hms.get(1).copied().unwrap_or(0), hms.get(2).copied().unwrap_or(0));
    let off = match zone {
        z if z.len() == 5 && (z.starts_with('+') || z.starts_with('-')) => {
            let v = z[1..3].parse::<i64>().ok()? * 3600 + z[3..5].parse::<i64>().ok()? * 60;
            if z.starts_with('-') { -v } else { v }
        }
        _ => 0,
    };
    // days from civil (Howard Hinnant)
    let y = if mon <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if mon > 2 { mon - 3 } else { mon + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + m * 60 + s - off)
}

/// The show and its episodes an RSS feed holds, or why it is not read.
pub fn read_feed(xml: &str) -> Result<Show, String> {
    if xml.len() > MOST_FEED { return Err("that feed is too big to read".into()); }
    let channel = inner(xml, "channel").ok_or("that is not a podcast feed")?;
    let head = channel.split("<item").next().unwrap_or(channel);
    let mut show = Show {
        title: inner(head, "title").map(text).unwrap_or_default(),
        author: inner(head, "itunes:author").map(text).unwrap_or_default(),
        description: inner(head, "description").map(words).unwrap_or_default(),
        image: attr(head, "itunes:image", "href").and_then(|u| web(&u)).or_else(|| inner(head, "image").and_then(|i| inner(i, "url")).map(text).and_then(|u| web(&u))),
        episodes: Vec::new(),
    };
    for item in channel.split("<item").skip(1) {
        // `<item` also starts `<itunes:…`: only a tag of that name opens an item
        if !item.starts_with(|c: char| c == '>' || c.is_whitespace()) { continue; }
        let body = item.split("</item>").next().unwrap_or(item);
        let Some(audio) = attr(body, "enclosure", "url").and_then(|u| web(&u)) else { continue };
        let title = inner(body, "title").map(text).unwrap_or_default();
        let id = inner(body, "guid").map(text).filter(|g| !g.is_empty()).unwrap_or_else(|| audio.clone());
        show.episodes.push(Episode {
            id: id.chars().take(512).collect(), title,
            // the longest of what it says about itself: some give one line there and the whole here
            description: ["content:encoded", "description", "itunes:summary"].into_iter().filter_map(|t| inner(body, t)).map(words).max_by_key(String::len).unwrap_or_default(),
            published: inner(body, "pubDate").map(text).and_then(|d| rfc822(&d)),
            audio,
            bytes: attr(body, "enclosure", "length").and_then(|l| l.parse().ok()).filter(|n| *n > 0),
            mime: attr(body, "enclosure", "type").filter(|m| m.starts_with("audio/")),
            seconds: inner(body, "itunes:duration").map(text).and_then(|d| duration(&d)),
        });
        if show.episodes.len() >= MOST_EPISODES { break; }
    }
    if show.title.is_empty() && show.episodes.is_empty() { return Err("no podcast in that feed".into()); }
    Ok(show)
}

/// Newest first.
pub fn newest_first(show: &mut Show) {
    show.episodes.sort_by_key(|e| std::cmp::Reverse(e.published.unwrap_or(0)));
}

/// The feed addresses an OPML subscription list holds (`xmlUrl` of its outlines).
pub fn read_opml(xml: &str) -> Result<Vec<(String, String)>, String> {
    if xml.len() > MOST_FEED { return Err("that list is too big to read".into()); }
    if !xml.contains("<opml") { return Err("that is not an OPML list".into()); }
    let mut out: Vec<(String, String)> = Vec::new();
    for o in xml.split("<outline").skip(1) {
        let tag = format!("<outline{}>", o.split('>').next().unwrap_or(""));
        let Some(url) = attr(&tag, "outline", "xmlUrl").and_then(|u| web(&u)) else { continue };
        let name = attr(&tag, "outline", "title").or_else(|| attr(&tag, "outline", "text")).unwrap_or_default();
        if !out.iter().any(|(u, _)| *u == url) { out.push((url, name.chars().take(200).collect())); }
        if out.len() >= MOST_FEEDS { break; }
    }
    if out.is_empty() { return Err("no podcasts in that list".into()); }
    Ok(out)
}

/// A show found by a directory search: its feed, name and author. The
/// directory is Apple's iTunes Search (no key): the person's search words
/// are all it is told, and only when they search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub feed: String,
    pub title: String,
    pub author: String,
}

pub const MOST_FOUND: usize = 25;

/// The address of the directory search for `term` (cut, escaped).
pub fn directory_url(term: &str) -> String {
    let t: String = term.chars().filter(|c| !c.is_control()).take(100).collect();
    let enc: String = t.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("https://itunes.apple.com/search?media=podcast&entity=podcast&limit={MOST_FOUND}&term={enc}")
}

fn web_feed(u: &str) -> bool { u.len() <= 2048 && (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(|c| c.is_control() || c == ' ') }

/// What the directory answered: only shows with a web feed address.
pub fn read_search(answer: &str) -> Result<Vec<Found>, String> {
    let v: serde_json::Value = serde_json::from_str(answer).map_err(|_| "the directory did not answer as expected".to_string())?;
    let list = v["results"].as_array().ok_or("the directory did not answer as expected")?;
    let clean = |s: &serde_json::Value| s.as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    Ok(list.iter().filter_map(|r| {
        let feed = r["feedUrl"].as_str().filter(|u| web_feed(u))?;
        let title = clean(&r["collectionName"]);
        (!title.is_empty()).then(|| Found { feed: feed.into(), title, author: clean(&r["artistName"]) })
    }).take(MOST_FOUND).collect())
}

#[cfg(test)]
mod said {
    use super::*;

    #[test]
    fn a_description_is_plain_lines_whatever_it_is_written_in() {
        for (raw, says) in [
            ("<![CDATA[<p>Marsh &amp; mud.</p>\n<p>With <a href=\"https://x.test/\">Anna</a><br/>and Bo</p><ul><li>One</li><li>Two</li></ul>]]>", "Marsh & mud.\n\nWith Anna\nand Bo\n\n• One\n• Two"),
            ("&lt;p&gt;Twice&lt;/p&gt;", "Twice"),
            ("Plain,  in two\n\n\nlines, 3 < 5 &amp; more", "Plain, in two\n\nlines, 3 < 5 & more"),
            ("<![CDATA[a<script>alert(1)</script>b<b", "ab"),
            ("<![CDATA[<style>p{}</p", ""),
        ] { assert_eq!(words(raw), says, "{raw}"); }
        assert_eq!(words(&format!("<![CDATA[{}]]>", "<p>é</p>".repeat(20_000))).chars().count() <= MOST_FIELD, true);
    }

    #[test]
    fn the_longest_description_of_an_episode_is_taken() {
        let s = read_feed("<rss><channel><title>A</title><item><title>E</title><enclosure url=\"https://a.test/e.mp3\"/><description>Short</description><content:encoded><![CDATA[<p>The whole of it</p>]]></content:encoded></item></channel></rss>").unwrap();
        assert_eq!(s.episodes[0].description, "The whole of it");
    }
}
