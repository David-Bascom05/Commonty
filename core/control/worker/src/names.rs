//! The DNS name of each site while sites stand under Commonty's own domain
//! (docs/design/sites.md, Under commonty.org for now): one record a site, no
//! wildcard, so no other name of that domain ever leads to a box. The owner's
//! device says which sites are up; the names follow, a few at a time.
use commonty_compute_core::sites::{name_ok, parse};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Names at most, previews counted: a newer free zone has 200 records in all
pub const MOST: usize = 100;
/// One that could not be done is tried again after this long
const AGAIN: u64 = 300;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    /// the site it is of: itself, or the one it is a preview of
    pub site: String,
    /// the tunnel its record leads to; none: there is no record yet
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// the site is down, so its record goes
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    /// why it could not be done, and when it is tried again
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(default)]
    pub again: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Names(pub BTreeMap<String, Name>);

/// What a device says: every name each of these sites is to have. One with
/// none is down; one that is not named stays as it is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    pub sites: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// the name leads to the live tunnel
    Lead(String),
    /// its record is deleted
    End(String),
}

impl Names {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Takes what `member`'s device says, all of it or nothing.
    pub fn say(&mut self, say: &Say, member: &str) -> Result<(), String> {
        for (site, names) in &say.sites {
            let its = parse(site).filter(|a| a.preview.is_none() && a.member == member).ok_or("that is no site of yours")?;
            if !names.is_empty() {
                name_ok(its.name.as_bytes(), member.as_bytes()).map_err(|r| r.why())?;
            }
            let of = |n: &String| parse(n).is_some_and(|a| a.name == its.name && a.member == member);
            if !names.iter().all(of) {
                return Err("a name that is not the site's".into());
            }
        }
        let mut new = self.0.clone();
        for (site, names) in &say.sites {
            for (_, n) in new.iter_mut().filter(|(k, n)| n.site == *site && !names.contains(*k) && !n.gone) {
                *n = Name { gone: true, why: String::new(), again: 0, ..n.clone() };
            }
            for k in names {
                let n = new.entry(k.clone()).or_default();
                if n.gone || n.site.is_empty() {
                    *n = Name { site: site.clone(), at: n.at.clone(), ..Name::default() };
                }
            }
        }
        if new.len() > MOST {
            return Err(format!("sites have at most {MOST} names together, previews counted"));
        }
        self.0 = new;
        Ok(())
    }

    /// The next thing to do at Cloudflare with `live` the tunnel names lead to
    pub fn due(&self, live: &str, now: u64) -> Option<Step> {
        let mut open = self.0.iter().filter(|(_, n)| n.again <= now);
        open.find_map(|(k, n)| match n.gone {
            true => Some(Step::End(k.clone())),
            false => (n.at.as_deref() != Some(live)).then(|| Step::Lead(k.clone())),
        })
    }

    /// The next record to delete while all of them go (doors.rs, `settle`)
    pub fn leaving(&self, now: u64) -> Option<Step> {
        self.0.iter().find(|(_, n)| n.at.is_some() && n.again <= now).map(|(k, _)| Step::End(k.clone()))
    }

    /// Writes down what came of it. One that came back meanwhile keeps its new
    /// wish and only learns whether it has a record.
    pub fn did(&mut self, step: &Step, live: &str, came: Result<(), String>, now: u64) {
        let (Step::Lead(k) | Step::End(k)) = step;
        let Some(n) = self.0.get_mut(k) else { return };
        match (step, came) {
            (_, Err(why)) => (n.why, n.again) = (why.chars().take(300).collect(), now + AGAIN),
            (Step::Lead(_), Ok(())) => (n.at, n.why) = (Some(live.into()), String::new()),
            (Step::End(_), Ok(())) if n.gone => drop(self.0.remove(k)),
            (Step::End(_), Ok(())) => n.at = None,
        }
    }

    /// Whether any still leads to `tunnel`
    pub fn at(&self, tunnel: &str) -> bool {
        self.0.values().any(|n| n.at.as_deref() == Some(tunnel))
    }

    pub fn tunnels(&self) -> impl Iterator<Item = &String> {
        self.0.values().filter_map(|n| n.at.as_ref())
    }

    /// When something is next due, in seconds from now
    pub fn next(&self, live: &str, now: u64) -> Option<u64> {
        self.0.values().filter(|n| n.gone || n.at.as_deref() != Some(live)).map(|n| n.again.saturating_sub(now)).min()
    }

    /// For the member's device: each name, whether it leads to the boxes, and
    /// why not
    pub fn told(&self, live: &str) -> serde_json::Value {
        self.0.iter().filter(|(_, n)| !n.gone).map(|(k, n)| {
            (k.clone(), serde_json::json!({ "works": !live.is_empty() && n.at.as_deref() == Some(live), "why": n.why }))
        }).collect::<serde_json::Map<_, _>>().into()
    }
}
