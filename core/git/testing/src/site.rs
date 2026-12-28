//! What the app does for a repository's site behind a person (app/git,
//! sites.rs and ci.rs), for a device whose keys are in files: the same calls,
//! without the app's window, allowance or link to boxes.

use commonty_git::repo::Fresh;
use commonty_git::sites::{self, Built};
use commonty_sites_box::given::{bring_up, take_down, OnBox, Ways};
use commonty_storage_net::copies::{place_member, Reached};
use commonty_storage_net::reach::{self, Book};
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use commonty_storage_net::wire::now;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// Keeps a finished run's files as the site's deployment, or with `pull` as
/// that pull request's preview, open to whoever has its address; its id.
pub fn built(storage: &Path, repo: &str, commit: &str, branch: &str, turn: u64, archive: &Path, pull: Option<u32>) -> Result<String, String> {
    let mut c = crate::open(storage)?;
    c.sync().map_err(|e| e.to_string())?;
    let mut archive = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let fresh = Fresh::sync(&mut c, 0);
    if pull.is_some() {
        sites::open_previews(&mut c, repo, true, &fresh)?;
    }
    let built = Built { commit, branch, pull, turn, now: now(), at_home: true, after: Default::default(), again: false };
    let kept = sites::deploy(&mut c, repo, &built, &mut archive, commonty_sites::way::TUNNEL, &fresh)?;
    kept.map(|d| d.id).ok_or("the run left nothing for a site".into())
}

/// Brings the boxes up to the site's records. Only boxes that ask for no
/// allowance: the member's own.
pub fn show(storage: &Path, repo: &str) -> Result<String, String> {
    let mut c = crate::open(storage)?;
    c.sync().map_err(|e| e.to_string())?;
    let reached: Vec<Reached> = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path)).map(|(key, routes)| Reached { key, routes }).collect();
    let boxes: HashMap<[u8; 32], OnBox> =
        c.cat.boxes.iter().filter_map(|b| Some((parse_spec(&b.path)?.0, OnBox(c.store(b.place)?.clone())))).collect();
    let Some(at) = sites::now(&mut c, repo)? else {
        if let Some(label) = sites::gone(&mut c, repo) {
            take_down(&label, boxes.values());
        }
        return Ok("no site".into());
    };
    let (key, owner, signers) = (c.device_key(), c.owner(), c.signers());
    let worker = c.worker_key.ok_or("no storage Worker's key")?;
    let mut place = |wanted: &_, gen, held: &[[u8; 32]]| {
        // each box says its own room, and of the others what it heard
        let mut book = Book::default();
        for r in &reached {
            let direct = r.routes.iter().filter(|r| !matches!(r, commonty_storage_net::remote::Route::Relay(_))).cloned().collect();
            match reach::ask(&RemoteStore::new(r.key, key.clone(), direct), &worker) {
                Ok(b) => drop(book.merge(b)),
                Err(e) => eprintln!("no reach book from a box: {e}"),
            }
        }
        at.site.out.iter().for_each(|k| if let Some(r) = book.records.get_mut(k) { r.room = None });
        let keys: Vec<[u8; 32]> = reached.iter().map(|r| r.key).collect();
        let mine: BTreeSet<[u8; 32]> = keys.iter().copied().collect();
        let p = place_member(key.clone(), owner, wanted, gen, &book, &reached, &keys, &mine, held, None, &mut |_, _| vec![])?;
        let homes = commonty_storage::homes::homes_used(&p.boxes, &book.homes_of(&keys, &keys, now()));
        Ok((p, homes))
    };
    let mut tell = |b: &OnBox| sites::tell(&mut c, repo, b).map(|_| ());
    let ways = Ways { there: &|_| true, place: &mut place, tell: &mut tell };
    // as the app does where the fleet's file says `ownerOnly` (app/git, sites.rs)
    let mine_only = at.site.mine_only || std::env::var_os("COMMONTY_TEST_OWNER_ONLY").is_some();
    bring_up(&at.site.label, mine_only, &at.site.out, &signers, now(), &boxes, ways)
}
