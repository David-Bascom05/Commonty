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
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// batches of one writer for one repository looked at in one pass, taken or
// not: a flood of batches that do not check out costs a pass this much
pub const MOST_PER_PASS: usize = 50;
// names collected from one writer's space in one pass, over all repositories
pub const MOST_NAMES: usize = 25_000;

// an account's signers, and the lines about its devices that left
type Stood = (Signers, Vec<Vec<u8>>);
// notes kept of one writer's batches that did not check out, per repository;
// past it nothing more is noted, and the pass's share alone bounds the work
pub const MOST_MARKS: usize = 1_000;
// batches kept from one writer for one repository
pub const MOST_KEPT: usize = 20_000;
pub const ACCOUNT: &str = commonty_storage::account::ACCOUNT;

#[derive(Clone, Debug, Default)]
pub struct Talk {
    // the batches kept, by id
    pub batches: Arc<Vec<String>>,
    // those that hold stars, with their writers: served apart, together, so
    // reading an issue never fetches them
    pub stars: Arc<Vec<(String, Key)>>,
    // their writers' account chains, by key (hex): readers check against them
    pub accounts: Arc<BTreeMap<String, Vec<u8>>>,
    // the other writers' lines of what stays of devices that left them
    pub left: Arc<BTreeMap<String, Vec<Vec<u8>>>>,
    // their records, for branch protection (openings without tickets checked)
    pub recs: Arc<Vec<collab::Rec>>,
    // the issues and pull requests as the site shows them: only those opened
    // with a number the counter gave, as the app's readers judge them
    pub shown: Arc<collab::Fold>,
}

// one star's batch, at most: a header, one small record and a signature
pub const MOST_STAR: usize = 512;
// the stars in one answer, in the bytes they take there; an app reads
// collabapp::MOST_ANSWER of it
pub const MOST_STARS_ANSWER: usize = commonty_git::collabapp::MOST_ANSWER / 4 * 3;

impl Talk {
    /// One page of the stars, and whether more follow. A page ends at PAGE of
    /// them or at MOST_STARS_ANSWER, so nobody's keep the others' from being
    /// read; one whose account alone is more than that is in none
    pub fn stars_page(&self, page: usize) -> (Vec<&(String, Key)>, bool) {
        let (mut out, mut at, mut size) = (Vec::new(), 1, 0);
        for s in self.stars.iter() {
            let Some(a) = self.accounts.get(&hex(&s.1)) else { continue };
            let left: usize = self.left.get(&hex(&s.1)).into_iter().flatten().map(|l| l.len() + 2).sum();
            let one = 2 * (MOST_STAR + 2 * s.1.len() + a.len() + left) + 32;
            if one > MOST_STARS_ANSWER {
                continue;
            }
            if out.len() == commonty_git::stars::PAGE || size + one > MOST_STARS_ANSWER {
                if at == page {
                    return (out, true);
                }
                (at, size) = (at + 1, 0);
                out.clear();
            }
            size += one;
            out.push(s);
        }
        (if at == page { out } else { Vec::new() }, false)
    }
}

fn recs_of(held: &[Held]) -> Vec<collab::Rec> {
    let mut recs = Vec::new();
    for (_, _, _, o) in held {
        let batch: [u8; 16] = o.id[..16].try_into().unwrap_or([0; 16]);
        for (i, r) in o.records.iter().enumerate() {
            recs.push(collab::Rec { at: collab::Ref { batch, index: i as u16 }, author: o.author, time: o.header.time, stamp: None, body: r.clone() });
        }
    }
    recs
}

// everyone a page names: who opened, spoke, reviewed, pushed or merged, whose
// fork it is from, who is assigned
pub fn people(f: &collab::Fold) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    for t in &f.threads {
        out.insert(t.author);
        out.extend(t.assignees.iter().chain(&t.reviewers));
        out.extend(t.comments.iter().map(|c| c.author));
        out.extend(t.reviews.iter().map(|r| r.author));
        out.extend(t.revisions.iter().map(|r| r.author));
        out.extend(t.merged.iter().map(|m| m.by));
        out.extend(t.head.iter().filter_map(|h| h.fork.as_ref()).map(|(k, _)| *k));
    }
    out.extend(f.stars.iter().filter(|s| s.listed).map(|s| s.who));
    out
}

