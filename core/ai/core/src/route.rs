//! Where a job runs (docs/design/ai.md, Routing). The member's setting
//! says which routes are allowed at all; an app key, an agent session and
//! a pinned chat only narrow it. Among the allowed candidates the most
//! private one whose model is good enough and whose wait is short enough
//! wins; else the best within the wait, said as a fall-back. A provider is
//! never chosen by itself: only a chat, key or session pinned to it uses it.
//! Each sensitive service's passages then go only to the routes the member
//! ticked for it (answer 4): dropped here, after the route is chosen and
//! before anything is sent.
use crate::attest::Proof;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// In privacy order: this device first
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Device,
    Helpers,
    Own,
    Family,
    Community,
    Provider,
}

impl Route {
    pub const ALL: [Route; 6] = [Route::Device, Route::Helpers, Route::Own, Route::Family, Route::Community, Route::Provider];

    /// Another person's box: it must attest or say it ran on a promise
    pub fn others_box(self) -> bool {
        matches!(self, Route::Family | Route::Community)
    }
}

/// AI, Settings, "Where AI runs"
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Where {
    #[default]
    Anywhere,
    MyAndFamily,
    DevicesOnly,
}

impl Where {
    /// The automatic routes; providers are always allowed by name only
    pub fn allows(self, r: Route) -> bool {
        match (self, r) {
            (_, Route::Provider) => true,
            (Where::Anywhere, _) => true,
            (Where::MyAndFamily, r) => r != Route::Community,
            (Where::DevicesOnly, r) => matches!(r, Route::Device | Route::Helpers),
        }
    }
}

/// One service's routes for its data (AI, Settings, Your data)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRoutes {
    pub on: bool,
    /// this device and the member's other devices
    pub devices: bool,
    /// own and family boxes
    pub boxes: bool,
    pub community: bool,
    pub providers: bool,
}

impl Default for ServiceRoutes {
    /// off; when turned on, devices and own boxes only
    fn default() -> Self {
        ServiceRoutes { on: false, devices: true, boxes: true, community: false, providers: false }
    }
}

impl ServiceRoutes {
    pub fn allows(&self, r: Route) -> bool {
        self.on
            && match r {
                Route::Device | Route::Helpers => self.devices,
                Route::Own | Route::Family => self.boxes,
                Route::Community => self.community,
                Route::Provider => self.providers,
            }
    }
}

/// The services whose data chat may read; Passwords is never one
pub const SERVICES: &[&str] = &["files", "mail", "photos", "calendar", "contacts", "git", "movies"];

/// The account's AI settings, sealed in its space (`ai/settings`)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// off until the person turns AI on, in the app itself
    #[serde(default)]
    pub on: bool,
    #[serde(default, rename = "where")]
    pub where_: Where,
    #[serde(default)]
    pub services: BTreeMap<String, ServiceRoutes>,
    /// who answers as Monty; none: as the last chat
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monty: Option<Limit>,
    /// when it changed, seconds: the later of two devices' wins
    #[serde(default)]
    pub at: u64,
}

impl Settings {
    pub fn service(&self, s: &str) -> ServiceRoutes {
        if !SERVICES.contains(&s) {
            return ServiceRoutes { on: false, ..Default::default() };
        }
        self.services.get(s).copied().unwrap_or_default()
    }

    /// Unknown services dropped (Passwords can never be written in)
    pub fn clean(mut self) -> Settings {
        self.services.retain(|k, _| SERVICES.contains(&k.as_str()));
        self
    }

    pub fn merge(a: &Settings, b: &Settings) -> Settings {
        if b.at > a.at { b.clone() } else { a.clone() }
    }
}

/// What a chat, an app key or an agent session allows on top of the
/// account's setting: never wider
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// none: every route the account allows
    #[serde(default)]
    pub routes: Option<Vec<Route>>,
    /// a provider key by id: the only way a provider is used
    #[serde(default)]
    pub provider: Option<String>,
    /// a model pinned by id
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub route: Route,
    /// device or box name, family organisation, region, provider key id
    pub name: String,
    pub model: String,
    pub rank: u32,
    pub good: bool,
    /// expected seconds to the first token, queue included
    pub wait: f64,
    /// tokens a second
    pub speed: f64,
    pub proof: Proof,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub candidate: Candidate,
    /// why a weaker model ran, in words
    pub fell_back: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoRoute {
    /// the pinned route or model is away: the chat waits, it never moves
    PinnedAway,
    /// nothing allowed answers
    Nothing,
}

