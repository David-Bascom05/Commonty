//! Web search results and "Check this source" (docs/design/ai.md, Web search
//! with citations). A search box returns results as JSON; whatever it says
//! is data from an untrusted box: only https links to named hosts are kept,
//! text is cut to size and control characters dropped. A citation is checked
//! by fetching the page from the device and finding the quoted passage in
//! it, so a box that altered a page is caught.
use serde::Serialize;
use serde_json::Value;

pub const MOST_HITS: usize = 10;
const TITLE: usize = 160;
const SNIPPET: usize = 400;
const URL: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hit {
    pub title: String,
    pub url: String,
    pub domain: String,
    pub snippet: String,
}

fn clean(s: &str, most: usize) -> String {
    let flat: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// The host of an https URL naming a host (no credentials, port or address)
pub fn domain_of(url: &str) -> Option<String> {
    if url.len() > URL || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    let auth = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if auth.is_empty() || auth.contains(['@', ':', '\\', '[']) {
        return None;
    }
    let host = auth.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host).to_string();
    let ok = host.contains('.')
        && host.len() <= 253
        && host.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        && !host.rsplit('.').next().is_some_and(|t| t.bytes().all(|b| b.is_ascii_digit()));
    ok.then_some(host)
}

/// The hits of a SearXNG-style answer (`{"results":[{title,url,content}]}`)
pub fn parse_results(bytes: &[u8]) -> Vec<Hit> {
    if bytes.len() > 2 << 20 {
        return vec![];
    }
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return vec![] };
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for r in v["results"].as_array().into_iter().flatten() {
        let Some(url) = r["url"].as_str() else { continue };
        let Some(domain) = domain_of(url) else { continue };
        // the same page under another spelling of its host is one result
        let key = format!("{domain}{}", &url["https://".len() + domain.len().min(url.len() - "https://".len())..]);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(Hit { title: clean(r["title"].as_str().unwrap_or(""), TITLE), url: url.to_string(), domain, snippet: clean(r["content"].as_str().unwrap_or(""), SNIPPET) });
        if out.len() == MOST_HITS {
            break;
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum Checked {
    /// the passage is on the page, at this word (counting from 0)
    Found { word: usize },
    /// the page the member's own device fetched does not say it
    NotFound,
}

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|w| !w.is_empty()).collect()
}

/// Whether `quote` is on `page` (case, spacing and punctuation at word edges aside)
pub fn check_source(page: &str, quote: &str) -> Checked {
    let (p, q) = (words(page), words(quote));
    if q.is_empty() || q.len() > p.len() {
        return Checked::NotFound;
    }
    match p.windows(q.len()).position(|w| w == q.as_slice()) {
        Some(word) => Checked::Found { word },
        None => Checked::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_links_to_named_hosts_are_kept() {
        let j = br#"{"results":[
          {"title":"A","url":"https://Example.com/a","content":"one"},
          {"title":"B","url":"http://example.com/b","content":"two"},
          {"title":"C","url":"https://user:pw@evil.com/","content":"x"},
          {"title":"D","url":"https://127.0.0.1/","content":"x"},
          {"title":"E","url":"javascript:alert(1)","content":"x"},
          {"title":"F","url":"https://example.com/a","content":"dup"},
          {"title":"G\u0000\n  spaced","url":"https://ok.example.org/p?q=1","content":"y"}]}"#;
        let hits = parse_results(j);
        let urls: Vec<_> = hits.iter().map(|h| h.url.as_str()).collect();
        assert_eq!(urls, ["https://Example.com/a", "https://ok.example.org/p?q=1"]);
        assert_eq!(hits[0].domain, "example.com");
        assert_eq!(hits[1].title, "G spaced");
    }

    #[test]
    fn results_are_bounded_and_garbage_is_nothing() {
        assert!(parse_results(b"not json").is_empty());
        assert!(parse_results(&vec![b' '; (2 << 20) + 1]).is_empty());
        let many: Vec<String> = (0..50).map(|i| format!(r#"{{"title":"t","url":"https://h{i}.example.com/","content":"{}"}}"#, "x".repeat(1000))).collect();
        let hits = parse_results(format!(r#"{{"results":[{}]}}"#, many.join(",")).as_bytes());
        assert_eq!(hits.len(), MOST_HITS);
        assert!(hits.iter().all(|h| h.snippet.chars().count() <= SNIPPET));
    }

    #[test]
    fn a_quote_on_the_page_is_found_and_an_altered_page_is_caught() {
        let page = "The kettle should be descaled monthly.\nUse equal parts water and white vinegar, then boil.";
        assert_eq!(check_source(page, "equal parts water and WHITE vinegar"), Checked::Found { word: 7 });
        let altered = "The kettle should be descaled monthly. Use bleach, then boil.";
        assert_eq!(check_source(altered, "equal parts water and white vinegar"), Checked::NotFound);
        assert_eq!(check_source(page, ""), Checked::NotFound);
        assert_eq!(check_source("short", "a much longer quote than the page"), Checked::NotFound);
    }
}
