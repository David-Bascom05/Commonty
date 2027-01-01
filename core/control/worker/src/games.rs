//! Game servers as the controller places them (docs/design/games.md, Where
//! they run, and the allowance; Chip in). A game server is a kept computer
//! of kind `game-server` on the `games` image, on its owner's private network
//! and on its own game network, node `<name>.<owner>` on both. Its orders go
//! to its box as a computer's do (compute.rs).
//!
//! On the owner's own boxes it is unlimited (My hardware only within the pin
//! share, as computers). On other people's boxes it runs on the owner's free
//! allowance (what their other things there do not take, less what they gave
//! away) plus what members chipped in to it, and a member runs at most the
//! fleet's `gamesElsewhere` there at once. A stopped server takes no
//! allowance; one its box put to sleep (auto-stop when empty) stays running
//! here, keeping its place and room, so a wake needs no admission.
use crate::compute::{Before, Candidate, Computers, Kept, Policy, Res, GAMES_OS, KIND_GAME, MOST, MOST_PER_MEMBER, OVERHEAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const GIB: u64 = 1 << 30;
/// chip-ins one server holds, at most
pub const MOST_CHIPS: usize = 64;
/// the login a game server's first boot makes, with the creating device's
/// SSH keys (for rescue: players reach the game, never a shell)
pub const LOGIN: &str = "owner";
/// what an invite list is signed under: commonty-network's `kept` INVITES
const INVITES: &[u8] = b"commonty network invites v1\0";
/// accounts one invite list names, at most (commonty-network's MOST_INVITED)
const MOST_INVITED: usize = 1000;

/// Cores and memory as a refusal says them: 12 GB of memory and 4 cores
fn said(r: Res) -> String {
    let tenths = |n: u64, one: u64| (n.saturating_mul(10) / one) as f64 / 10.0;
    let cores = tenths(r.cpu_millis, 1000);
    format!("{} GB of memory and {cores} core{}", tenths(r.memory, GIB), if cores == 1.0 { "" } else { "s" })
}

/// What a guest may still have on a box of `cap` whose `used` is taken: the
/// QEMU's own memory off it
fn free_of(cap: Res, used: Res) -> Res {
    cap.less(used).less(Res { cpu_millis: 0, memory: OVERHEAD })
}

/// What was found of one kind of place (the member's own boxes, or other
/// people's) when none of it had room
#[derive(Default)]
struct Full {
    /// the most one box there has free
    free: Option<Res>,
    /// a box there that offers enough, were nothing else on it
    fits: Option<String>,
    /// a box there on an older release that will offer enough once updated
    updated: Option<String>,
    /// every box there is known to be smaller than this needs, whatever its
    /// release offers of it
    small: bool,
}

impl Full {
    fn saw(&mut self, b: &Candidate, cap: Res, used: Res, need: Res) {
        let free = free_of(cap, used);
        let first = self.free.is_none();
        if self.free.is_none_or(|f| (free.memory, free.cpu_millis) > (f.memory, f.cpu_millis)) {
            self.free = Some(free);
        }
        if self.fits.is_none() && need.within(free_of(cap, Res::default())) {
            self.fits = Some(b.name.clone());
        }
        if self.updated.is_none() && b.once_updated().is_some_and(|will| need.within(free_of(will, Res::default()))) {
            self.updated = Some(b.name.clone());
        }
        let smaller = b.size.memory > 0 && !(need.memory <= b.size.memory && need.cpu_millis <= b.size.cpu_millis);
        self.small = smaller && (first || self.small);
    }
}

/// Why no box has room: what the server needs, the most free on which kind
/// of place, and what the member can do now. The app puts the game's name
/// for "this server". `any`: whether Any box would take it, for one who
/// chose My hardware only. Nothing is advised that would not help: a box may
/// be large enough and its release offer less, with nothing on it
fn no_room(need: Res, own: &Full, others: &Full, mine_only: bool, any: bool) -> Option<String> {
    let free = match (own.free, others.free) {
        (Some(o), Some(t)) => format!("{} on your boxes, and {} on other people's", said(o), said(t)),
        (Some(o), None) => format!("{} on your boxes", said(o)),
        (None, Some(t)) => format!("{} on other people's boxes", said(t)),
        (None, None) => return None,
    };
    let larger = |f: &Full| f.free.is_none() || f.small;
    let help = match (&own.fits, &others.fits) {
        (Some(b), _) if any => format!(" Stop something on {b}, or choose Any box."),
        (Some(b), _) => format!(" Stop something on {b} to make room."),
        (None, _) if any => " Any box has room for it.".into(),
        (None, Some(_)) if own.updated.is_none() => " It can start when something on another box stops, or on a larger box of yours.".into(),
        (None, _) => match own.updated.as_ref().or(others.updated.as_ref()) {
            Some(b) => format!(" {b} is large enough, but its older release offers servers only part of it: it can run this after its update."),
            None if !mine_only && larger(own) && larger(others) => " No box is large enough: it needs a larger one added.".into(),
            None => String::new(),
        },
    };
    Some(format!("this server needs {}. The most free on one box is {free}.{help}", said(need)))
}

/// What a member asks for (the app's Start on a game)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GameAsk {
    /// 16 lowercase hex digits, made by the app
    pub id: String,
    /// its name on the networks: `<name>.<member>.internal`
    pub name: String,
    /// the catalogue's id of the game
    pub game: String,
    /// at least the game's need (the app sends the catalogue's figures)
    pub cpu_millis: u64,
    pub memory: u64,
    /// one disk: a quarter of it (8 to 32 GiB) the system's, the rest the
    /// game's
    pub disk: u64,
    /// `any` or `myHardwareOnly`
    #[serde(rename = "where")]
    pub place: String,
    /// the creating device's SSH keys, let in as `owner`
    pub ssh_keys: Vec<String>,
}

/// A catalogue id: lowercase letters, digits and -, at most 64
pub fn game_ok(g: &str) -> bool {
    !g.is_empty() && g.len() <= 64 && g.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The system and game disks one disk of `disk` bytes makes: a quarter
/// (whole GiB, 8 to 32) and the rest
pub fn disks(disk: u64) -> (u64, u64) {
    let root = (disk / 4 / GIB).clamp(8, 32) * GIB;
    (root, disk.saturating_sub(root))
}

fn size_ok(cpu_millis: u64, memory: u64, disk: u64) -> Result<(), String> {
    if cpu_millis < 250 || !cpu_millis.is_multiple_of(250) || cpu_millis > 64_000 {
        return Err("cores in quarters, from a quarter to 64".into());
    }
    if memory < GIB / 2 || !memory.is_multiple_of(1 << 20) || memory > 512 * GIB {
        return Err("memory in whole MiB, from 512 MiB".into());
    }
    let (_, home) = disks(disk);
    if !disk.is_multiple_of(GIB) || home < GIB || disk > 16384 * GIB {
        return Err("a disk in whole GiB, from 9 GiB".into());
    }
    Ok(())
}

impl GameAsk {
    /// What the box checks again, heard at once
    pub fn check(&self) -> Result<(), String> {
        if !crate::compute::hex(&self.id, 16) {
            return Err("a server's id is 16 lowercase hex digits".into());
        }
        if !crate::compute::label_ok(&self.name) {
            return Err("a name of lowercase letters, digits and -, at most 40".into());
        }
        if !game_ok(&self.game) {
            return Err("a game from the catalogue".into());
        }
        size_ok(self.cpu_millis, self.memory, self.disk)?;
        if !matches!(self.place.as_str(), "any" | "myHardwareOnly") {
            return Err("where: any or myHardwareOnly".into());
        }
        if self.ssh_keys.is_empty() || self.ssh_keys.len() > 16 || self.ssh_keys.iter().any(|k| k.len() > 1024 || k.chars().any(char::is_control)) {
            return Err("one to 16 SSH keys, one line each".into());
        }
        Ok(())
    }

    pub fn res(&self) -> Res {
        Res { cpu_millis: self.cpu_millis, memory: self.memory }
    }
}

/// commonty-network's `NetId::of("game", thing)`, as hex: a game server's
/// own network, its players'
pub fn game_network(owner_hex: &str, name: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"commonty network v1\0");
    h.update(b"game");
    h.update([0]);
    h.update(crate::network::game_thing(owner_hex, name).as_bytes());
    hex::encode(h.finalize())
}

/// The owner and name a game server's thing names
pub fn thing_parts(thing: &str) -> Option<(&str, &str)> {
    let (owner, name) = thing.strip_prefix("game:")?.split_once(':')?;
    (crate::compute::hex(owner, 64) && crate::compute::label_ok(name)).then_some((owner, name))
}

