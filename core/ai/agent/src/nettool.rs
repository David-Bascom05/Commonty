//! The Net tool (docs/design/ai.md, Agent): fetch a page. The rules see the
//! domain the URL really reaches (`net::domain`); the fetch itself is the
//! session's proxy (injected), and what comes back is bounded text.
use crate::net::domain;
use crate::runtool::bound;
use crate::Tools;
use commonty_ai::rules::Request;
use commonty_ai::runtime::backend::{Tool, ToolCall};
use serde_json::{json, Value};

/// What fetches a URL for the session, through its network proxy
pub trait Fetch {
    fn get(&mut self, url: &str) -> Result<String, String>;
}

pub struct NetTools<F: Fetch> {
    pub fetch: F,
}

fn url_of(c: &ToolCall) -> Result<String, String> {
    let v: Value = serde_json::from_str(&c.arguments).map_err(|_| "the arguments are not JSON".to_string())?;
    match v["url"].as_str() {
        Some(u) if u.len() <= 2048 => Ok(u.to_string()),
        _ => Err("a call names a url".into()),
    }
}

impl<F: Fetch> Tools for NetTools<F> {
    fn specs(&self) -> Vec<Tool> {
        vec![Tool { name: "Net".into(), description: "Fetch a web page over https".into(), parameters: json!({ "type": "object", "properties": { "url": { "type": "string" } }, "required": ["url"] }) }]
    }

    fn request(&self, c: &ToolCall) -> Result<Request, String> {
        if c.name != "Net" {
            return Err("not a tool of this session".into());
        }
        let d = domain(&url_of(c)?).map_err(|e| format!("not a link Net will follow: {e:?}"))?;
        // a fetch sends the session's reach out, so it counts as a change
        Ok(Request { name: "Net".into(), resources: vec![d], change: true, risky: false })
    }

    fn in_folder(&self, _: &ToolCall) -> bool {
        false
    }

    fn run(&mut self, c: &ToolCall) -> Result<String, String> {
        let url = url_of(c)?;
        domain(&url).map_err(|e| format!("not a link Net will follow: {e:?}"))?;
        self.fetch.get(&url).map(bound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ai::rules::Resource;

    struct Fake(Vec<String>);
    impl Fetch for Fake {
        fn get(&mut self, url: &str) -> Result<String, String> {
            self.0.push(url.into());
            Ok("page".into())
        }
    }
    fn call(url: &str) -> ToolCall {
        ToolCall { id: "1".into(), name: "Net".into(), arguments: json!({ "url": url }).to_string() }
    }

    #[test]
    fn the_rules_see_the_host_that_is_really_reached() {
        let t = NetTools { fetch: Fake(vec![]) };
        assert_eq!(t.request(&call("https://Docs.Example.com/a")).unwrap().resources, vec![Resource::Domain("docs.example.com".into())]);
        assert!(t.request(&call("https://good.com@evil.com/")).is_err());
        assert!(t.request(&call("http://example.com/")).is_err());
    }

    #[test]
    fn a_link_that_is_refused_is_never_fetched_even_if_run_is_called_directly() {
        let mut t = NetTools { fetch: Fake(vec![]) };
        assert!(t.run(&call("https://127.0.0.1/")).is_err());
        assert!(t.fetch.0.is_empty());
        assert_eq!(t.run(&call("https://example.com/")).unwrap(), "page");
        assert_eq!(t.fetch.0, ["https://example.com/"]);
    }
}
