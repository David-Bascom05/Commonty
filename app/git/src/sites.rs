//! A repository's site brought to the boxes that answer for it
//! (docs/design/sites.md, On a box): placed by this device, every box told
//! which hold it, and those given what is live. All of it works on a copy of
//! the client, so nothing a person does waits for an upload.

use crate::beside::GitStorage;
use crate::domains::{words_of, Controller, Live};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_git::sites;
use commonty_sites_box::given::{bring_up, take_down, OnBox, Ways};
use commonty_storage::boxes::PieceStore;
use commonty_storage::public;
use commonty_storage_net::front::answerer;
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use commonty_storage_net::site_visits::{self, ByDay, Own};
use commonty_sites::preview;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Weak};

const NO_SITE: &str = "no site";

/// Previews open on this device at once.
const MOST_OPEN: usize = 20;

/// Those open, by deployment: the address, and whether it still answers.
#[derive(Default)]
struct Previews(HashMap<String, (String, Weak<()>)>);

impl OfSitting for Previews {
    const APP: &'static str = "git";
}

/// The boxes a site that keeps to `mine` may not be on, also where an earlier
/// placement names one: those taken out, and every other of the fleet's.
fn not_for<'a>(out: &'a BTreeSet<[u8; 32]>, all: impl Iterator<Item = &'a [u8; 32]>, mine: &BTreeSet<[u8; 32]>) -> BTreeSet<[u8; 32]> {
    all.filter(|k| !mine.contains(*k)).chain(out).copied().collect()
}

/// Brings the boxes up to the site's records; what came of it, for a person.
pub fn show(device: &Device, repo: &str) -> Result<String, String> {
    let mut c = device.read_copy()?.read_copy();
    let on: HashMap<[u8; 32], (u64, OnBox)> =
        c.cat.boxes.iter().filter_map(|b| Some((parse_spec(&b.path)?.0, (b.place, OnBox(c.store(b.place)?.clone()))))).collect();
    let there = |k: &[u8; 32]| on.get(k).is_some_and(|(place, _)| device.net.answering(*place));
    let boxes: HashMap<[u8; 32], OnBox> = on.iter().map(|(k, (_, b))| (*k, OnBox(b.0.clone()))).collect();
    let Some(at) = sites::now(&mut c, repo)? else {
        // taken down: every box drops it, unless another repository has the
        // address now
        if let Some(label) = sites::gone(&mut c, repo).filter(|l| !commonty_git::siteapp::labels(&mut c).contains(l)) {
            take_down(&label, boxes.values());
        }
        return Ok(NO_SITE.into());
    };
    if at.live.production.is_none() && at.live.previews.is_empty() {
        return Ok("nothing to show yet".into());
    }
    let label = at.site.label.as_str();
    let placer = c.read_copy();
    let mine_only = at.site.mine_only || device.sites_owner_only();
    // whose a box is, it never says itself: one that lies would say yes
    let mine = match device.sites_own_boxes(&placer) {
        Err(e) if mine_only => return Err(e),
        own => own.unwrap_or_default(),
    };
    let out = if mine_only { not_for(&at.site.out, on.keys(), &mine) } else { at.site.out.clone() };
    let mut place = |wanted: &_, gen, held: &[[u8; 32]]| {
        let mut tokens = |n: u32, key: Option<[u8; 32]>| match key.map(|k| device.take_tokens(n as usize, &k)) {
            Some(Ok(t)) => t,
            Some(Err(e)) => {
                eprintln!("allowance for {label}: {e}");
                vec![]
            }
            None => vec![],
        };
        device.net.place_service(&placer, wanted, gen, held, commonty_app_device::net::Which { mine: &mine, out: &out }, &mut tokens)
    };
    let signers = c.signers();
    let mut tell = |b: &OnBox| sites::tell(&mut c, repo, b).map(|_| ());
    let ways = Ways { there: &there, place: &mut place, tell: &mut tell };
    bring_up(label, mine_only, &out, &signers, commonty_app_device::device::now(), &boxes, ways)
}

/// What the controller was last told of the sites' names in this sitting,
/// once all of them work, and what it last said of each.
#[derive(Default)]
struct Named {
    done: Option<BTreeMap<String, BTreeSet<String>>>,
    said: serde_json::Value,
}