/// The candidates the member's settings and the limit allow
pub fn allowed(settings: &Settings, limit: &Limit, c: &Candidate) -> bool {
    if c.route == Route::Provider {
        return limit.provider.as_deref() == Some(c.name.as_str());
    }
    if limit.provider.is_some() {
        return false;
    }
    settings.where_.allows(c.route)
        && limit.routes.as_ref().is_none_or(|r| r.contains(&c.route))
        && limit.model.as_ref().is_none_or(|m| m == &c.model)
}

/// Picks where a job runs. `max_wait` is the task's limit (5 s to the first
/// token for interactive chat)
pub fn choose(settings: &Settings, limit: &Limit, candidates: &[Candidate], max_wait: f64) -> Result<Choice, NoRoute> {
    let ok: Vec<&Candidate> = candidates.iter().filter(|c| allowed(settings, limit, c)).collect();
    if ok.is_empty() {
        return Err(if limit.provider.is_some() || limit.model.is_some() { NoRoute::PinnedAway } else { NoRoute::Nothing });
    }
    let soon: Vec<&&Candidate> = ok.iter().filter(|c| c.wait <= max_wait).collect();
    // the most private good one within the wait; among equals the better model, then the sooner
    let best_good = soon
        .iter()
        .filter(|c| c.good)
        .min_by(|a, b| a.route.cmp(&b.route).then(b.rank.cmp(&a.rank)).then(a.wait.total_cmp(&b.wait)));
    if let Some(c) = best_good {
        return Ok(Choice { candidate: (**c).clone(), fell_back: None });
    }
    // else the best model within the wait, said plainly
    if let Some(c) = soon.iter().max_by(|a, b| a.rank.cmp(&b.rank).then(b.route.cmp(&a.route))) {
        return Ok(Choice { candidate: (**c).clone(), fell_back: Some(format!("{}: no better model reachable", ran_on_words(c))) });
    }
    // nothing within the wait: a pinned chat waits; otherwise the soonest
    if limit.provider.is_some() || limit.model.is_some() || limit.routes.as_ref().is_some_and(|r| r.len() == 1) {
        return Err(NoRoute::PinnedAway);
    }
    let c = ok.iter().min_by(|a, b| a.wait.total_cmp(&b.wait)).ok_or(NoRoute::Nothing)?;
    Ok(Choice { candidate: (*c).clone(), fell_back: Some(format!("{}: everything else is busy", ran_on_words(c))) })
}

pub fn ran_on_words(c: &Candidate) -> String {
    match c.route {
        Route::Device => format!("Ran on this device ({})", c.name),
        Route::Helpers => format!("Ran on your {}", c.name),
        Route::Own => format!("Ran on your box {}", c.name),
        Route::Family => format!("Ran on a family box ({})", c.name),
        Route::Community => format!("Ran on a community box, {}", c.name),
        Route::Provider => format!("Ran at {} with your key", c.name),
    }
}

/// A passage from the member's data, labelled with its source
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Passage {
    pub service: String,
    /// the item it came from, for the "Used" line and its link
    pub item: String,
    pub title: String,
    pub text: String,
}