/// A server's invite list as its owner's device signed it
/// (commonty-network's `kept::sign_invites`): the body is the list's JSON
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SignedInvites {
    pub body: String,
    pub by: String,
    pub sig: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invites {
    thing: String,
    version: u64,
    managers: Vec<String>,
    invited: Vec<String>,
}

/// Whether `giver` is on the server's invite list (invited or managing),
/// by a list signed by a device `speaks` says is its owner's: its version,
/// or why not
pub fn invited(signed: &SignedInvites, thing: &str, giver: &str, speaks: impl Fn(&[u8; 32]) -> bool) -> Result<u64, String> {
    use ed25519_dalek::{Signature, VerifyingKey};
    let mut by = [0u8; 32];
    hex::decode_to_slice(&signed.by, &mut by).map_err(|_| "the invite list's device does not read")?;
    let mut sig = [0u8; 64];
    hex::decode_to_slice(&signed.sig, &mut sig).map_err(|_| "the invite list's signature does not read")?;
    let key = VerifyingKey::from_bytes(&by).ok().filter(|k| !k.is_weak()).ok_or("the invite list's device is no key")?;
    let mut m = INVITES.to_vec();
    m.extend_from_slice(signed.body.as_bytes());
    key.verify_strict(&m, &Signature::from_bytes(&sig)).map_err(|_| "the invite list's signature is not its device's")?;
    if !speaks(&by) {
        return Err("the invite list is not signed by its owner's device".into());
    }
    let list: Invites = serde_json::from_str(&signed.body).map_err(|_| "the invite list does not read")?;
    if list.thing != thing || list.managers.len() + list.invited.len() > MOST_INVITED {
        return Err("the invite list is another server's".into());
    }
    if !list.invited.iter().chain(&list.managers).any(|a| a == giver) {
        return Err("you are not invited to that server".into());
    }
    Ok(list.version)
}

/// What its chip-ins give a server, all told
pub fn chipped(k: &Kept) -> Res {
    k.chips.values().fold(Res::default(), |r, c| r.add(*c))
}

/// What one of a member's things takes of their own allowance on other
/// people's boxes: a computer what it reserves while out of Trash; a game
/// server, while running, what its chip-ins leave
pub fn charge(k: &Kept) -> Res {
    if k.ours || k.trashed != 0 {
        Res::default()
    } else if k.kind == KIND_GAME {
        if k.running { k.held().less(chipped(k)) } else { Res::default() }
    } else {
        k.held()
    }
}

impl Computers {
    /// The member's game servers
    pub fn games_of<'a>(&'a self, owner: &'a str) -> impl Iterator<Item = (&'a String, &'a Kept)> {
        self.of(owner).filter(|(_, k)| k.kind == KIND_GAME)
    }

    /// What `account` gave to game servers, all told
    pub fn given(&self, account: &str) -> Res {
        self.kept.values().filter_map(|k| k.chips.get(account)).fold(Res::default(), |r, c| r.add(*c))
    }

    /// What the member's things on other people's boxes take of their
    /// allowance, all but `except`
    fn charged(&self, owner: &str, except: Option<&str>) -> Res {
        self.of(owner).filter(|(id, _)| Some(id.as_str()) != except).fold(Res::default(), |r, (_, k)| r.add(charge(k)))
    }

    /// What counts against the member's allowance, all but `except`: what
    /// their things on other people's boxes are charged, and what runs on
    /// those of their own whose size is in it
    fn runs(&self, owner: &str, except: Option<&str>) -> Res {
        let counted = self.allowances.get(owner);
        self.of(owner)
            .filter(|(id, k)| Some(id.as_str()) != except && k.ours && k.running && k.trashed == 0 && counted.is_some_and(|c| c.boxes.contains(&k.box_id)))
            .fold(self.charged(owner, except), |r, (_, k)| r.add(k.held()))
    }

    /// The member's allowance in all
    fn allowance(&self, owner: &str, policy: &Policy) -> Res {
        self.allowances.get(owner).map_or(policy.always_on, |c| c.all)
    }

    /// What the member may still take on other people's boxes for one more
    /// thing (all but `except`)
    pub fn free_elsewhere(&self, owner: &str, policy: &Policy, except: Option<&str>) -> Res {
        use commonty_compute_core::placement::elsewhere;
        Res::of(elsewhere(self.allowance(owner, policy).core(), self.given(owner).core(), self.runs(owner, except).core()))
    }

    /// The member's game servers running on other people's boxes (asleep
    /// ones too), all but `except`
    pub fn games_elsewhere(&self, owner: &str, except: Option<&str>) -> u64 {
        self.games_of(owner).filter(|(id, k)| Some(id.as_str()) != except && !k.ours && k.running && k.trashed == 0).count() as u64
    }

    /// Whether a game server of `res`, `chips` given to it, may run on
    /// other people's boxes now, beside the member's other things there
    fn elsewhere_ok(&self, owner: &str, res: Res, chips: Res, except: Option<&str>, policy: &Policy) -> Result<(), String> {
        use commonty_compute_core::placement::pool;
        if self.games_elsewhere(owner, except) >= policy.games_elsewhere {
            let there: Vec<&str> = self.games_of(owner).filter(|(id, k)| Some(id.as_str()) != except && !k.ours && k.running && k.trashed == 0).map(|(_, k)| k.name.as_str()).collect();
            let (most, s) = (policy.games_elsewhere, if policy.games_elsewhere == 1 { "" } else { "s" });
            return Err(format!("you may run {most} game server{s} at a time on other people's boxes, and {} runs there now: stop it first", there.join(", ")));
        }
        let room = pool(self.free_elsewhere(owner, policy, except).core(), &[chips.core()]).map(Res::of).unwrap_or_default();
        if !res.within(room) {
            return Err(format!(
                "this server needs {}. On other people's boxes your allowance has {} left for it: stop something of yours, or add a box",
                said(res),
                said(room)
            ));
        }
        Ok(())
    }

    /// Where a member's new game server goes: as a computer (a box that
    /// hosts them, KVM, the games image, room, the half rule on their own
    /// boxes for My hardware only), and on other people's boxes within the
    /// owner's allowance (the whole of every box they added) and the
    /// one-elsewhere rule, which counts nothing on their own. Their own box
    /// first, then the most memory free.
    pub fn choose_game<'a>(&self, owner: &str, ask: &GameAsk, boxes: &'a [Candidate], policy: &Policy) -> Result<&'a Candidate, String> {
        let mine_only = ask.place == "myHardwareOnly";
        let need = Res { cpu_millis: ask.cpu_millis, memory: ask.memory + OVERHEAD };
        let mut best: Option<(&Candidate, bool, u64)> = None;
        let mut why = "no box hosts game servers yet".to_string();
        // what was found full, and another rule's refusal, which is said
        // before it
        let (mut own, mut others) = (Full::default(), Full::default());
        let mut rule = None;
        for b in boxes {
            let Some(cap) = b.capacity() else { continue };
            if !b.active {
                continue;
            }
            if !(b.ours || (!mine_only && b.genuine)) {
                if mine_only {
                    why = "none of your boxes hosts game servers".into();
                }
                continue;
            }
            if !b.kvm || !b.images.iter().any(|i| i == GAMES_OS) {
                why = "no box that may run it has the games image ready".into();
                continue;
            }
            if mine_only && b.ours && !ask.res().within(self.reservable(owner, None, policy)) {
                rule = Some(self.past_half(owner, ask.res(), None, policy));
                continue;
            }
            let used = self.running_on(b.id).add(b.jobs);
            if !used.add(need).within(cap) {
                if b.ours { &mut own } else { &mut others }.saw(b, cap, used, ask.res());
                continue;
            }
            if !b.ours {
                if let Err(e) = self.elsewhere_ok(owner, ask.res(), Res::default(), None, policy) {
                    rule = Some(e);
                    continue;
                }
            }
            let room = cap.memory.saturating_sub(used.memory);
            if best.is_none_or(|(_, ours, f)| (b.ours, room) > (ours, f)) {
                best = Some((b, b.ours, room));
            }
        }
        if let Some((b, _, _)) = best {
            return Ok(b);
        }
        // My hardware only: whether Any box would take it is said, never supposed
        let any = mine_only && self.choose_game(owner, &GameAsk { place: "any".into(), ..ask.clone() }, boxes, policy).is_ok();
        if mine_only && !any {
            rule = rule.map(|r| r.replace("choose Any box, or ", ""));
        }
        Err(rule.or_else(|| no_room(ask.res(), &own, &others, mine_only, any)).unwrap_or(why))
    }

    /// The settings a game server's box is ordered with
    fn game_settings(id: &str, k: &Kept, member: &str) -> serde_json::Value {
        let node = format!("{}.{member}", k.name);
        let owner: [u8; 32] = hex::decode(&k.owner).ok().and_then(|v| v.try_into().ok()).unwrap_or_default();
        serde_json::json!({
            "id": id,
            "name": k.name,
            "os": GAMES_OS,
            "cpuMillis": k.res.cpu_millis,
            "memory": k.res.memory,
            "rootBytes": k.root_bytes,
            "homeBytes": k.home_bytes,
            "where": if k.mine_only { "myHardwareOnly" } else { "any" },
            "nested": false,
            "networks": [
                { "network": crate::compute::member_network(&owner), "node": node },
                { "network": game_network(&k.owner, &k.name), "node": node },
            ],
        })
    }

    /// A member's new game server on `on`, on their network and its game
    /// network as `<name>.<member>`, created and started there
    pub fn create_game(&mut self, owner: &[u8; 32], member: &str, ask: &GameAsk, on: &Candidate, now: u64) -> Result<(), String> {
        ask.check()?;
        let owner_hex = hex::encode(owner);
        if self.kept.contains_key(&ask.id) {
            return Err("a server with that id is kept already".into());
        }
        // one name on the member's network, computer or game server
        if self.of(&owner_hex).any(|(_, k)| k.name == ask.name) {
            return Err("you have a computer or server by that name already".into());
        }
        if self.of(&owner_hex).count() >= MOST_PER_MEMBER || self.kept.len() >= MOST {
            return Err("as many computers and servers as are kept".into());
        }
        let me = crate::compute::label(member);
        if me.is_empty() {
            return Err("your name makes no network name".into());
        }
        let (root_bytes, home_bytes) = disks(ask.disk);
        let k = Kept {
            owner: owner_hex,
            name: ask.name.clone(),
            os: GAMES_OS.into(),
            image: None,
            res: ask.res(),
            mine_only: ask.place == "myHardwareOnly",
            ours: on.ours,
            box_id: on.id,
            box_key: on.key.clone(),
            running: true,
            trashed: 0,
            unmade: false,
            purging: false,
            closing: false,
            trashed_by_close: false,
            closing_confirmed: false,
            failed: String::new(),
            root_bytes,
            home_bytes,
            kind: KIND_GAME.into(),
            game: ask.game.clone(),
            chips: BTreeMap::new(),
            invites_seen: 0,
            resizing: None,
            resize_failed: false,
        };
        let settings = Self::game_settings(&ask.id, &k, &me);
        self.push(on.id, &on.key, serde_json::json!({ "do": "create", "settings": settings, "user": LOGIN, "ssh_keys": ask.ssh_keys }), now)?;
        self.push(on.id, &on.key, serde_json::json!({ "do": "start", "id": ask.id }), now)?;
        self.kept.insert(ask.id.clone(), k);
        Ok(())
    }

    /// Whether an order `what` of `id` waits for its box still
    fn game_order_waits(&self, k: &Kept, id: &str, what: &str, now: u64) -> bool {
        self.boxes.get(&k.box_id.to_string()).is_some_and(|o| {
            o.waiting.iter().filter(|w| w.live(now)).any(|w| {
                serde_json::from_str::<serde_json::Value>(&w.order).is_ok_and(|v| {
                    v["do"] == what && (v["id"] == id || v["settings"]["id"] == id)
                })
            })
        })
    }

    /// A resize no order waits for now, its outcome unknown or its order
    /// run out, is settled: kept at the larger of each size (what it was
    /// charged meanwhile; the disks only grow), so no server stays resizing.
    /// Returns whether one was.
    pub fn settle_resizes(&mut self, now: u64) -> bool {
        !self.settled_resizes(now).is_empty()
    }

    // the servers whose resize was settled
    fn settled_resizes(&mut self, now: u64) -> Vec<String> {
        let ids: Vec<String> = self.kept.iter().filter(|(id, k)| k.resizing.is_some() && !self.game_order_waits(k, id, "resize", now)).map(|(id, _)| id.clone()).collect();
        for id in &ids {
            let k = self.kept.get_mut(id).expect("listed");
            let b = k.resizing.take().expect("listed");
            k.res = Res { cpu_millis: k.res.cpu_millis.max(b.res.cpu_millis), memory: k.res.memory.max(b.res.memory) };
            k.root_bytes = k.root_bytes.max(b.root_bytes);
            k.home_bytes = k.home_bytes.max(b.home_bytes);
            if k.failed.is_empty() {
                k.failed = "its box never said whether it took the resize: kept at the larger size".into();
            }
        }
        ids
    }

    /// After a box's outcomes: resizes no longer waited for are settled, and
    /// each game server running on other people's boxes whose resize was
    /// settled or refused now stops if its pool does not cover the size it
    /// is left with. No other server is looked at: when a box of its
    /// owner's stops counting, what runs is not stopped (compute.md,
    /// Allowance). Returns whether anything changed.
    pub fn settle_games(&mut self, policy: &Policy, now: u64) -> bool {
        let settled = self.settled_resizes(now);
        let mut any = !settled.is_empty();
        let refused = std::mem::take(&mut self.refused_resizes);
        for id in refused.into_iter().chain(settled) {
            if self.kept.get(&id).is_some_and(|k| k.kind == KIND_GAME) {
                any |= self.stop_if_short(&id, policy, now);
            }
        }
        any
    }

    /// Whether `k` (as it would be) may run on its box now: room there
    /// beside the rest, and on other people's boxes the allowance
    fn admit_game(&self, id: &str, k: &Kept, boxes: &[Candidate], policy: &Policy) -> Result<(), String> {
        self.room_there(id, k, boxes)?;
        if !k.ours {
            self.elsewhere_ok(&k.owner, k.held(), chipped(k), Some(id), policy)?;
        }
        Ok(())
    }

    /// Why My hardware only takes no more: past half of all their boxes
    fn past_half(&self, owner: &str, need: Res, except: Option<&str>, policy: &Policy) -> String {
        format!(
            "this server needs {}. My hardware only takes up to half of what your boxes have, all together, and {} of that is left: choose Any box, or delete something kept there",
            said(need),
            said(self.reservable(owner, except, policy))
        )
    }

    /// Whether game server `id`, as `k`, has room on its box beside the rest
    pub(crate) fn room_there(&self, id: &str, k: &Kept, boxes: &[Candidate]) -> Result<(), String> {
        if let Some((b, cap)) = boxes.iter().find(|b| b.id == k.box_id).and_then(|b| Some((b, b.capacity()?))) {
            let jobs = b.jobs;
            let mut used = self.running_on(k.box_id).add(jobs);
            if let Some(old) = self.kept.get(id).filter(|o| o.running && o.trashed == 0) {
                used = used.less(Res { cpu_millis: old.held().cpu_millis, memory: old.held().memory + OVERHEAD });
            }
            if !used.add(Res { cpu_millis: k.held().cpu_millis, memory: k.held().memory + OVERHEAD }).within(cap) {
                let help = if !k.held().within(free_of(cap, Res::default())) {
                    "It is too small for that size, even empty."
                } else if k.ours {
                    "Stop something else there first."
                } else {
                    "It can start when something else there stops."
                };
                return Err(format!("this server needs {}. Its box, {}, has {} free. {help}", said(k.held()), b.name, said(free_of(cap, used))));
            }
        }
        Ok(())
    }

    /// The member starts, stops, restarts, deletes (to Trash), restores,
    /// purges or resizes one of their game servers. A start on other
    /// people's boxes is admitted again; a resize takes cores and memory at
    /// its next start, and its disk only grows. Deleting gives the chip-ins
    /// back. Returns it as kept now.
    #[allow(clippy::too_many_arguments)]
    pub fn change_game(&mut self, owner: &[u8; 32], member: &str, id: &str, what: &str, size: Option<(u64, u64, u64)>, boxes: &[Candidate], policy: &Policy, now: u64) -> Result<Kept, String> {
        let owner_hex = hex::encode(owner);
        self.settle_resizes(now);
        let k = self.kept.get(id).filter(|k| k.owner == owner_hex && k.kind == KIND_GAME).cloned().ok_or("no game server of yours by that id")?;
        match what {
            "start" | "restart" if !k.running && k.trashed == 0 && !k.unmade && !k.purging => {
                self.admit_game(id, &Kept { running: true, ..k.clone() }, boxes, policy)?;
            }
            "resize" => {
                let (cpu_millis, memory, disk) = size.ok_or("a resize names cores, memory and disk")?;
                size_ok(cpu_millis, memory, disk)?;
                if k.trashed != 0 || k.purging {
                    return Err("that server is in Trash".into());
                }
                if k.resizing.is_some() && self.game_order_waits(&k, id, "resize", now) {
                    return Err("a resize of it is under way".into());
                }
                let (root_bytes, home_bytes) = disks(disk);
                if root_bytes < k.root_bytes || home_bytes < k.home_bytes {
                    return Err("a disk only grows".into());
                }
                // a resize never answered was settled above, at the larger size
                let before = Before { res: k.res, root_bytes: k.root_bytes, home_bytes: k.home_bytes };
                let to = Kept { res: Res { cpu_millis, memory }, root_bytes, home_bytes, resizing: Some(before), ..k.clone() };
                if to.running {
                    self.admit_game(id, &to, boxes, policy)?;
                }
                // one reserved past the share stays, and may shrink: only a
                // change that takes more must fit it
                let grows = cpu_millis > k.res.cpu_millis || memory > k.res.memory;
                if to.mine_only && to.ours && grows && !to.res.within(self.reservable(&to.owner, Some(id), policy)) {
                    return Err(self.past_half(&to.owner, to.res, Some(id), policy));
                }
                let me = crate::compute::label(member);
                let settings = Self::game_settings(id, &to, &me);
                // a running one is restarted to its new size at once: it
                // never runs at one size while charged for another
                let orders = if to.running { 3 } else { 1 };
                let waiting = self.boxes.get(&to.box_id.to_string()).map_or(0, |o| o.waiting.iter().filter(|w| w.live(now)).count());
                if waiting + orders > crate::compute::MOST_WAITING {
                    return Err("that box has as many orders waiting as it takes; try again later".into());
                }
                self.push(to.box_id, &to.box_key, serde_json::json!({ "do": "resize", "settings": settings }), now)?;
                if to.running {
                    self.push(to.box_id, &to.box_key, serde_json::json!({ "do": "stop", "id": id }), now)?;
                    self.push(to.box_id, &to.box_key, serde_json::json!({ "do": "start", "id": id }), now)?;
                }
                self.kept.insert(id.to_string(), to.clone());
                return Ok(to);
            }
            "start" | "stop" | "restart" | "delete" | "restore" | "purge" => {}
            _ => return Err("start, stop, restart, resize, delete, restore or purge".into()),
        }
        let mut k = self.change_kind(owner, id, what, KIND_GAME, now)?;
        if what == "delete" && !k.chips.is_empty() {
            k.chips.clear();
            self.kept.insert(id.to_string(), k.clone());
        }
        Ok(k)
    }

    /// Member `giver` sets what they give the game server `thing` to
    /// `amount` (nothing: all taken back). Giving needs access (`access`,
    /// checked by the caller) and never passes the giver's own allowance
    /// (`placement::chip_in_allowed`); taking back needs nothing. A running
    /// server on other people's boxes that no longer fits is stopped (its
    /// box backs its world up as it stops). Returns its id, it as kept now,
    /// and whether it was stopped.
    pub fn chip_in(&mut self, giver: &str, thing: &str, amount: Res, access: impl FnOnce(&Kept) -> Result<u64, String>, policy: &Policy, now: u64) -> Result<(String, Kept, bool), String> {
        use commonty_compute_core::placement::chip_in_allowed;
        let (owner, name) = thing_parts(thing).ok_or("a game server's thing: game:<owner>:<name>")?;
        if !amount.cpu_millis.is_multiple_of(250) || !amount.memory.is_multiple_of(1 << 20) {
            return Err("cores in quarters, memory in whole MiB".into());
        }
        if owner == giver {
            return Err("your own server draws on your allowance already".into());
        }
        // one answer for a server that is not there and one the asker may
        // not reach: nobody learns of a server they were not invited to
        let unknown = || "no such game server".to_string();
        let (id, mut k) = self.games_of(owner).find(|(_, k)| k.name == name).map(|(id, k)| (id.clone(), k.clone())).ok_or_else(unknown)?;
        let now_given = k.chips.get(giver).copied();
        // taking back is a giver's alone: anyone else hears of no server
        if now_given.is_none() && amount == Res::default() {
            return Err(unknown());
        }
        if now_given.is_some_and(|g| amount.within(g)) {
            // taking back what one gave needs nothing more
            if amount == Res::default() {
                k.chips.remove(giver);
            } else {
                k.chips.insert(giver.to_string(), amount);
            }
        } else {
            let version = access(&k).map_err(|_| unknown())?;
            let now_given = now_given.unwrap_or_default();
            if k.trashed != 0 || k.purging {
                return Err("that server is in Trash".into());
            }
            if !k.chips.contains_key(giver) && k.chips.len() >= MOST_CHIPS {
                return Err(format!("{MOST_CHIPS} members have chipped in to it already"));
            }
            if version < k.invites_seen {
                return Err("an older invite list than one already seen".into());
            }
            k.invites_seen = version;
            // the giver's own: the allowance less all they run
            let own = self.allowance(giver, policy).less(self.runs(giver, None));
            let others = self.given(giver).less(now_given);
            if !chip_in_allowed(true, own.core(), others.core(), amount.core()) {
                return Err("more than your allowance on other people's boxes has left".into());
            }
            k.chips.insert(giver.to_string(), amount);
        }
        self.kept.insert(id.clone(), k);
        let stop = self.stop_if_short(&id, policy, now);
        Ok((id.clone(), self.kept[&id].clone(), stop))
    }

    /// Stops game server `id` if it runs on other people's boxes and its
    /// pool no longer covers it (its box backs its world up as it stops)
    /// The stop goes whatever waits for the box already: taking back and
    /// revoking never wait on room for orders.
    fn stop_if_short(&mut self, id: &str, policy: &Policy, now: u64) -> bool {
        let Some(k) = self.kept.get(id).cloned() else { return false };
        if !k.running || k.ours || k.trashed != 0 || charge(&k).within(self.free_elsewhere(&k.owner, policy, Some(id))) {
            return false;
        }
        self.push_anyway(k.box_id, &k.box_key, serde_json::json!({ "do": "stop", "id": id }), now);
        self.kept.insert(id.to_string(), Kept { running: false, ..k });
        true
    }

    /// Chip-ins of givers `member` no longer holds (banned, removed: a
    /// member's access to run work) go, and a server that then falls short
    /// stops. Returns whether anything changed (only then is anything
    /// written).
    pub fn drop_chips(&mut self, member: impl Fn(&str) -> bool, policy: &Policy, now: u64) -> bool {
        let gone: Vec<(String, String)> = self
            .kept
            .iter()
            .flat_map(|(id, k)| k.chips.keys().filter(|g| !member(g)).map(move |g| (id.clone(), g.clone())))
            .collect();
        for (id, g) in &gone {
            if let Some(k) = self.kept.get_mut(id) {
                k.chips.remove(g);
            }
        }
        for (id, _) in &gone {
            self.stop_if_short(id, policy, now);
        }
        !gone.is_empty()
    }

    /// The servers `giver` chipped in to: id and what they gave
    pub fn chipped_in_by<'a>(&'a self, giver: &'a str) -> impl Iterator<Item = (&'a String, &'a Kept, Res)> {
        self.kept.iter().filter_map(move |(id, k)| k.chips.get(giver).map(|r| (id, k, *r)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SSH: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";

    fn ask(id: &str, name: &str) -> GameAsk {
        GameAsk {
            id: id.into(),
            name: name.into(),
            game: "terraria-vanilla".into(),
            cpu_millis: 1000,
            memory: 2 * GIB,
            disk: 16 * GIB,
            place: "any".into(),
            ssh_keys: vec![SSH.into()],
        }
    }

    fn cand(id: u64, ours: bool, genuine: bool) -> Candidate {
        Candidate {
            id,
            key: hex::encode([id as u8; 32]),
            name: format!("home{id}"),
            active: true,
            ours,
            genuine,
            capabilities: vec!["compute".into(), "compute-cpu:16000".into(), "compute-memory:65536".into()],
            kvm: true,
            images: vec!["games".into(), "nixos".into()],
            jobs: Default::default(),
            size: Default::default(),
        }
    }

    // a game server is not placed, started or resized onto memory CI jobs
    // hold
    #[test]
    fn a_game_server_never_takes_what_ci_jobs_hold() {
        let p = Policy::default();
        let free = cand(1, true, false);
        let mut busy = free.clone();
        busy.capabilities.push("compute-shared".into());
        busy.jobs = Res { cpu_millis: 1000, memory: 63 * GIB };
        let mut c = Computers::default();
        let ask = ask("0123456789abcdef", "craft");
        let refused = c.choose_game(&hex::encode(A), &ask, std::slice::from_ref(&busy), &p).map(|b| b.id).unwrap_err();
        assert_eq!(refused, "this server needs 2 GB of memory and 1 core. The most free on one box is 0.7 GB of memory and 15 cores on your boxes. Stop something on home1 to make room.");
        c.create_game(&A, "alice", &ask, &free, 100).unwrap();
        let id = "0123456789abcdef";
        let mut change = |what: &str, size, on: &Candidate| c.change_game(&A, "alice", id, what, size, std::slice::from_ref(on), &p, 101).map(|_| ());
        assert_eq!(change("resize", Some((1000, 4 * GIB, 16 * GIB)), &busy).unwrap_err(), "this server needs 4 GB of memory and 1 core. Its box, home1, has 0.7 GB of memory and 15 cores free. Stop something else there first.");
        change("stop", None, &free).unwrap();
        assert!(change("start", None, &busy).unwrap_err().starts_with("this server needs 2 GB of memory and 1 core. Its box, home1, has"));
        change("start", None, &free).unwrap();
    }

    fn orders(c: &Computers, box_id: u64, after: u64) -> Vec<(u64, serde_json::Value)> {
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let mut out = vec![];
        let mut after = after;
        loop {
            let got = c.answer(box_id, after, &"06".repeat(32), 1, 100, &signer).unwrap();
            if got.is_empty() {
                return out;
            }
            for e in got {
                after = e.sequence;
                out.push((e.sequence, serde_json::from_str(&e.payload).unwrap()));
            }
        }
    }

    // the box takes every order waiting
    fn ack(c: &mut Computers, box_id: u64) {
        let all = orders(c, box_id, 0);
        for chunk in all.chunks(crate::compute::MOST_DONE) {
            c.outcomes(box_id, &chunk.iter().map(|(s, _)| crate::compute::Done { seq: *s, error: None, unknown: false }).collect::<Vec<_>>()).unwrap();
        }
    }

    const A: [u8; 32] = [1; 32];
    const B: [u8; 32] = [2; 32];
    const C: [u8; 32] = [3; 32];

    #[test]
    fn the_game_network_is_the_networks_own() {
        // pinned: commonty-network's NetId::of("game", b"game:0101..01:craft")
        // (checked against the crate itself in core/network/testing)
        let owner = hex::encode(A);
        assert_eq!(game_network(&owner, "craft"), {
            let mut h = Sha256::new();
            h.update(format!("commonty network v1\0game\0game:{owner}:craft").as_bytes());
            hex::encode(h.finalize())
        });
        assert_eq!(game_network(&owner, "craft"), "09f5446e11074490388869bffad7abd5a6a9a5099f262705e8f78a508f63040b");
        assert_ne!(game_network(&owner, "craft"), crate::compute::member_network(&A));
        assert_eq!(thing_parts(&format!("game:{owner}:craft")), Some((owner.as_str(), "craft")));
        assert_eq!(thing_parts("game:01:craft"), None);
    }

    // Restart powers the VM off and on again; Stop only off, and its server
    // is kept as not running, which no player's packet wakes
    #[test]
    fn restart_starts_again_and_stop_stays_off() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, true, true);
        let id = "0123456789abcdef";
        c.create_game(&A, "alice", &ask(id, "craft"), &fleet, 100).unwrap();
        ack(&mut c, 5);
        let mut after = |what: &str| {
            c.change_game(&A, "alice", id, what, None, std::slice::from_ref(&fleet), &p, 101).unwrap();
            let did: Vec<String> = orders(&c, 5, 0).iter().map(|(_, v)| v["do"].as_str().unwrap().into()).collect();
            ack(&mut c, 5);
            (did, c.kept[id].running)
        };
        assert_eq!(after("restart"), (vec!["stop".into(), "start".into()], true));
        assert_eq!(after("stop"), (vec!["stop".into()], false));
    }

    #[test]
    fn placed_on_the_games_image_and_both_networks() {
        let mut c = Computers::default();
        let p = Policy::default();
        let mut plain = cand(4, false, true);
        plain.images = vec!["nixos".into()];
        let a = ask("0123456789abcdef", "craft");
        assert!(c.choose_game(&hex::encode(A), &a, std::slice::from_ref(&plain), &p).unwrap_err().contains("games image"));
        let fleet = cand(5, false, true);
        let mine = cand(6, true, false);
        let on = c.choose_game(&hex::encode(A), &a, &[fleet.clone(), mine.clone()], &p).unwrap().clone();
        assert_eq!(on.id, 6, "the member's own first");
        c.create_game(&A, "Alice B", &a, &on, 100).unwrap();
        let k = &c.kept["0123456789abcdef"];
        assert_eq!((k.kind.as_str(), k.game.as_str(), k.os.as_str(), k.root_bytes, k.home_bytes), (KIND_GAME, "terraria-vanilla", "games", 8 * GIB, 8 * GIB));
        let got = orders(&c, 6, 0);
        let create = &got[0].1;
        assert_eq!(create["do"], "create");
        assert_eq!(create["user"], LOGIN);
        let s = &create["settings"];
        assert_eq!(s["os"], "games");
        assert_eq!(s["networks"], serde_json::json!([
            { "network": crate::compute::member_network(&A), "node": "craft.alice-b" },
            { "network": game_network(&hex::encode(A), "craft"), "node": "craft.alice-b" },
        ]));
        // the shape commonty-compute-box's Computer takes, with Os::Games
        let mut keys: Vec<&str> = s.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["cpuMillis", "homeBytes", "id", "memory", "name", "nested", "networks", "os", "rootBytes", "where"]);
        assert_eq!(got[1].1, serde_json::json!({ "do": "start", "id": "0123456789abcdef" }));
        // one name on the member's network: a computer may not take it
        assert!(c.create_game(&A, "Alice B", &ask("1123456789abcdef", "craft"), &on, 100).is_err());
        // My hardware only never leaves
        let only = GameAsk { place: "myHardwareOnly".into(), ..ask("2123456789abcdef", "two") };
        assert!(c.choose_game(&hex::encode(A), &only, std::slice::from_ref(&fleet), &p).is_err());
        for bad in [
            GameAsk { game: "Terraria".into(), ..a.clone() },
            GameAsk { disk: 8 * GIB, ..a.clone() },
            GameAsk { cpu_millis: 300, ..a.clone() },
            GameAsk { ssh_keys: vec![], ..a.clone() },
            GameAsk { name: "-x".into(), ..a.clone() },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        assert_eq!(disks(200 * GIB), (32 * GIB, 168 * GIB));
        assert_eq!(disks(40 * GIB), (10 * GIB, 30 * GIB));
    }

    #[test]
    fn computers_and_game_servers_are_kept_apart() {
        let mut c = Computers::default();
        let p = Policy::default();
        let on = cand(5, false, true);
        c.create_game(&A, "alice", &ask("0123456789abcdef", "craft"), &on, 100).unwrap();
        let comp = crate::compute::Ask {
            id: "1123456789abcdef".into(), name: "dev".into(), os: "nixos".into(), image: None, cpu_millis: 250, memory: GIB / 2,
            root_bytes: 8 * GIB, home_bytes: GIB, place: "any".into(), user: "dana".into(), ssh_keys: vec![SSH.into()],
        };
        c.create(&A, "alice", &comp, &on, 100).unwrap();
        assert!(c.change(&A, "0123456789abcdef", "stop", 101).is_err(), "a computer's ask never reaches a game server");
        assert!(c.change_game(&A, "alice", "1123456789abcdef", "stop", None, std::slice::from_ref(&on), &p, 101).is_err(), "nor a game server's a computer");
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "rebuild", None, std::slice::from_ref(&on), &p, 101).is_err());
        assert_eq!(c.games_of(&hex::encode(A)).count(), 1);
        // a computer's ask never names the games image
        assert!(crate::compute::Ask { os: "games".into(), ..comp }.check().is_err());
    }

    #[test]
    fn one_running_elsewhere_and_the_allowance() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let mine = cand(6, true, false);
        let owner = hex::encode(A);
        // 2 cores and 4 GB on others' boxes: a 5 GB server does not fit
        let big = GameAsk { cpu_millis: 2000, memory: 5 * GIB, ..ask("0123456789abcdef", "big") };
        assert!(c.choose_game(&owner, &big, std::slice::from_ref(&fleet), &p).unwrap_err().contains("allowance"));
        let one = GameAsk { cpu_millis: 1000, memory: 2 * GIB, ..ask("0123456789abcdef", "one") };
        c.create_game(&A, "alice", &one, &fleet, 100).unwrap();
        let two = ask("1123456789abcdef", "two");
        assert!(c.choose_game(&owner, &two, std::slice::from_ref(&fleet), &p).unwrap_err().contains("1 game server at a time"));
        // the number is the fleet's
        let more = Policy { games_elsewhere: 2, ..p.clone() };
        assert!(c.choose_game(&owner, &two, std::slice::from_ref(&fleet), &more).is_ok());
        // on their own hardware, as many as fit
        assert_eq!(c.choose_game(&owner, &two, &[fleet.clone(), mine.clone()], &p).unwrap().id, 6);
        c.create_game(&A, "alice", &two, &mine, 100).unwrap();
        // stopped, it takes no allowance and leaves the place free
        c.change_game(&A, "alice", "0123456789abcdef", "stop", None, std::slice::from_ref(&fleet), &p, 101).unwrap();
        assert_eq!(c.free_elsewhere(&owner, &p, None), p.always_on);
        let three = GameAsk { cpu_millis: 2000, memory: 4 * GIB, ..ask("2123456789abcdef", "three") };
        c.create_game(&A, "alice", &three, &fleet, 102).unwrap();
        // started again it is admitted again: one elsewhere, and no room left
        let e = c.change_game(&A, "alice", "0123456789abcdef", "start", None, std::slice::from_ref(&fleet), &p, 103).unwrap_err();
        assert!(e.contains("at a time"), "{e}");
        c.change_game(&A, "alice", "2123456789abcdef", "stop", None, std::slice::from_ref(&fleet), &p, 104).unwrap();
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "start", None, std::slice::from_ref(&fleet), &p, 105).unwrap().running);
        // a computer on others' boxes takes from the same allowance
        let comp = crate::compute::Ask {
            id: "3123456789abcdef".into(), name: "dev".into(), os: "nixos".into(), image: None, cpu_millis: 1500, memory: 2 * GIB,
            root_bytes: 8 * GIB, home_bytes: GIB, place: "any".into(), user: "dana".into(), ssh_keys: vec![SSH.into()],
        };
        assert!(c.choose(&owner, &comp, std::slice::from_ref(&fleet), &p).unwrap_err().contains("allowance"));
        // a resize past the allowance of a running one is refused; stopped it is kept for its next start
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "resize", Some((2000, 5 * GIB, 16 * GIB)), std::slice::from_ref(&fleet), &p, 106).is_err());
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "resize", Some((1000, 2 * GIB, 8 * GIB)), std::slice::from_ref(&fleet), &p, 106).unwrap_err().contains("9 GiB"));
        let k = c.change_game(&A, "alice", "0123456789abcdef", "resize", Some((2000, 4 * GIB, 40 * GIB)), std::slice::from_ref(&fleet), &p, 106).unwrap();
        assert_eq!((k.res.memory, k.root_bytes, k.home_bytes), (4 * GIB, 10 * GIB, 30 * GIB));
        // running, it is restarted to the new size: resize, stop, start
        let all = orders(&c, 5, 0);
        assert_eq!(all[all.len() - 2..].iter().map(|(_, v)| v["do"].as_str().unwrap()).collect::<Vec<_>>(), ["stop", "start"]);
        let last = all[all.len() - 3].1.clone();
        assert_eq!((last["do"].as_str(), last["settings"]["os"].as_str(), last["settings"]["homeBytes"].as_u64()), (Some("resize"), Some("games"), Some(30 * GIB)));
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "resize", Some((2000, 4 * GIB, 48 * GIB)), std::slice::from_ref(&fleet), &p, 107).unwrap_err().contains("under way"));
        ack(&mut c, 5);
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "resize", Some((2000, 4 * GIB, 16 * GIB)), std::slice::from_ref(&fleet), &p, 107).unwrap_err().contains("only grows"));
    }

    // what a box says when it put a server to sleep is never told here: it
    // stays running, holding its place, so a wake is no new admission
    #[test]
    fn asleep_is_running() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        c.create_game(&A, "alice", &ask("0123456789abcdef", "craft"), &fleet, 100).unwrap();
        let got = orders(&c, 5, 0);
        c.outcomes(5, &got.iter().map(|(s, _)| crate::compute::Done { seq: *s, error: None, unknown: false }).collect::<Vec<_>>()).unwrap();
        assert!(c.kept["0123456789abcdef"].running);
        assert_eq!(c.games_elsewhere(&hex::encode(A), None), 1);
        assert!(c.choose_game(&hex::encode(A), &ask("1123456789abcdef", "two"), std::slice::from_ref(&fleet), &p).is_err());
    }

    /// Alice's allowance, from boxes of hers as big as `all`
    fn added(c: &mut Computers, all: Res) {
        c.allowances.insert(hex::encode(A), crate::compute::Counted { all, boxes: [6].into(), own: all });
    }

    const SATISFACTORY: Res = Res { cpu_millis: 4000, memory: 12 * GIB };

    fn satisfactory(id: &str) -> GameAsk {
        GameAsk { cpu_millis: SATISFACTORY.cpu_millis, memory: SATISFACTORY.memory, ..ask(id, "factory") }
    }

    // Any box: whoever added hardware of a game's size runs it on whichever
    // box has the room, with nobody chipping in
    #[test]
    fn a_large_game_runs_on_the_one_box_with_room() {
        let mut c = Computers::default();
        let (p, owner) = (Policy::default(), hex::encode(A));
        let small = Candidate { capabilities: ["compute", "compute-cpu:8000", "compute-memory:3072"].map(String::from).into(), ..cand(6, true, true) };
        let boxes = [small, cand(5, false, true)];
        let game = satisfactory("0123456789abcdef");
        added(&mut c, Res { memory: SATISFACTORY.memory - 1, ..SATISFACTORY });
        assert!(c.choose_game(&owner, &game, &boxes, &p).unwrap_err().contains("allowance"));
        added(&mut c, SATISFACTORY);
        let on = c.choose_game(&owner, &game, &boxes, &p).unwrap().clone();
        assert_eq!(on.id, 5);
        c.create_game(&A, "alice", &game, &on, 100).unwrap();
        assert!(c.kept[&game.id].running);
    }

    // one at a time on other people's boxes, said in those words; their own
    // boxes' servers are never counted
    #[test]
    fn servers_on_ones_own_boxes_are_not_the_one_elsewhere() {
        let mut c = Computers::default();
        let (p, owner) = (Policy::default(), hex::encode(A));
        added(&mut c, Res { cpu_millis: 32_000, memory: 128 * GIB });
        let (mine, theirs) = (cand(6, true, true), cand(5, false, true));
        for n in 1..=3 {
            c.create_game(&A, "alice", &ask(&format!("{n}123456789abcdef"), &format!("home{n}")), &mine, 100).unwrap();
        }
        assert_eq!(c.games_elsewhere(&owner, None), 0);
        let away = ask("4123456789abcdef", "away");
        assert_eq!(c.choose_game(&owner, &away, std::slice::from_ref(&theirs), &p).unwrap().id, 5);
        c.create_game(&A, "alice", &away, &theirs, 101).unwrap();
        let next = ask("5123456789abcdef", "next");
        assert_eq!(
            c.choose_game(&owner, &next, std::slice::from_ref(&theirs), &p).unwrap_err(),
            "you may run 1 game server at a time on other people's boxes, and away runs there now: stop it first"
        );
        assert_eq!(c.choose_game(&owner, &next, &[theirs, mine], &p).unwrap().id, 6, "their own still take more");
    }

    // when a box of its owner's stops counting, what runs stays running,
    // whatever the boxes say meanwhile
    #[test]
    fn a_running_server_outlives_its_owners_allowance() {
        let mut c = Computers::default();
        let p = Policy::default();
        let game = satisfactory("0123456789abcdef");
        added(&mut c, SATISFACTORY);
        c.create_game(&A, "alice", &game, &cand(5, false, true), 100).unwrap();
        c.allowances.clear();
        ack(&mut c, 5);
        assert!(!c.settle_games(&p, 101));
        assert!(c.kept[&game.id].running);
    }

    #[test]
    fn a_server_no_box_has_room_for_is_refused_in_numbers() {
        let c = Computers::default();
        let p = Policy::default();
        let owner = hex::encode(A);
        let big = GameAsk { cpu_millis: 4000, memory: 12 * GIB, ..ask("0123456789abcdef", "big") };
        let small = |id, ours, mib: u64| Candidate { capabilities: vec!["compute".into(), "compute-cpu:2000".into(), format!("compute-memory:{mib}")], size: Res { cpu_millis: 2000, memory: 8 * GIB }, ..cand(id, ours, true) };
        let whys = |boxes: &[Candidate], place: &str| c.choose_game(&owner, &GameAsk { place: place.into(), ..big.clone() }, boxes, &p).unwrap_err();
        // the most free on one box of each kind, whichever comes last
        assert_eq!(
            whys(&[small(6, true, 3328), small(7, true, 2048), small(5, false, 5376)], "any"),
            "this server needs 12 GB of memory and 4 cores. The most free on one box is 3 GB of memory and 2 cores on your boxes, and 5 GB of memory and 2 cores on other people's. No box is large enough: it needs a larger one added."
        );
        let busy = |id, ours| Candidate { jobs: Res { cpu_millis: 0, memory: 60 * GIB }, ..cand(id, ours, true) };
        // what helps, by where it would fit were something stopped
        assert!(whys(&[busy(6, true), busy(5, false)], "any").ends_with("Stop something on home6 to make room."));
        assert!(whys(&[small(6, true, 3328), busy(5, false)], "any").ends_with("It can start when something on another box stops, or on a larger box of yours."));
        let theirs = whys(&[busy(5, false)], "any");
        assert!(theirs.contains("is 3.7 GB of memory and 16 cores on other people's boxes. "), "{theirs}");
        // three of one's own that offer a quarter with nothing on them (32 GB
        // and 16 cores, 16 and 8, 12 and 4): no box to add, nothing to stop
        let quarter = |id, cores: u64, gib: u64| Candidate {
            capabilities: vec!["compute".into(), format!("compute-cpu:{}", cores * 250), format!("compute-memory:{}", gib * 256)],
            size: Res { cpu_millis: cores * 1000, memory: gib * GIB },
            ..cand(id, true, false)
        };
        let old = [quarter(6, 16, 32), quarter(7, 8, 16), quarter(8, 4, 12)];
        let mut has = Computers::default();
        added(&mut has, Res { cpu_millis: 28_000, memory: 60 * GIB });
        for place in ["any", "myHardwareOnly"] {
            assert_eq!(
                has.choose_game(&owner, &GameAsk { place: place.into(), ..big.clone() }, &old, &p).unwrap_err(),
                "this server needs 12 GB of memory and 4 cores. The most free on one box is 7.7 GB of memory and 4 cores on your boxes. home6 is large enough, but its older release offers servers only part of it: it can run this after its update."
            );
        }
        // updated already and still offering less than it has, or of a size
        // not known: no reason to add one, and nothing to promise
        let mut new = quarter(6, 8, 16);
        new.capabilities.extend(["box-cpu:8000".into(), "box-memory:16384".into()]);
        for one in [new, Candidate { size: Res::default(), ..quarter(6, 16, 32) }] {
            assert!(whys(&[one], "any").ends_with("on your boxes."));
        }
        // too small whatever its release
        assert!(whys(&[quarter(6, 4, 8)], "any").ends_with("No box is large enough: it needs a larger one added."));
        // no box to speak of: the reason as before
        assert_eq!(c.choose_game(&owner, &big, &[], &p).unwrap_err(), "no box hosts game servers yet");
    }

    #[test]
    fn chip_ins_widen_the_pool_and_never_pass_the_givers_allowance() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let (a, b, cc) = (hex::encode(A), hex::encode(B), hex::encode(C));
        let thing = crate::network::game_thing(&a, "craft");
        let yes = |_: &Kept| Ok(1);
        // too big for alice alone
        let big = GameAsk { cpu_millis: 4000, memory: 8 * GIB, ..ask("0123456789abcdef", "craft") };
        assert!(c.choose_game(&a, &big, std::slice::from_ref(&fleet), &p).is_err());
        // made small, stopped, then grown once bob and carol chip in
        c.create_game(&A, "alice", &ask("0123456789abcdef", "craft"), &fleet, 100).unwrap();
        c.change_game(&A, "alice", "0123456789abcdef", "stop", None, std::slice::from_ref(&fleet), &p, 101).unwrap();
        c.change_game(&A, "alice", "0123456789abcdef", "resize", Some((4000, 8 * GIB, 16 * GIB)), std::slice::from_ref(&fleet), &p, 102).unwrap();
        ack(&mut c, 5);
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "start", None, std::slice::from_ref(&fleet), &p, 103).unwrap_err().contains("allowance"));
        let half = Res { cpu_millis: 1000, memory: 2 * GIB };
        // the owner, an uninvited member, and more than one's allowance: refused
        assert!(c.chip_in(&a, &thing, half, yes, &p, 104).is_err());
        assert!(c.chip_in(&b, &thing, half, |_| Err("you are not invited to that server".into()), &p, 104).is_err());
        assert!(c.chip_in(&b, &thing, Res { cpu_millis: 2250, memory: GIB }, yes, &p, 104).is_err());
        assert!(c.chip_in(&b, &thing, Res { cpu_millis: 300, memory: GIB }, yes, &p, 104).is_err(), "quarters");
        c.chip_in(&b, &thing, half, yes, &p, 104).unwrap();
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "start", None, std::slice::from_ref(&fleet), &p, 105).is_err(), "not enough yet");
        c.chip_in(&cc, &thing, half, yes, &p, 105).unwrap();
        assert!(c.change_game(&A, "alice", "0123456789abcdef", "start", None, std::slice::from_ref(&fleet), &p, 106).unwrap().running);
        // what bob gave leaves his own allowance: his computer elsewhere fits in the rest only
        assert_eq!(c.free_elsewhere(&b, &p, None), Res { cpu_millis: 1000, memory: 2 * GIB });
        assert_eq!(c.given(&b), half);
        // bob gives all of his, never more
        assert!(c.chip_in(&b, &thing, Res { cpu_millis: 2000, memory: 4 * GIB }, yes, &p, 107).is_ok());
        assert!(c.chip_in(&b, &thing, Res { cpu_millis: 2250, memory: 4 * GIB }, yes, &p, 107).is_err());
        // an older invite list than one seen is refused
        assert!(c.chip_in(&cc, &thing, Res { cpu_millis: 1250, memory: 2 * GIB }, |_| Ok(0), &p, 107).unwrap_err().contains("older"));
        // one who gave nothing asks to "take back": access is asked, and a
        // refusal reads as a server that is not there
        let dan = hex::encode([4u8; 32]);
        let refused = c.chip_in(&dan, &thing, Res::default(), |_| Err("not invited".into()), &p, 107).unwrap_err();
        assert_eq!(refused, c.chip_in(&dan, &crate::network::game_thing(&a, "nothing"), Res::default(), yes, &p, 107).unwrap_err());
        // taken back: bob back to a quarter is fine (the pool still covers it)
        let before = orders(&c, 5, 0).len();
        let (_, k, stopped) = c.chip_in(&b, &thing, half, |_| Err("never asked".into()), &p, 108).unwrap();
        assert!(!stopped && k.running);
        // carol takes all hers back: no longer fits, stopped, with a stop for its box
        let (_, k, stopped) = c.chip_in(&cc, &thing, Res::default(), |_| Err("never asked".into()), &p, 109).unwrap();
        assert!(stopped && !k.running && !k.chips.contains_key(&cc));
        let after = orders(&c, 5, 0);
        assert_eq!(after.len(), before + 1);
        assert_eq!(after.last().unwrap().1, serde_json::json!({ "do": "stop", "id": "0123456789abcdef" }));
        // a running resize restarts it at its new size at once
        c.chip_in(&cc, &thing, half, yes, &p, 109).unwrap();
        c.change_game(&A, "alice", "0123456789abcdef", "start", None, std::slice::from_ref(&fleet), &p, 109).unwrap();
        let before = orders(&c, 5, 0).len();
        c.change_game(&A, "alice", "0123456789abcdef", "resize", Some((4000, 8 * GIB, 20 * GIB)), std::slice::from_ref(&fleet), &p, 109).unwrap();
        let got: Vec<serde_json::Value> = orders(&c, 5, 0).into_iter().skip(before).map(|(_, v)| v["do"].clone()).collect();
        assert_eq!(got, ["resize", "stop", "start"]);
        // a giver who is a member no more: their chip-in goes, and the server, short, stops
        // its box took the resize; then carol is banned with the box's
        // orders full: her chip-in goes and the stop is ordered all the same
        ack(&mut c, 5);
        while c.push(5, &fleet.key, serde_json::json!({ "do": "start", "id": "1123456789abcdef" }), 110).is_ok() {}
        assert!(c.drop_chips(|g| g != cc, &p, 110));
        assert!(!c.kept["0123456789abcdef"].running && !c.kept["0123456789abcdef"].chips.contains_key(&cc));
        assert_eq!(orders(&c, 5, 0).last().unwrap().1, serde_json::json!({ "do": "stop", "id": "0123456789abcdef" }));
        assert!(!c.drop_chips(|g| g != cc, &p, 111), "nothing more to drop, nothing written");
        // deleting it (once its box took what waited) gives every chip-in back
        ack(&mut c, 5);
        c.change_game(&A, "alice", "0123456789abcdef", "delete", None, std::slice::from_ref(&fleet), &p, 110).unwrap();
        assert_eq!(c.given(&b), Res::default());
    }

    // a start while a resize waits is admitted at the larger of both sizes
    #[test]
    fn a_start_during_a_resize_is_admitted_at_the_larger_size() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let id = "0123456789abcdef";
        c.create_game(&A, "alice", &GameAsk { cpu_millis: 2000, memory: 2 * GIB, ..ask(id, "craft") }, &fleet, 100).unwrap();
        ack(&mut c, 5);
        c.change_game(&A, "alice", id, "stop", None, std::slice::from_ref(&fleet), &p, 101).unwrap();
        ack(&mut c, 5);
        // two cores before, one after: two are held while its box has not answered
        c.change_game(&A, "alice", id, "resize", Some((1000, 2 * GIB, 16 * GIB)), std::slice::from_ref(&fleet), &p, 102).unwrap();
        let k = c.kept[id].clone();
        c.kept.insert("1123456789abcdef".into(), Kept { name: "dev".into(), kind: crate::compute::KIND_COMPUTER.into(), res: Res { cpu_millis: 500, memory: GIB / 2 }, resizing: None, running: false, ..k });
        assert!(c.change_game(&A, "alice", id, "start", None, std::slice::from_ref(&fleet), &p, 103).unwrap_err().contains("allowance"));
    }

    // a refused resize checks the allowance again: a server it no longer
    // covers (the fleet's allowance lowered meanwhile) stops
    #[test]
    fn a_refused_resize_checks_the_allowance_again() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let id = "0123456789abcdef";
        c.create_game(&A, "alice", &GameAsk { cpu_millis: 2000, memory: 2 * GIB, ..ask(id, "craft") }, &fleet, 100).unwrap();
        ack(&mut c, 5);
        c.change_game(&A, "alice", id, "resize", Some((1000, 4 * GIB, 20 * GIB)), std::slice::from_ref(&fleet), &p, 101).unwrap();
        let got = orders(&c, 5, 0);
        c.outcomes(5, &got.iter().map(|(s, v)| crate::compute::Done { seq: *s, error: (v["do"] == "resize").then(|| "no room".into()), unknown: false }).collect::<Vec<_>>()).unwrap();
        assert!(c.kept[id].running && c.kept[id].resize_failed);
        let lower = Policy { always_on: Res { cpu_millis: 1000, memory: 4 * GIB }, ..p.clone() };
        assert!(c.settle_games(&lower, 102));
        assert!(!c.kept[id].running);
        assert_eq!(orders(&c, 5, 0).last().unwrap().1, serde_json::json!({ "do": "stop", "id": id }));
    }

    // a resize its box has not taken is charged the larger of both sizes;
    // refused, the old sizes are back and the failure stays told until a
    // resize succeeds
    #[test]
    fn a_resize_its_box_refused() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let id = "0123456789abcdef";
        let done = |seq, error: Option<&str>| crate::compute::Done { seq, error: error.map(String::from), unknown: false };
        c.create_game(&A, "alice", &GameAsk { cpu_millis: 2000, memory: 2 * GIB, ..ask(id, "craft") }, &fleet, 100).unwrap();
        let made = orders(&c, 5, 0);
        c.outcomes(5, &made.iter().map(|(s, _)| done(*s, None)).collect::<Vec<_>>()).unwrap();
        c.change_game(&A, "alice", id, "resize", Some((1000, 4 * GIB, 20 * GIB)), std::slice::from_ref(&fleet), &p, 101).unwrap();
        // while it waits: two cores (before) and 4 GB (after) are held
        assert_eq!(c.free_elsewhere(&hex::encode(A), &p, None), Res::default());
        assert!(c.change_game(&A, "alice", id, "resize", Some((1000, 4 * GIB, 24 * GIB)), std::slice::from_ref(&fleet), &p, 101).unwrap_err().contains("under way"));
        let got: Vec<(u64, serde_json::Value)> = orders(&c, 5, made.last().unwrap().0);
        assert_eq!(got.iter().map(|(_, v)| v["do"].as_str().unwrap()).collect::<Vec<_>>(), ["resize", "stop", "start"]);
        c.outcomes(5, &[done(got[0].0, Some("a disk only grows")), done(got[1].0, None), done(got[2].0, None)]).unwrap();
        let k = &c.kept[id];
        assert_eq!((k.res, k.root_bytes, k.home_bytes, k.resizing), (Res { cpu_millis: 2000, memory: 2 * GIB }, 8 * GIB, 8 * GIB, None));
        assert!(k.running && k.resize_failed && k.failed.contains("only grows"), "a later start does not clear it: {k:?}");
        assert_eq!(c.free_elsewhere(&hex::encode(A), &p, None), Res { cpu_millis: 0, memory: 2 * GIB });
        // a resize that succeeds clears it
        c.change_game(&A, "alice", id, "resize", Some((2000, 2 * GIB, 20 * GIB)), std::slice::from_ref(&fleet), &p, 102).unwrap();
        let again = orders(&c, 5, got[2].0);
        c.outcomes(5, &again.iter().map(|(s, _)| done(*s, None)).collect::<Vec<_>>()).unwrap();
        let k = &c.kept[id];
        assert!(!k.resize_failed && k.failed.is_empty() && k.resizing.is_none() && k.home_bytes == 12 * GIB);
    }

    // a resize whose outcome is unknown, or whose order ran out, keeps the
    // larger sizes held; a start meanwhile is admitted against them
    #[test]
    fn a_resize_never_answered() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let id = "0123456789abcdef";
        c.create_game(&A, "alice", &GameAsk { cpu_millis: 2000, memory: 2 * GIB, ..ask(id, "craft") }, &fleet, 100).unwrap();
        ack(&mut c, 5);
        c.change_game(&A, "alice", id, "stop", None, std::slice::from_ref(&fleet), &p, 101).unwrap();
        ack(&mut c, 5);
        c.change_game(&A, "alice", id, "resize", Some((1000, 4 * GIB, 20 * GIB)), std::slice::from_ref(&fleet), &p, 102).unwrap();
        // held at 2 cores and 4 GB: a start fits exactly; with a computer
        // of alice's taking a quarter core it would not
        let r = orders(&c, 5, 0)[0].0;
        c.outcomes(5, &[crate::compute::Done { seq: r, error: Some("outcome unknown: timed out".into()), unknown: true }]).unwrap();
        let k = &c.kept[id];
        assert!(k.resizing.is_some() && !k.resize_failed && k.res.memory == 4 * GIB, "unknown: no refusal, both sizes held");
        assert_eq!(k.held(), Res { cpu_millis: 2000, memory: 4 * GIB });
        // settled at the larger of each: never left resizing
        assert!(c.settle_games(&p, 102));
        let k = &c.kept[id];
        assert_eq!((k.resizing, k.res, k.home_bytes), (None, Res { cpu_millis: 2000, memory: 4 * GIB }, 12 * GIB));
        assert!(!k.resize_failed && k.failed.contains("unknown"));
        let mut other = c.clone();
        other.kept.insert("1123456789abcdef".into(), Kept { name: "dev".into(), kind: crate::compute::KIND_COMPUTER.into(), res: Res { cpu_millis: 250, memory: GIB / 2 }, running: false, ..k.clone() });
        assert!(other.change_game(&A, "alice", id, "start", None, std::slice::from_ref(&fleet), &p, 103).unwrap_err().contains("allowance"));
        // nothing waits now: another resize may go, keeping the larger of all held
        let k = c.change_game(&A, "alice", id, "resize", Some((1500, 3 * GIB, 24 * GIB)), std::slice::from_ref(&fleet), &p, 104).unwrap();
        assert_eq!(k.resizing.unwrap().res, Res { cpu_millis: 2000, memory: 4 * GIB });
        assert_eq!(k.held(), Res { cpu_millis: 2000, memory: 4 * GIB });
        // its order runs out unanswered: a new resize is not held up by it
        assert!(c.change_game(&A, "alice", id, "resize", Some((1500, 3 * GIB, 28 * GIB)), std::slice::from_ref(&fleet), &p, 105).unwrap_err().contains("under way"));
        let later = 104 + crate::compute::WAIT + 1;
        let mut ran_out = c.clone();
        ran_out.forget(later);
        let k = &ran_out.kept[id];
        assert_eq!((k.resizing, k.res, ran_out.pending(id, k)), (None, Res { cpu_millis: 2000, memory: 4 * GIB }, None), "its order ran out: settled");
        assert!(c.change_game(&A, "alice", id, "resize", Some((1500, 3 * GIB, 28 * GIB)), std::slice::from_ref(&fleet), &p, later).is_ok());
        assert_eq!(c.kept[id].held(), Res { cpu_millis: 2000, memory: 4 * GIB });
        assert!(!c.settle_games(&p, later), "its resize waits: nothing to settle");
    }

    // a stop that taking back or a ban made waits for its box however
    // long; nothing else outlives WAIT
    #[test]
    fn a_revocations_stop_never_runs_out() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let id = "0123456789abcdef";
        let (a, b) = (hex::encode(A), hex::encode(B));
        let thing = crate::network::game_thing(&a, "craft");
        c.create_game(&A, "alice", &GameAsk { cpu_millis: 2000, memory: 4 * GIB, ..ask(id, "craft") }, &fleet, 100).unwrap();
        ack(&mut c, 5);
        c.change_game(&A, "alice", id, "stop", None, std::slice::from_ref(&fleet), &p, 101).unwrap();
        c.change_game(&A, "alice", id, "resize", Some((3000, 6 * GIB, 16 * GIB)), std::slice::from_ref(&fleet), &p, 101).unwrap();
        ack(&mut c, 5);
        c.chip_in(&b, &thing, Res { cpu_millis: 1000, memory: 2 * GIB }, |_| Ok(1), &p, 102).unwrap();
        c.change_game(&A, "alice", id, "start", None, std::slice::from_ref(&fleet), &p, 102).unwrap();
        ack(&mut c, 5);
        // the box's orders full, then bob is banned: the stop is recorded all the same
        while c.push(5, &fleet.key, serde_json::json!({ "do": "start", "id": "1123456789abcdef" }), 103).is_ok() {}
        assert!(c.drop_chips(|g| g != b, &p, 103));
        assert!(!c.kept[id].running);
        let later = 103 + crate::compute::WAIT + 1;
        c.forget(later);
        let left = orders(&c, 5, 0);
        assert_eq!(left.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>(), [serde_json::json!({ "do": "stop", "id": id })]);
        assert_eq!(c.pending(id, &c.kept[id]).as_deref(), Some("stop"));
        // taken by its box, it goes
        ack(&mut c, 5);
        assert!(orders(&c, 5, 0).is_empty());
    }

    // a game server mid-resize on its owner's box holds the larger size in
    // the half that computers' placement reads too
    #[test]
    fn a_resize_holds_the_pin_share_for_computers() {
        let mut c = Computers::default();
        let p = Policy::default();
        let mut mine = cand(6, true, false);
        mine.capabilities = vec!["compute".into(), "compute-cpu:10000".into(), "compute-memory:20480".into(), "box-cpu:12000".into(), "box-memory:28672".into()];
        let id = "0123456789abcdef";
        c.allowances.insert(hex::encode(A), crate::compute::Counted { own: Res { cpu_millis: 12000, memory: 28 * GIB }, ..Default::default() });
        let only = GameAsk { place: "myHardwareOnly".into(), cpu_millis: 5000, memory: 2 * GIB, ..ask(id, "craft") };
        c.create_game(&A, "alice", &only, &mine, 100).unwrap();
        ack(&mut c, 6);
        c.change_game(&A, "alice", id, "stop", None, &[mine.clone()], &p, 101).unwrap();
        ack(&mut c, 6);
        // half of 12 cores is 6: shrunk to one core, it holds 5 till its box answers
        c.change_game(&A, "alice", id, "resize", Some((1000, 2 * GIB, 16 * GIB)), &[mine.clone()], &p, 102).unwrap();
        let comp = crate::compute::Ask {
            id: "1123456789abcdef".into(), name: "dev".into(), os: "nixos".into(), image: None, cpu_millis: 2000, memory: GIB,
            root_bytes: 8 * GIB, home_bytes: GIB, place: "myHardwareOnly".into(), user: "dana".into(), ssh_keys: vec![SSH.into()],
        };
        assert_eq!(c.choose(&hex::encode(A), &comp, std::slice::from_ref(&mine), &p).unwrap_err(), crate::compute::MOST_RESERVED);
        let (room, _) = c.room(&hex::encode(A), true, "nixos", std::slice::from_ref(&mine), &p).unwrap();
        assert_eq!(room.cpu_millis, 1000);
    }

    // My hardware only: the half that is left is said first, then its boxes'
    // room, and Any box is always the way out
    #[test]
    fn my_hardware_only_is_refused_in_numbers() {
        let mut c = Computers::default();
        let (p, owner) = (Policy::default(), hex::encode(A));
        let only = GameAsk { place: "myHardwareOnly".into(), ..satisfactory("0123456789abcdef") };
        let full = [Candidate { jobs: Res { cpu_millis: 0, memory: 60 * GIB }, ..cand(6, true, true) }];
        added(&mut c, Res { cpu_millis: 8000, memory: 16 * GIB });
        assert!(c.choose_game(&owner, &only, &full, &p).unwrap_err().ends_with("and 8 GB of memory and 4 cores of that is left: delete something kept there"));
        added(&mut c, Res { cpu_millis: 16_000, memory: 64 * GIB });
        assert!(c.choose_game(&owner, &only, &full, &p).unwrap_err().ends_with("Stop something on home6 to make room."));
        // Any box is offered only where it would take it
        let both = [full[0].clone(), cand(5, false, true)];
        c.allowances.insert(owner.clone(), crate::compute::Counted { all: Res { cpu_millis: 16_000, memory: 64 * GIB }, boxes: [6].into(), own: Res { cpu_millis: 16_000, memory: 64 * GIB } });
        assert!(c.choose_game(&owner, &only, &both, &p).unwrap_err().ends_with("Stop something on home6, or choose Any box."));
    }

    // a game server reserved past the half may shrink, and may not grow
    #[test]
    fn a_reservation_past_the_half_may_only_shrink() {
        let (mut c, p) = (Computers::default(), Policy::default());
        let mut mine = cand(6, true, false);
        mine.capabilities = ["compute", "compute-cpu:10000", "compute-memory:20480", "box-cpu:12000", "box-memory:28672"].map(String::from).into();
        let id = "0123456789abcdef";
        c.allowances.insert(hex::encode(A), crate::compute::Counted { own: Res { cpu_millis: 12000, memory: 28 * GIB }, ..Default::default() });
        let only = GameAsk { place: "myHardwareOnly".into(), cpu_millis: 8000, memory: 2 * GIB, ..ask(id, "craft") };
        // reserved before the limit came down
        c.create_game(&A, "alice", &only, &mine, 100).unwrap();
        ack(&mut c, 6);
        let e = c.change_game(&A, "alice", id, "resize", Some((9000, 2 * GIB, 20 * GIB)), &[mine.clone()], &p, 101).unwrap_err();
        assert_eq!(e, "this server needs 2 GB of memory and 9 cores. My hardware only takes up to half of what your boxes have, all together, and 14 GB of memory and 6 cores of that is left: choose Any box, or delete something kept there");
        c.change_game(&A, "alice", id, "resize", Some((7000, 2 * GIB, 20 * GIB)), &[mine.clone()], &p, 102).unwrap();
    }

    // taking back is the giver's alone: one who gave nothing, invited or
    // not, hears what a server that is not there says
    #[test]
    fn only_a_giver_takes_back() {
        let mut c = Computers::default();
        let p = Policy::default();
        let fleet = cand(5, false, true);
        let a = hex::encode(A);
        c.create_game(&A, "alice", &ask("0123456789abcdef", "craft"), &fleet, 100).unwrap();
        let thing = crate::network::game_thing(&a, "craft");
        let none = c.chip_in(&hex::encode(B), &crate::network::game_thing(&a, "nothing"), Res::default(), |_| Ok(1), &p, 101).unwrap_err();
        assert_eq!(none, "no such game server");
        for who in [B, C, [9; 32]] {
            let e = c.chip_in(&hex::encode(who), &thing, Res::default(), |_| Ok(1), &p, 101).unwrap_err();
            assert_eq!(e, none, "invited, never gave");
            let e = c.chip_in(&hex::encode(who), &thing, Res::default(), |_| Err("not invited".into()), &p, 101).unwrap_err();
            assert_eq!(e, none, "not invited");
        }
        assert!(c.kept["0123456789abcdef"].chips.is_empty());
    }

    #[test]
    fn invite_lists_are_the_owners() {
        use ed25519_dalek::Signer;
        let owner = hex::encode(A);
        let thing = crate::network::game_thing(&owner, "craft");
        let dev = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        let other = ed25519_dalek::SigningKey::from_bytes(&[10; 32]);
        let sign = |k: &ed25519_dalek::SigningKey, body: &str| {
            let mut m = INVITES.to_vec();
            m.extend_from_slice(body.as_bytes());
            SignedInvites { body: body.into(), by: hex::encode(k.verifying_key().to_bytes()), sig: hex::encode(k.sign(&m).to_bytes()) }
        };
        let b = hex::encode(B);
        let body = serde_json::json!({ "thing": thing, "version": 3, "managers": [], "invited": [b] }).to_string();
        let ours = dev.verifying_key().to_bytes();
        let speaks = |k: &[u8; 32]| *k == ours;
        assert_eq!(invited(&sign(&dev, &body), &thing, &b, speaks), Ok(3));
        assert!(invited(&sign(&dev, &body), &thing, &hex::encode(C), speaks).is_err(), "not on it");
        assert!(invited(&sign(&other, &body), &thing, &b, speaks).is_err(), "not the owner's device");
        assert!(invited(&sign(&dev, &body), &crate::network::game_thing(&owner, "other"), &b, speaks).is_err(), "another server's");
        let mut forged = sign(&dev, &body);
        forged.body = forged.body.replace("\"version\":3", "\"version\":4");
        assert!(invited(&forged, &thing, &b, speaks).is_err());
    }
}