impl OfSitting for Named {
    const APP: &'static str = "git";
}

/// Tells the controller which names in DNS the sites are to have, where each
/// has a record of its own. Said again until all of them work; what is wrong
/// with one, for a person.
fn name_all(device: &Device) -> Result<Vec<String>, String> {
    if !device.sites_owner_only() || device.sites_domain().is_none() {
        return Ok(vec![]);
    }
    let sitting = device.this_sitting().ok_or("locked")?;
    let hosts = commonty_git::siteapp::hosts(&mut device.read_copy()?.read_copy())?;
    if hosts.is_empty() || sitting.memory(|n: &mut Named| n.done.as_ref() == Some(&hosts)).unwrap_or(true) {
        return Ok(vec![]);
    }
    let answer = Live(device).ask("site-names", serde_json::json!({ "sites": hosts })).map_err(words_of)?;
    let (works, wrong) = named(&hosts, &answer);
    let news = sitting.memory(|n: &mut Named| {
        n.done = works.then_some(hosts);
        std::mem::replace(&mut n.said, answer.clone()) != answer
    });
    // an open Site tab says it
    if news == Some(true) {
        device.tell_page("git");
    }
    Ok(wrong)
}

/// Adds to what the Site tab draws whether the live site's address leads to
/// the boxes yet, and what the controller says of one that cannot. Only where
/// each site has a name of its own in DNS; nothing before the controller was
/// asked.
pub fn with_address(device: &Device, mut drawn: serde_json::Value) -> serde_json::Value {
    if device.sites_owner_only() {
        let said = device.this_sitting().and_then(|s| s.memory(|n: &mut Named| n.said.clone())).unwrap_or_default();
        add_address(&mut drawn, &said);
    }
    drawn
}

fn add_address(drawn: &mut serde_json::Value, said: &serde_json::Value) {
    let Some(its) = drawn["site"]["label"].as_str().map(|l| said[l].clone()).filter(|v| v.is_object()) else { return };
    drawn["site"]["address"] = its;
}

/// Whether every name leads to the boxes, and what the controller says of
/// those that cannot.
fn named(hosts: &BTreeMap<String, BTreeSet<String>>, answer: &serde_json::Value) -> (bool, Vec<String>) {
    let all = || hosts.values().flatten();
    let works = all().all(|n| answer[n]["works"] == true);
    (works, all().filter_map(|n| answer[n]["why"].as_str()).filter(|w| !w.is_empty()).map(String::from).collect())
}

/// A kept deployment opened on this device for the member alone, and its
/// address for their browser (docs/design/sites.md, Previews only for
/// members). It closes when the app locks.
pub fn open(device: &Device, repo: &str, id: &str) -> Result<String, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    // pressed again: the one there is
    let there = sitting.memory(|Previews(open)| {
        open.retain(|_, (_, there)| there.strong_count() > 0);
        open.get(id).map(|(address, _)| address.clone()).ok_or(open.len())
    });
    match there.ok_or("locked")? {
        Ok(address) => return Ok(address),
        Err(n) if n >= MOST_OPEN => return Err("too many previews are open: each closes an hour after it was last looked at".into()),
        Err(_) => {}
    }
    let (d, bundle) = sites::one(&mut device.read_copy()?.read_copy(), repo, id)?;
    let mut secret = [0; 32];
    getrandom::getrandom(&mut secret).map_err(|e| e.to_string())?;
    // goes with the server
    let there = Arc::new(());
    let open = Arc::downgrade(&there);
    let its = sitting.clone();
    let stands = move || Arc::strong_count(&there) > 0 && its.now();
    let address = preview::open(d, Arc::new(bundle), &secret, preview::UNUSED, stands).map_err(|e| format!("opening the preview: {e}"))?;
    sitting.memory(|Previews(all)| all.insert(id.into(), (address.clone(), open))).ok_or("locked")?;
    Ok(address)
}

/// The site's public address for the member's browser, or a pull request's
/// preview's.
pub fn address(device: &Device, repo: &str, pull: Option<u32>) -> Result<String, String> {
    device.unlocked_here()?;
    let me = device.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
    let local = crate::local::local(device, &device.dir.join("git"), &me);
    commonty_git::siteapp::address(&mut device.read_copy()?.read_copy(), &local, repo, pull)
}

