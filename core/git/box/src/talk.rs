// Issues, pull requests and comments on a public repository (git.md,
// Collaboration), as a box takes them in: the owner's batches from their
// space (git/pub/<repo>/talk/<id>), and other members' from theirs
// (git/talk/<owner>/<repo>/talk/<id>, where they count against their writer).
// A batch is taken only when its name is its hash, its device signature
// checks against its author's account held here, its author is the space
// it was found in, and the repository's rules let that author post: who may
// post, blocks, locked conversations and a rate. What is taken is kept for
// good (a box that loses the writer's copy still serves it) and served for
// readers, who check it all again (commonty_git::talk).

use commonty_git::record::{hex, id_of, unhex32, Key};
use commonty_git::talk;
use commonty_git_core::collab::{self, Access, Body, Rung};
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::Signers;
use commonty_storage_net::service::signers_in;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// batches of one writer for one repository looked at in one pass, taken or
// not: a flood of batches that do not check out costs a pass this much
pub const MOST_PER_PASS: usize = 50;
// names collected from one writer's space in one pass, over all repositories
pub const MOST_NAMES: usize = 25_000;
// batches kept from one writer for one repository
pub const MOST_KEPT: usize = 20_000;
pub const ACCOUNT: &str = commonty_storage::account::ACCOUNT;

#[derive(Clone, Debug, Default)]
pub struct Talk {
    // the batches kept, by id
    pub batches: Arc<Vec<String>>,
    // their writers' account chains, by key (hex): readers check against them
    pub accounts: Arc<BTreeMap<String, Vec<u8>>>,
}

// every other member's batches for repositories, by (owner, repository):
// (writer, the batch's id)
pub fn found(spaces: &[(Key, Arc<dyn PieceStore>)]) -> BTreeMap<(Key, String), Vec<(Key, String)>> {
    let mut out: BTreeMap<(Key, String), Vec<(Key, String)>> = BTreeMap::new();
    for (writer, space) in spaces {
        let mut names = space.list("git/talk/").unwrap_or_default();
        names.sort();
        names.truncate(MOST_NAMES);
        for n in names {
            let mut parts = n.strip_prefix("git/talk/").unwrap_or("").split('/');
            let (Some(o), Some(r), Some("talk"), Some(id), None) = (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
            let (Some(owner), Some(_)) = (unhex32(o), unhex32(id)) else { continue };
            if owner == *writer || !commonty_git_core::name::repo_ok(r.as_bytes()) {
                continue;
            }
            out.entry((owner, r.to_string())).or_default().push((*writer, id.to_string()));
        }
    }
    out
}

fn get_checked(space: &dyn PieceStore, name: &str, id: &str) -> Option<Vec<u8>> {
    let b = space.get(name).ok()?;
    (hex(&id_of(&b)) == id).then_some(b)
}

// what a batch from someone other than the owner may not do, given the
// repository's records so far: None if it may be taken
pub fn refused(fold: &collab::Fold, writer: &Key, batch: &talk::Opened) -> Option<&'static str> {
    // who may post: 0 any member; collaborators only (none but the owner
    // here yet), members the owner follows (not known to boxes yet) and
    // closed all refuse, failing closed
    if fold.posting != 0 {
        return Some("the repository takes posts only from some people");
    }
    if fold.blocked.binary_search(writer).is_ok() {
        return Some("its writer is blocked here");
    }
    for r in &batch.records {
        let n = r.thread();
        let locked = fold.threads.iter().any(|t| t.number == n && t.locked != 0);
        let speaks = matches!(r, Body::Comment { .. } | Body::Line { .. } | Body::Review { .. });
        if locked && speaks {
            return Some("the conversation is locked");
        }
    }
    None
}