// every other member's batches for repositories, by (owner, repository):
// (writer, the batch's id)
pub fn found(spaces: &[(Key, Arc<dyn PieceStore>)]) -> BTreeMap<(Key, String), Vec<(Key, String)>> {
    let mut out: BTreeMap<(Key, String), Vec<(Key, String)>> = BTreeMap::new();
    for (writer, space) in spaces {
        let mut names = space.list("git/talk/").unwrap_or_default();
        // lines about a device that left lie beside them and are none
        names.retain(|n| n.rsplit('/').nth(1) == Some("talk"));
        names.sort();
        names.truncate(MOST_NAMES);
        for n in names {
            let mut parts = n.strip_prefix("git/talk/").unwrap_or("").split('/');
            let (Some(o), Some(r), Some("talk"), Some(id), None) = (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
            let (Some(owner), Some(_)) = (unhex32(o), unhex32(id)) else { continue };
            if owner == *writer || !commonty_git_core::name::repo_ok(r.as_bytes()) || r != commonty_git_core::name::repo_key(r) {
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
    let star = commonty_git::stars::only(&batch.records);
    if star.is_none() {
        return Some("a star comes in a batch of its own");
    }
    // stars are anyone's who may read it, whoever may post
    if fold.posting != 0 && star != Some(true) {
        return Some("the repository takes posts only from some people");
    }
    if fold.blocked.binary_search(writer).is_ok() {
        return Some("its writer is blocked here");
    }
    if batch.records.iter().any(|r| matches!(r, Body::Set(s) if s.field == collab::Field::Star && s.seq > commonty_git::stars::MOST_CHANGES)) {
        return Some("a star changed too many times");
    }
    for r in &batch.records {
        let n = r.thread();
        let locked = fold.threads.binary_search_by_key(&n, |t| t.number).is_ok_and(|i| fold.threads[i].locked != 0);
        let speaks = matches!(r, Body::Comment { .. } | Body::Line { .. } | Body::Review { .. });
        if locked && speaks {
            return Some("the conversation is locked");
        }
    }
    None
}

// a batch kept: its id, its writer, its bytes, opened
type Held = (String, Key, Vec<u8>, talk::Opened);

// Takes in what is new for one public repository and says what is kept.
// `kept` is the owner's scope of the box's own store.
#[allow(clippy::too_many_arguments)]
pub fn intake(
    owner_signers: &Signers,
    repo: &str,
    rid: &[u8; 16],
    own: &Arc<dyn PieceStore>,
    others: &[(Key, String)],
    spaces: &BTreeMap<Key, Arc<dyn PieceStore>>,
    kept: &Arc<dyn PieceStore>,
    names_key: Option<&Key>,
) -> Talk {
    let owner = &owner_signers.owner;
    let base = format!("git/pub/{repo}/talk/");
    // each writer's, once a pass, with what stays of their devices that left
    let theirs = talk::theirs(owner, repo);
    let read: RefCell<BTreeMap<Key, Stood>> = RefCell::default();
    let signers_of = |k: &Key| -> Signers {
        if k == owner {
            return owner_signers.clone();
        }
        match spaces.get(k) {
            Some(s) => read.borrow_mut().entry(*k).or_insert_with(|| {
                let now = signers_in(s.as_ref(), k);
                let lines = commonty_git::left_public::lines(s.as_ref(), &theirs, &now);
                (commonty_git::left_public::with(&now, lines.values()), lines.into_values().collect())
            }).0.clone(),
            None => Signers { owner: [0; 32], root: None, devices: vec![], left: Default::default() },
        }
    };
    // what was kept before, opened again (a revoked device's go)
    let mut held: Vec<Held> = Vec::new();
    for n in kept.list(&base).unwrap_or_default() {
        let Some(id) = n.strip_prefix(&base) else { continue };
        let Some(b) = get_checked(kept.as_ref(), &n, id) else { continue };
        if let Ok(o) = talk::open(&b, rid, owner, &signers_of) {
            held.push((id.to_string(), o.author, b, o));
        }
    }
    // batches passed over, by writer and id: noted below
    let bad = format!("git/pub/{repo}/talk-bad/");
    let mut listed: BTreeSet<(Key, String)> = others.iter().cloned().collect();
    let mut account = own.get(ACCOUNT).unwrap_or_default();
    account.extend(commonty_git::left_public::names(own.as_ref(), &format!("git/pub/{repo}/")).into_iter().flat_map(String::into_bytes));
    let owner_hash = hex(blake3::hash(&account).as_bytes());
    let owned: BTreeSet<String> = held.iter().map(|h| h.0.clone()).collect();
    // the owner's own: their space says who wrote them
    for n in own.list(&base).unwrap_or_default() {
        let Some(id) = n.strip_prefix(&base) else { continue };
        if owned.contains(id) || unhex32(id).is_none() {
            continue;
        }
        listed.insert((*owner, id.to_string()));
        if kept.get(&format!("{bad}{}.{id}", hex(owner))).is_ok_and(|m| m == owner_hash.as_bytes()) {
            continue;
        }
        let Some(b) = get_checked(own.as_ref(), &n, id) else { continue };
        match talk::open(&b, rid, owner, &signers_of) {
            Ok(o) if o.author == *owner && commonty_git::stars::only(&o.records).is_none() => {
                eprintln!("commonty-git-box: {repo}: {id} not taken: a star comes in a batch of its own");
            }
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
    let recs = recs_of(&held);
    let fold = collab::fold(&Access { public: true, rungs: vec![(*owner, Rung::Owner)], ..Default::default() }, &recs);
    let mut sorted = others.to_vec();
    sorted.sort();
    // A writer's copy of a batch that did not check out is noted, by writer
    // and id (another's copy of the same bytes is theirs to be judged on),
    // with the hash of the writer's account then: it is looked at again only
    // once that account changes (a device it was signed by may be added).
    // The notes are read once a pass; those whose batch is gone from its
    // writer's space are dropped; at most MOST_MARKS a writer are kept.
    let mut marks: BTreeMap<(Key, String), Vec<u8>> = BTreeMap::new();
    let mut marks_of: BTreeMap<Key, usize> = BTreeMap::new();
    for n in kept.list(&bad).unwrap_or_default() {
        let Some((w, id)) = n.strip_prefix(&bad).and_then(|x| x.split_once('.')) else { continue };
        let Some(w) = unhex32(w) else {
            let _ = kept.delete(&n);
            continue;
        };
        if !listed.contains(&(w, id.to_string())) {
            let _ = kept.delete(&n);
            continue;
        }
        *marks_of.entry(w).or_default() += 1;
        marks.insert((w, id.to_string()), kept.get(&n).unwrap_or_default());
    }
    let mut hashes: BTreeMap<Key, String> = BTreeMap::new();
    let mut account_hash = |w: &Key| -> String {
        hashes
            .entry(*w)
            .or_insert_with(|| {
                let mut b = spaces.get(w).and_then(|s| s.get(ACCOUNT).ok()).unwrap_or_default();
                b.extend(spaces.get(w).into_iter().flat_map(|s| commonty_git::left_public::names(s.as_ref(), &theirs)).flat_map(String::into_bytes));
                hex(blake3::hash(&b).as_bytes())
            })
            .clone()
    };
    let mark = |w: &Key, id: &str, hash: &str, marks_of: &mut BTreeMap<Key, usize>| {
        let c = marks_of.entry(*w).or_default();
        if *c < MOST_MARKS {
            let _ = kept.put(&format!("{bad}{}.{id}", hex(w)), hash.as_bytes());
            *c += 1;
        }
    };
    // what the owner deleted of other people's: no longer kept nor served,
    // nor taken again (talk-gone/<id>)
    let gone = format!("git/pub/{repo}/talk-gone/");
    let mut deleted: BTreeSet<[u8; 16]> = BTreeSet::new();
    for t in &fold.threads {
        for c in t.comments.iter().filter(|c| c.hidden == 2 && c.author != *owner) {
            deleted.insert(c.at.batch);
        }
    }
    held.retain(|(id, a, _, o)| {
        let drop = *a != *owner && deleted.contains(&<[u8; 16]>::try_from(&o.id[..16]).unwrap_or([0; 16]));
        if drop {
            let _ = kept.delete(&format!("{base}{id}"));
            let _ = kept.put(&format!("{gone}{id}"), b"");
        }
        !drop
    });
    let mut per: BTreeMap<Key, (usize, usize)> = BTreeMap::new();
    for (_, a, _, _) in &held {
        per.entry(*a).or_default().1 += 1;
    }
    let mut have: BTreeSet<String> = held.iter().map(|h| h.0.clone()).collect();
    for (writer, id) in sorted {
        if have.contains(&id) {
            continue;
        }
        let e = per.entry(writer).or_default();
        if e.0 >= MOST_PER_PASS || e.1 >= MOST_KEPT {
            continue;
        }
        let hash = account_hash(&writer);
        if marks.get(&(writer, id.clone())).is_some_and(|m| *m == hash.as_bytes()) || kept.exists(&format!("{gone}{id}")).unwrap_or(false) {
            continue;
        }
        // every look counts toward the pass's share, taken or not
        e.0 += 1;
        let Some(space) = spaces.get(&writer) else { continue };
        let name = format!("git/talk/{}/{repo}/talk/{id}", hex(owner));
        let Some(b) = get_checked(space.as_ref(), &name, &id) else {
            mark(&writer, &id, &hash, &mut marks_of);
            continue;
        };
        // a batch in someone else's repository names its writer: the space's
        let o = match talk::open(&b, rid, owner, &signers_of) {
            Ok(o) if o.author == writer && o.header.author == Some(writer) => o,
            Ok(_) => {
                mark(&writer, &id, &hash, &mut marks_of);
                continue;
            }
            Err(e) => {
                eprintln!("commonty-git-box: {repo}: {id}: {e}");
                mark(&writer, &id, &hash, &mut marks_of);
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
        have.insert(id.clone());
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
    let shown: Vec<collab::Rec> = held.iter().flat_map(|(_, _, b, o)| talk::recs(o, rid, b, names_key, None)).collect();
    let shown = collab::fold(&talk::access(owner, true), &shown);
    // Of each member's stars only the one that counts is kept: those before it
    // say nothing any more, and are not looked at again
    let newest: BTreeSet<[u8; 16]> = shown.regs.iter().filter(|(r, _, _)| r.field == collab::Field::Star as u8).map(|(_, _, at)| at.batch).collect();
    held.retain(|(id, a, _, o)| {
        let old = commonty_git::stars::only(&o.records) == Some(true) && !newest.contains(&<[u8; 16]>::try_from(&o.id[..16]).unwrap_or([0; 16]));
        if old {
            let _ = kept.delete(&format!("{base}{id}"));
            let hash = if a == owner { owner_hash.clone() } else { account_hash(a) };
            mark(a, id, &hash, &mut marks_of);
        }
        !old
    });
    let recs = recs_of(&held);
    let (stars, rest): (Vec<Held>, Vec<Held>) = held.into_iter().partition(|h| commonty_git::stars::only(&h.3.records) == Some(true));
    let mut ids: Vec<String> = rest.into_iter().map(|h| h.0).collect();
    ids.sort();
    let mut stars: Vec<(String, Key)> = stars.into_iter().map(|h| (h.0, h.1)).collect();
    stars.sort();
    let left = read.into_inner().into_iter().filter(|(k, (_, l))| !l.is_empty() && accounts.contains_key(&hex(k))).map(|(k, (_, l))| (hex(&k), l)).collect();
    Talk { left: Arc::new(left), batches: Arc::new(ids), stars: Arc::new(stars), accounts: Arc::new(accounts), recs: Arc::new(recs), shown: Arc::new(shown) }
}