/// How often the site's pages were opened: today, in 7 days and in 30, added
/// up over the boxes that said, and how many did not.
pub fn visits(device: &Device, repo: &str) -> Result<serde_json::Value, String> {
    device.unlocked_here()?;
    let mut c = device.read_copy()?.read_copy();
    let label = sites::now(&mut c, repo)?.ok_or("this repository has no site")?.site.label;
    let stores: Vec<_> = c.cat.boxes.iter().map(|b| c.store(b.place).cloned()).collect();
    // side by side: one that is away takes as long as all of them
    let said: Vec<Option<Own>> = std::thread::scope(|s| {
        let asked: Vec<_> = stores.into_iter().map(|b| s.spawn(move || serde_json::from_slice(&b?.get(site_visits::NAME).ok()?).ok())).collect();
        asked.into_iter().map(|a| a.join().ok().flatten()).collect()
    });
    let away = said.iter().filter(|s| s.is_none()).count();
    let days: Vec<ByDay> = said.into_iter().flatten().filter_map(|mut s| s.remove(&label)).collect();
    Ok(counted(&days, commonty_app_device::device::now() / 86400, away))
}

fn counted(boxes: &[ByDay], today: u64, away: usize) -> serde_json::Value {
    let last = |n: u64| boxes.iter().flatten().filter(|(d, _)| **d <= today && **d + n > today).fold(0u64, |sum, (_, v)| sum.saturating_add(*v));
    serde_json::json!({ "today": last(1), "week": last(7), "month": last(site_visits::DAYS), "away": away })
}

/// After a change to a site here: the boxes told behind what the person does.
pub fn show_soon(device: &Device, repo: &str) {
    let repo = repo.to_string();
    device.behind("git", move |s| {
        let shown = show(s.device(), &repo);
        say_names(s.device());
        match shown {
            // its domains go with it
            Ok(said) if said == NO_SITE => crate::domains::keep_up(s.device()).unwrap_or_else(|e| eprintln!("sites' domains: {e}")),
            Ok(_) => {}
            Err(e) => eprintln!("the site of {repo}: {e}"),
        }
    });
}

fn say_names(device: &Device) {
    match name_all(device) {
        Ok(wrong) => wrong.iter().for_each(|w| eprintln!("a site's address: {w}")),
        Err(e) => eprintln!("sites' addresses: {e}"),
    }
}

/// The same for each repository with a site, for what changed on another
/// device and for boxes that went away.
pub fn show_all(device: &Device, repos: &[String]) {
    for repo in repos {
        if let Err(e) = show(device, repo) {
            eprintln!("the site of {repo}: {e}");
        }
    }
    say_names(device);
}

/// Whether the admins suspended a site, kept for its Site tab: their list, as
/// any box has it. With no word from a box, what was known stands.
fn tell_suspended(device: &Device, local: &commonty_git::app::Local, repos: &[String]) -> Result<(), String> {
    let mut c = device.read_copy()?.read_copy();
    let signer = c.access().signer;
    let boxes: Vec<(String, Arc<dyn PieceStore>)> = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path))
        .map(|(k, routes)| (hex::encode(k), Arc::new(RemoteStore::new(k, signer.clone(), routes)) as Arc<dyn PieceStore>))
        .collect();
    let (list, silent) = public::suspended(&device.cfg.admins, &boxes);
    if list.is_none() && !silent.is_empty() {
        return Err(silent.join("; "));
    }
    let sites = list.map(|l| l.1.sites).unwrap_or_default();
    repos.iter().try_for_each(|repo| commonty_git::siteapp::note_suspended(&mut c, local, repo, &sites))
}

