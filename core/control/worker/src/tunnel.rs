//! The sites' tunnels at Cloudflare (doors.rs says which are due), over any
//! way to its API, so a stand-in can be asked instead. Shapes as in
//! Cloudflare's own library (npm `cloudflare` 7.5.0, read 2026-12-26).
use crate::doors::{Did, Sites, Step};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::future::Future;

/// One call: the whole answer, refused unless Cloudflare said `success`
pub trait Api {
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> impl Future<Output = Result<Value, String>>;
}

/// What a refusal says, for the log: Cloudflare's codes and words, never what
/// was asked with
pub fn refused(path: &str, answer: &Value) -> String {
    let why: Vec<String> = answer["errors"].as_array().into_iter().flatten().take(3)
        .map(|e| format!("{} {}", e["code"], e["message"].as_str().unwrap_or("").chars().take(200).collect::<String>()))
        .collect();
    // the query names nothing worth keeping
    let path = path.split('?').next().unwrap_or(path);
    format!("Cloudflare refused {path}: {}", if why.is_empty() { "without a reason".into() } else { why.join("; ") })
}

pub struct Tunnels<'a, A> {
    pub api: &'a A,
    pub account: &'a str,
    pub sites: &'a Sites,
    /// the ids of the tunnels the controller made and wrote down (`Doors::ours`)
    pub ours: BTreeSet<String>,
}

const TARGET: &str = ".cfargotunnel.com";
const NOT_OURS: &str = "a DNS record the controller did not make";

impl<A: Api> Tunnels<'_, A> {
    fn at(&self) -> String {
        format!("accounts/{}/cfd_tunnel", self.account)
    }

    pub async fn run(&self, step: &Step) -> Result<Did, String> {
        Ok(match step {
            Step::Make(n) => Did::Made(self.make(*n).await?),
            Step::Count(_, id) => Did::Counted(self.count(id).await?),
            Step::Point(_, id) => {
                // members' domains go over with the sites' own name
                if self.sites.own.is_some() {
                    self.lead(&self.sites.target(), id).await?;
                }
                // under Commonty's own domain there is no wildcard, and each
                // site's name goes over by itself (names.rs)
                if !self.sites.owner_only {
                    self.lead(&self.sites.name(), id).await?;
                }
                Did::Done
            }
            Step::Drop(_, id) => {
                self.drop(id).await?;
                Did::Done
            }
        })
    }

    /// A tunnel nobody has the key of: one of that name left by an attempt
    /// that was not written down is deleted, never taken up
    async fn make(&self, n: u64) -> Result<String, String> {
        // no box is given a key while the name is somebody else's
        if !self.sites.owner_only {
            self.record(&self.sites.name()).await?;
        }
        let (at, name) = (self.at(), format!("commonty-sites-{n}"));
        let found = self.api.call("GET", &format!("{at}?name={name}&is_deleted=false"), None).await?;
        for t in found["result"].as_array().into_iter().flatten().filter(|t| t["name"] == name.as_str()) {
            if let Some(id) = t["id"].as_str().filter(|id| !self.ours.contains(*id)) {
                self.drop(id).await?;
            }
        }
        let made = self.api.call("POST", &at, Some(json!({ "name": name, "config_src": "cloudflare" }))).await?;
        let id = made["result"]["id"].as_str().ok_or("a tunnel without an id")?.to_string();
        // whatever name it comes by: a member's own domain is not under the
        // sites', and the box knows which there are
        self.api.call("PUT", &format!("{at}/{id}/configurations"), Some(json!({ "config": { "ingress": [
            { "service": format!("http://127.0.0.1:{}", crate::doors::PORT) },
        ] } }))).await?;
        Ok(id)
    }

    /// The boxes on it: one entry for each, with its connections
    async fn count(&self, id: &str) -> Result<usize, String> {
        let on = self.api.call("GET", &format!("{}/{id}/connections", self.at()), None).await?;
        Ok(on["result"].as_array().into_iter().flatten().filter(|c| c["conns"].as_array().is_some_and(|c| !c.is_empty())).count())
    }

    /// The id of the record at `name` if the controller made it, none if there
    /// is no record. Anyone else's is left as it is, and said
    async fn record(&self, name: &str) -> Result<Option<String>, String> {
        let found = self.api.call("GET", &format!("zones/{}/dns_records?name.exact={name}", self.sites.zone), None).await?;
        let found: Vec<&Value> = found["result"].as_array().ok_or("a list of records that does not read")?.iter().filter(|r| r["name"] == name).collect();
        let ours = |r: &Value| r["type"] == "CNAME" && r["content"].as_str().and_then(|c| c.strip_suffix(TARGET)).is_some_and(|id| self.ours.contains(id));
        match found[..] {
            [] => Ok(None),
            [one] if ours(one) => Ok(Some(one["id"].as_str().ok_or("a record without an id")?.to_string())),
            _ => {
                let kinds: Vec<&str> = found.iter().filter_map(|r| r["type"].as_str()).collect();
                Err(format!("{name} has {NOT_OURS} ({}). It is left as it is until somebody deletes it at Cloudflare", kinds.join(", ")))
            }
        }
    }

    /// `name` leads to the tunnel
    pub async fn lead(&self, name: &str, id: &str) -> Result<(), String> {
        let records = format!("zones/{}/dns_records", self.sites.zone);
        let body = json!({ "type": "CNAME", "name": name, "content": format!("{id}{TARGET}"), "proxied": true, "ttl": 1, "comment": "Commonty: members' sites, kept by the controller" });
        match self.record(name).await? {
            None => self.api.call("POST", &records, Some(body)).await?,
            Some(record) => self.api.call("PUT", &format!("{records}/{record}"), Some(body)).await?,
        };
        Ok(())
    }

    /// One site's name (names.rs), led to the live tunnel or taken away. A
    /// record at it that somebody else made stays either way
    pub async fn name(&self, step: &crate::names::Step, live: &str) -> Result<(), String> {
        use crate::names::Step;
        let full = |k: &str| format!("{k}.{}", self.sites.domain);
        match step {
            Step::Lead(k) => self.lead(&full(k), live).await,
            Step::End(k) => match self.record(&full(k)).await {
                Ok(Some(record)) => self.api.call("DELETE", &format!("zones/{}/dns_records/{record}", self.sites.zone), None).await.map(|_| ()),
                Ok(None) => Ok(()),
                Err(e) if e.contains(NOT_OURS) => Ok(()),
                Err(e) => Err(e),
            },
        }
    }

    async fn drop(&self, id: &str) -> Result<(), String> {
        // its connections first: a tunnel still connected is not deleted
        let _ = self.api.call("DELETE", &format!("{}/{id}/connections", self.at()), None).await;
        self.api.call("DELETE", &format!("{}/{id}", self.at()), None).await?;
        Ok(())
    }
}