// Takes in what is new for one public repository and says what is kept.
// `kept` is the owner's scope of the box's own store.
pub fn intake(
    owner: &Key,
    repo: &str,
    rid: &[u8; 16],
    own: &Arc<dyn PieceStore>,
    others: &[(Key, String)],
    spaces: &BTreeMap<Key, Arc<dyn PieceStore>>,
    kept: &Arc<dyn PieceStore>,
) -> Talk {
    let base = format!("git/pub/{repo}/talk/");
    let signers_of = |k: &Key| -> Signers {
        match spaces.get(k) {
            Some(s) => signers_in(s.as_ref(), k),
            None => Signers { owner: [0; 32], root: None, devices: vec![] },
        }
    };
    // what was kept before, opened again (a revoked device's go)
    let mut held: Vec<(String, Key, Vec<u8>, talk::Opened)> = Vec::new();
    for n in kept.list(&base).unwrap_or_default() {
        let Some(id) = n.strip_prefix(&base) else { continue };
        let Some(b) = get_checked(kept.as_ref(), &n, id) else { continue };
        if let Ok(o) = talk::open(&b, rid, owner, &signers_of) {
            held.push((id.to_string(), o.author, b, o));
        }
    }
    let have: BTreeSet<String> = held.iter().map(|h| h.0.clone()).collect();
    // the owner's own: their space says who wrote them
    for n in own.list(&base).unwrap_or_default() {
        let Some(id) = n.strip_prefix(&base) else { continue };
        if have.contains(id) || unhex32(id).is_none() {
            continue;
        }
        let Some(b) = get_checked(own.as_ref(), &n, id) else { continue };
        match talk::open(&b, rid, owner, &signers_of) {
            Ok(o) if o.author == *owner => {
                if kept.put(&n, &b).is_ok() {
                    held.push((id.to_string(), o.author, b, o));
                }
            }
            Ok(_) => eprintln!("commonty-git-box: {repo}: {id} names another writer in the owner's space"),
            Err(e) => eprintln!("commonty-git-box: {repo}: {id}: {e}"),
        }
    }
    // the rules, from what is held: only the owner (Manage and above) sets
    // who may post, blocks and locks, and their batches are all in by now,
    // so what others add changes none of it and one fold serves the pass
    let mut recs = Vec::new();
    for (_, _, _, o) in &held {
        let batch: [u8; 16] = o.id[..16].try_into().unwrap_or([0; 16]);
        for (i, r) in o.records.iter().enumerate() {
            recs.push(collab::Rec { at: collab::Ref { batch, index: i as u16 }, author: o.author, time: o.header.time, stamp: None, body: r.clone() });
        }
    }
    let fold = collab::fold(&Access { public: true, rungs: vec![(*owner, Rung::Owner)], ..Default::default() }, &recs);
    let mut per: BTreeMap<Key, (usize, usize)> = BTreeMap::new();
    for (_, a, _, _) in &held {
        per.entry(*a).or_default().1 += 1;
    }
    let mut sorted = others.to_vec();
    sorted.sort();
    // A writer's copy of a batch that did not check out is noted, by writer
    // and id (another's copy of the same bytes is theirs to be judged on),
    // with the hash of the writer's account then: it is looked at again only
    // once that account changes (a device it was signed by may be added).
    let bad = format!("git/pub/{repo}/talk-bad/");
    let account_hash = |w: &Key| -> String {
        let b = spaces.get(w).and_then(|s| s.get(ACCOUNT).ok()).unwrap_or_default();
        hex(blake3::hash(&b).as_bytes())
    };
    let marked = |w: &Key, id: &str| -> bool {
        kept.get(&format!("{bad}{}.{id}", hex(w))).ok().is_some_and(|m| m == account_hash(w).as_bytes())
    };
    let mark = |w: &Key, id: &str| {
        let _ = kept.put(&format!("{bad}{}.{id}", hex(w)), account_hash(w).as_bytes());
    };
    for (writer, id) in sorted {
        if held.iter().any(|h| h.0 == id) || marked(&writer, &id) {
            continue;
        }
        let e = per.entry(writer).or_default();
        if e.0 >= MOST_PER_PASS || e.1 >= MOST_KEPT {
            continue;
        }
        // every look counts toward the pass's share, taken or not
        e.0 += 1;
        let Some(space) = spaces.get(&writer) else { continue };
        let name = format!("git/talk/{}/{repo}/talk/{id}", hex(owner));
        let Some(b) = get_checked(space.as_ref(), &name, &id) else {
            mark(&writer, &id);
            continue;
        };
        // a batch in someone else's repository names its writer: the space's
        let o = match talk::open(&b, rid, owner, &signers_of) {
            Ok(o) if o.author == writer && o.header.author == Some(writer) => o,
            Ok(_) => {
                mark(&writer, &id);
                continue;
            }
            Err(e) => {
                eprintln!("commonty-git-box: {repo}: {id}: {e}");
                mark(&writer, &id);
                continue;
            }
        };
        if let Some(why) = refused(&fold, &writer, &o) {
            eprintln!("commonty-git-box: {repo}: {id} not taken: {why}");
            continue;
        }
        if kept.put(&format!("{base}{id}"), &b).is_err() {
            continue;
        }
        e.1 += 1;
        held.push((id, writer, b, o));
    }
    let mut accounts = BTreeMap::new();
    if let Ok(b) = own.get(ACCOUNT) {
        accounts.insert(hex(owner), b);
    }
    for (_, a, _, _) in &held {
        if let Some(b) = spaces.get(a).and_then(|s| s.get(ACCOUNT).ok()) {
            accounts.insert(hex(a), b);
        }
    }
    let mut ids: Vec<String> = held.into_iter().map(|h| h.0).collect();
    ids.sort();
    Talk { batches: Arc::new(ids), accounts: Arc::new(accounts) }
}