/// The boxes a wrong answer is laid to taken out, and the site placed on
/// others at once. One of a name this device does not know is a door that
/// holds nothing of the member's: only an admin can close it.
fn take_out(device: &Device, local: &commonty_git::app::Local, repo: &str, by: &[String]) -> Result<(), String> {
    let mut c = device.read_copy()?.read_copy();
    let Some(at) = sites::now(&mut c, repo)? else { return Ok(()) };
    let boxes: Vec<[u8; 32]> = c.cat.boxes.iter().filter_map(|b| Some(parse_spec(&b.path)?.0)).filter(|k| by.contains(&answerer(&at.site.label, k))).collect();
    if boxes.is_empty() {
        return Ok(());
    }
    device.git_behind(|c| commonty_git::siteapp::take_out(c, local, repo, &boxes)).ok_or("locked, or a sync has the device")??;
    show(device, repo).map(|_| ())
}

/// Each live site held against what was signed, as a visitor gets it
/// (docs/design/sites.md, A box is not trusted). What is wrong is kept for the
/// Site tab.
pub fn check_all(device: &Device, local: &commonty_git::app::Local, repos: &[String]) {
    if local.sites.is_none() {
        return;
    }
    if let Err(e) = tell_suspended(device, local, repos) {
        eprintln!("which sites are suspended: {e}");
    }
    for repo in repos {
        let mut pick = [0; 8];
        let done = getrandom::getrandom(&mut pick).map_err(|e| e.to_string()).and_then(|()| {
            // on a copy: nothing waits for a site that is slow to answer
            let mut c = device.read_copy()?.read_copy();
            commonty_git::siteapp::check(&mut c, local, repo, u64::from_le_bytes(pick), &|label| device.net.site_doubts(label))
        });
        match done {
            Ok(None) => {}
            Ok(Some(w)) => {
                eprintln!("the site of {repo} answered {} with something else than was deployed", w.path);
                if let Err(e) = take_out(device, local, repo, &w.by) {
                    eprintln!("the site of {repo}: no box taken out: {e}");
                }
            }
            Err(e) => eprintln!("the site of {repo} not checked: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the fleet's file lists box 1 and 2 as the owner's; 3 is a member's
    #[test]
    fn a_site_of_the_owners_alone_is_on_no_other_box() {
        let k = |n: u8| [n; 32];
        assert_eq!(not_for(&BTreeSet::from([k(2)]), [k(1), k(2), k(3)].iter(), &BTreeSet::from([k(1), k(2)])), BTreeSet::from([k(2), k(3)]));
        assert_eq!(not_for(&BTreeSet::new(), [k(1)].iter(), &BTreeSet::new()), BTreeSet::from([k(1)]), "none listed: none");
    }

    #[test]
    fn names_are_said_again_until_all_work() {
        let hosts = BTreeMap::from([("blog--ada".to_string(), BTreeSet::from(["blog--ada".to_string(), "pr-1--blog--ada".into()])), ("old--ada".into(), BTreeSet::new())]);
        let answer = |why: &str| serde_json::json!({ "blog--ada": { "works": true, "why": "" }, "pr-1--blog--ada": { "works": why.is_empty(), "why": why } });
        assert_eq!(named(&hosts, &answer("")), (true, vec![]));
        assert_eq!(named(&hosts, &answer("in use")), (false, vec!["in use".to_string()]));
        assert_eq!(named(&hosts, &serde_json::json!({})), (false, vec![]));
    }

    #[test]
    fn the_tab_is_told_of_its_own_address_only() {
        let said = serde_json::json!({ "blog--ada": { "works": false, "why": "in use" } });
        let of = |label: &str| {
            let mut drawn = serde_json::json!({ "site": { "label": label } });
            add_address(&mut drawn, &said);
            drawn["site"]["address"].clone()
        };
        assert_eq!(of("blog--ada"), said["blog--ada"]);
        assert!(of("other--ada").is_null(), "not asked yet");
        let mut none = serde_json::json!({ "site": null, "domain": "x" });
        add_address(&mut none, &said);
        assert_eq!(none, serde_json::json!({ "site": null, "domain": "x" }), "no site");
    }

    #[test]
    fn visits_add_up_over_boxes_by_how_long_ago() {
        let boxes = [ByDay::from([(100, 1), (94, 10), (93, 100)]), ByDay::from([(100, 2), (71, 1000), (70, 5), (101, 7)])];
        assert_eq!(counted(&boxes, 100, 1), serde_json::json!({ "today": 3, "week": 13, "month": 1113, "away": 1 }));
    }
}