/// The passages the chosen route may carry, and the services left out
pub fn filter_passages(settings: &Settings, route: Route, passages: Vec<Passage>) -> (Vec<Passage>, Vec<String>) {
    let mut left_out: Vec<String> = vec![];
    let kept = passages
        .into_iter()
        .filter(|p| {
            let ok = settings.service(&p.service).allows(route);
            if !ok && !left_out.contains(&p.service) {
                left_out.push(p.service.clone());
            }
            ok
        })
        .collect();
    (kept, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(route: Route, name: &str, rank: u32, good: bool, wait: f64) -> Candidate {
        Candidate { route, name: name.into(), model: format!("m{rank}"), rank, good, wait, speed: 20.0, proof: Proof::Own }
    }

    fn all() -> Vec<Candidate> {
        vec![
            c(Route::Device, "Laptop", 30, false, 0.1),
            c(Route::Own, "home-2", 80, true, 1.0),
            c(Route::Community, "US-east", 90, true, 0.5),
            c(Route::Provider, "k1", 99, true, 0.3),
        ]
    }

    #[test]
    fn the_most_private_good_route_wins_and_providers_only_by_name() {
        let s = Settings::default();
        let ch = choose(&s, &Limit::default(), &all(), 5.0).unwrap();
        assert_eq!((ch.candidate.route, ch.fell_back), (Route::Own, None));
        let only_community = vec![c(Route::Community, "EU", 90, true, 0.5), c(Route::Provider, "k1", 99, true, 0.1)];
        assert_eq!(choose(&s, &Limit::default(), &only_community, 5.0).unwrap().candidate.route, Route::Community);
        let pinned = Limit { provider: Some("k1".into()), ..Default::default() };
        assert_eq!(choose(&s, &pinned, &all(), 5.0).unwrap().candidate.route, Route::Provider);
    }

    #[test]
    fn the_setting_narrows_and_nothing_widens_it() {
        let s = Settings { where_: Where::DevicesOnly, ..Default::default() };
        let ch = choose(&s, &Limit::default(), &all(), 5.0).unwrap();
        assert_eq!(ch.candidate.route, Route::Device);
        assert!(ch.fell_back.unwrap().contains("this device"));
        // a limit naming a route the setting refuses gets nothing
        let wide = Limit { routes: Some(vec![Route::Community]), ..Default::default() };
        assert_eq!(choose(&s, &wide, &all(), 5.0).unwrap_err(), NoRoute::Nothing);
        let s = Settings { where_: Where::MyAndFamily, ..Default::default() };
        assert!(!all().iter().filter(|x| allowed(&s, &Limit::default(), x)).any(|x| x.route == Route::Community));
    }

    #[test]
    fn a_pinned_route_that_is_away_waits_and_never_moves() {
        let s = Settings::default();
        let pin = Limit { routes: Some(vec![Route::Helpers]), ..Default::default() };
        assert_eq!(choose(&s, &pin, &all(), 5.0).unwrap_err(), NoRoute::Nothing);
        let busy = vec![c(Route::Helpers, "Desktop", 80, true, 60.0), c(Route::Own, "home-2", 80, true, 1.0)];
        assert_eq!(choose(&s, &pin, &busy, 5.0).unwrap_err(), NoRoute::PinnedAway);
        let gone = Limit { provider: Some("k9".into()), ..Default::default() };
        assert_eq!(choose(&s, &gone, &all(), 5.0).unwrap_err(), NoRoute::PinnedAway);
    }

    #[test]
    fn a_slow_route_is_passed_over_for_one_within_the_wait() {
        let s = Settings::default();
        let cs = vec![c(Route::Own, "home-2", 80, true, 30.0), c(Route::Community, "EU", 85, true, 1.0)];
        assert_eq!(choose(&s, &Limit::default(), &cs, 5.0).unwrap().candidate.route, Route::Community);
    }

    #[test]
    fn passages_go_only_to_their_services_ticked_routes() {
        let mut s = Settings::default();
        s.services.insert("mail".into(), ServiceRoutes { on: true, ..Default::default() });
        s.services.insert("files".into(), ServiceRoutes { on: true, community: true, ..Default::default() });
        let p = |svc: &str| Passage { service: svc.into(), item: "i".into(), title: "t".into(), text: "x".into() };
        let ps = vec![p("mail"), p("files"), p("passwords")];
        let (kept, out) = filter_passages(&s, Route::Community, ps.clone());
        assert_eq!(kept.iter().map(|k| k.service.as_str()).collect::<Vec<_>>(), vec!["files"]);
        assert_eq!(out, vec!["mail".to_string(), "passwords".to_string()]);
        let (kept, out) = filter_passages(&s, Route::Provider, ps.clone());
        assert!(kept.is_empty() && out.len() == 3);
        let (kept, _) = filter_passages(&s, Route::Own, ps);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn passwords_can_never_be_turned_on() {
        let mut s = Settings::default();
        s.services.insert("passwords".into(), ServiceRoutes { on: true, devices: true, boxes: true, community: true, providers: true });
        assert!(!s.service("passwords").allows(Route::Device));
        assert!(!s.clean().services.contains_key("passwords"));
    }
}
