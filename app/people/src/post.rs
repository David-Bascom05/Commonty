//! What goes between this device, the person's inbox on the boxes and other
//! people's: the lists the boxes let writers in by, what came, and what is
//! still to send, in the order it was made. All of it behind the window, one
//! round at a time.
use crate::kept::Out;
use crate::{changing, is_ask, Held};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use commonty_accounts::tokens::Wallet;
use commonty_accounts_core::{log, signin};
use commonty_accounts_worker::allowance::{self as al, STAMP};
use commonty_accounts_worker::service::State as Names;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::Speak;
use commonty_app_device::sitting::Sitting;
use commonty_people::item::{Item, Pass, Refused, Say};
use commonty_people::link::{Code, Link, LIFE};
use commonty_people::list::{passes, Door, With, ASK_LIFE};
use commonty_people::{Facts, Key, DAY, SKEW};
use commonty_storage::boxes::PieceStore;
use commonty_storage_net::people::{body, Door as By, Left, Named, INBOX, LINKS, PASSES};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

/// This sitting's
#[derive(Default)]
pub(crate) struct Memory {
    // a round is under way, and another was asked for meanwhile
    pub(crate) busy: bool,
    again: bool,
    // what each box was given: the hash of the passes, the open links
    given: BTreeMap<u64, ([u8; 32], BTreeSet<String>)>,
    // what was read and changes nothing more, by box
    seen: BTreeSet<(u64, String)>,
    // how many mail keys the account had then
    keys: usize,
    // when the boxes were last asked whether Friends works yet (`live`)
    asked_live: Option<Instant>,
    // when a round last began
    looked: Option<Instant>,
    // the month whose asks are used up, as the users service said
    pub(crate) used_up: Option<u32>,
    // something waits for the newest key of the one it goes to
    pub(crate) no_key: bool,
}

/// The names log this device holds, asked whether a signature is a member's
struct Log<'a>(&'a Names);

impl Facts for Log<'_> {
    fn is_person(&self, account: &Key) -> bool {
        log::is_member(&self.0.names, account)
    }
    fn has_device(&self, account: &Key, device: &Key) -> bool {
        signin::find(&self.0.signin, account)
            .is_some_and(|i| self.0.signin.accounts[i].ways.iter().any(|w| w.kind == signin::DEVICE && &w.key == device))
    }
}

/// One round after another for as long as one was asked for
pub(crate) fn run(sitting: &Sitting) {
    let first = sitting.memory(|h: &mut Held| {
        h.post.again = true;
        !std::mem::replace(&mut h.post.busy, true)
    });
    if first != Some(true) {
        return;
    }
    while sitting.memory(|h: &mut Held| {
        h.post.busy = h.post.again;
        std::mem::take(&mut h.post.again)
    }) == Some(true)
    {
        if let Err(e) = round(sitting) {
            eprintln!("people: {e}");
        }
    }
}

// Whether Friends works: a box of this person's has read the month's stamp key
// from the users service, so both run what an ask needs. Until then nobody can
// ask, and the window shows no Friends. Once seen it stays so on this device:
// a box out of reach hides nothing
const LIVE: &str = "friends-live";
const LIVE_EVERY: Duration = Duration::from_secs(600);

pub(crate) fn live(device: &Device) -> bool {
    device.dir.join(LIVE).exists()
}

fn look_live(sitting: &Sitting) -> Result<bool, String> {
    let device = sitting.device();
    if live(device) {
        return Ok(true);
    }
    let due = sitting.memory(|h: &mut Held| h.post.asked_live.is_none_or(|t| t.elapsed() >= LIVE_EVERY)).ok_or("locked")?;
    if !due {
        return Ok(false);
    }
    // under a key made for this one question, as an ask is
    let by = Pass::new()?.key();
    if device.with_client(|c| Ok(device.net.stamp_key(c, &by, &c.owner())))?.is_none() {
        sitting.memory(|h: &mut Held| h.post.asked_live = Some(Instant::now()));
        return Ok(false);
    }
    std::fs::write(device.dir.join(LIVE), b"").map_err(|e| e.to_string())?;
    device.tell_page(crate::APP);
    Ok(true)
}

// When this device last read its inbox on the boxes, in its own folder. Off for
// about as long as a box keeps an item, it may have missed the end of a friendship
const LOOKED: &str = "friends-looked";

fn looked(device: &Device) -> u64 {
    let kept = commonty_storage::kept::read(&device.dir.join(LOOKED)).unwrap_or_else(|e| {
        eprintln!("people: when the inbox was last read is not known, so friends are told again: {e}");
        None
    });
    kept.and_then(|t| String::from_utf8(t).ok()?.parse().ok()).unwrap_or(0)
}

/// How long an open screen shows what is here before the boxes are asked
/// again: with a box followed, what comes is told (feed.md), and this is only
/// for a signal that was lost
pub(crate) fn look_every(following: bool) -> Duration {
    Duration::from_secs(if following { 300 } else if cfg!(test) { 1 } else { 15 })
}

pub(crate) fn look_due(sitting: &Sitting, every: Duration) -> bool {
    sitting.memory(|h: &mut Held| h.post.looked.is_none_or(|t| t.elapsed() >= every)) == Some(true)
}

fn round(sitting: &Sitting) -> Result<(), String> {
    sitting.memory(|h: &mut Held| h.post.looked = Some(Instant::now()));
    let r = crate::reading(sitting)?;
    let boxes = sitting.device().net.stores();
    // before anyone here chose anything there is nothing to send or to read
    if boxes.is_empty() || (!look_live(sitting)? && r.all.settings.is_none()) {
        return Ok(());
    }
    // asked for nothing yet and nothing asked: the boxes are not told that
    // this person has no friends, and their inbox is still read
    if r.all.settings.is_some() {
        give(sitting, &boxes)?;
    }
    let (before, read) = (looked(sitting.device()), look(sitting, &boxes)?);
    let away = now() >= before.saturating_add(ASK_LIFE - DAY);
    let me = sitting.device().account_key()?;
    crate::servers::settle(sitting, &me);
    crate::servers::tell(sitting, &me)?;
    // no reason to hold back what else waits
    match crate::faces::tell(sitting, &me, away) {
        // once a day is near enough
        Ok(()) if read && now() >= before.saturating_add(DAY) => {
            commonty_storage::kept::write(&sitting.device().dir.join(LOOKED), now().to_string().as_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(()) => {}
        Err(e) => eprintln!("people: a name and picture are not told yet: {e}"),
    }
    // what came may have made a pass for somebody: known before they are told
    if crate::reading(sitting)?.all.settings.is_some() {
        give(sitting, &boxes)?;
    }
    send(sitting)
}

type Boxes = [(u64, std::sync::Arc<commonty_app_device::net::Reach>)];

// The passes and links that may write, on every box reached that does not
// have them yet. True to its name only while the person's list says so
fn give(sitting: &Sitting, boxes: &Boxes) -> Result<(), String> {
    let t = now();
    let r = crate::reading(sitting)?;
    let list = passes(r.all.people.values(), &r.settings().secret, t)?.concat();
    let hash = *blake3::hash(&list).as_bytes();
    let slot = |l: &Link| l.code().map(|c| (format!("{LINKS}{}", hex::encode(c.slot().verifying_key().to_bytes())), l.made + LIFE));
    let open: BTreeMap<String, u64> = r.all.links.iter().filter(|l| l.open(t)).filter_map(slot).collect();
    let shut: BTreeMap<String, u64> = r.all.links.iter().filter(|l| l.closed).filter_map(slot).collect();
    for (place, store) in boxes {
        let (had, links) = sitting.memory(|h: &mut Held| h.post.given.get(place).cloned().unwrap_or_default()).ok_or("locked")?;
        let given = (|| -> std::io::Result<()> {
            for (name, until) in open.iter().filter(|(n, _)| !links.contains(*n)) {
                store.put(name, &until.to_be_bytes())?;
            }
            // after the links: a box that has the list answers for them
            if had != hash {
                store.put(PASSES, &list)?;
            }
            // also one another device gave, or this one before it was locked
            for (name, until) in shut.iter().filter(|(n, _)| links.contains(*n) || had == [0; 32]) {
                if t < until + SKEW {
                    // over since ever: whoever opens it is told so, where a box
                    // that knew nothing of it could not say
                    store.put(name, &0u64.to_be_bytes())?;
                } else {
                    store.delete(name)?;
                }
            }
            Ok(())
        })();
        match given {
            Ok(()) => {
                sitting.memory(|h: &mut Held| h.post.given.insert(*place, (hash, open.keys().cloned().collect())));
            }
            Err(e) => eprintln!("people: a box does not have who may write yet: {e}"),
        }
    }
    Ok(())
}

// What waits in the inbox, box by box. Each item is judged by the names log as
// it is now, read once a round when there is something new, after the inboxes
// were: whoever wrote it was on the log by then. A log from before would let a
// device taken off since count, and throw away what a new one sent. While it
// cannot be read, what came stays where it is and is no nearer to seen. Whether
// every inbox was read
fn look(sitting: &Sitting, boxes: &Boxes) -> Result<bool, String> {
    let device = sitting.device();
    let me = device.account_key()?;
    let secrets: Vec<[u8; 32]> = device.with_client(|c| Ok(c.ring().gens.values().rev().map(|g| g.mail_secret()).collect()))?;
    // with a new key what could not be opened is looked at again
    let seen = sitting
        .memory(|h: &mut Held| {
            if std::mem::replace(&mut h.post.keys, secrets.len()) != secrets.len() {
                h.post.seen.clear();
            }
            h.post.seen.clone()
        })
        .ok_or("locked")?;
    let (mut new, mut all) = (Vec::new(), true);
    for (place, store) in boxes {
        let mut there = match store.list(&format!("{INBOX}/")) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("people: an inbox was not read: {e}");
                all = false;
                continue;
            }
        };
        // the oldest first: they were sent in an order
        there.sort_by_key(|n| Named::parse(n).map(|n| n.at));
        let unseen = there.into_iter().filter(|n| !seen.contains(&(*place, n.clone())));
        new.extend(unseen.filter_map(|name| Some((*place, store, Named::parse(&name)?, name))));
    }
    if new.is_empty() {
        return Ok(all);
    }
    let names = match device.users()?.state_now() {
        Ok(n) => n,
        Err(e) => {
            eprintln!("people: what came waits for the names log: {e}");
            return Ok(false);
        }
    };
    // by box and by second, so in no order that tells what was said first: what
    // is early for a yes further on is looked at again after all of it
    let mut line: VecDeque<_> = new.into_iter().map(|x| (x, false)).collect();
    while let Some(((place, store, n, name), again)) = line.pop_front() {
        let Ok(sealed) = store.get(&name) else {
            all = false;
            continue;
        };
        let mut keep = n.door != By::Pass;
        match Item::open_with(&sealed, &secrets, &me, &Log(&names), now()) {
            Ok((item, _)) if n.door == By::Pass && early(sitting, &me, &item)? => {
                if !again {
                    line.push_back(((place, store, n, name), true));
                }
                continue;
            }
            Ok((item, text)) => {
                let shows = match item.say {
                    Say::Servers(_) | Say::Join(_) => n.door == By::Pass && crate::servers::take(sitting, &me, &item, &text)?,
                    Say::Face(_) if n.door == By::Pass => match crate::faces::take(sitting, &me, &item, &text) {
                        Ok(shows) => shows,
                        // it stays where it is, and holds up nothing
                        Err(e) => {
                            eprintln!("people: a name and picture wait: {e}");
                            continue;
                        }
                    },
                    Say::Face(_) => false,
                    // kept before it is taken out of the inbox
                    Say::Contact(_) if n.door == By::Pass && from_friend(sitting, &me, &item)? => {
                        if let Err(e) = commonty_app_device::hooks::contact_letter(device, &item.from, &text) {
                            eprintln!("people: what a friend sent waits: {e}");
                            continue;
                        }
                        false
                    }
                    Say::Contact(_) => false,
                    _ => take(sitting, &me, &n, &item)?,
                };
                if shows {
                    device.tell_page(crate::APP);
                }
            }
            // dated ahead of this clock: looked at again later
            Err(Refused::Ahead) => continue,
            Err(e) => {
                eprintln!("people: something in the inbox was left out: {e:?}");
                // sealed to a key another device made, not here yet, perhaps
                keep |= e == Refused::NotOurs;
            }
        }
        // An answer is done with, and makes room for the next one from them.
        // An ask stays until its time: one that went when it was declined
        // would tell the box, and whoever sent it, that it was
        if !keep {
            let _ = store.delete(&name);
        }
        sitting.memory(|h: &mut Held| h.post.seen.insert((place, name)));
    }
    Ok(all)
}

// what a friend says from somebody who is not known as one yet
fn early(sitting: &Sitting, me: &Key, item: &Item) -> Result<bool, String> {
    if !matches!(item.say, Say::Servers(_) | Say::Join(_) | Say::Face(_) | Say::Contact(_)) {
        return Ok(false);
    }
    let r = crate::reading(sitting)?;
    Ok(r.all.settings.is_some() && r.all.of(&item.from).early(r.pair(*me, item.from), item, Door::Pass, now()))
}

// whether it is a friend's, and not from before this friendship
fn from_friend(sitting: &Sitting, me: &Key, item: &Item) -> Result<bool, String> {
    let r = crate::reading(sitting)?;
    if r.all.settings.is_none() {
        return Ok(false);
    }
    let record = r.all.of(&item.from);
    Ok(record.state_at(now()) == commonty_people::list::State::Friend && item.at > record.floor && r.pair(*me, item.from).between(item))
}

// one item, by the rules. Whether something changed
fn take(sitting: &Sitting, me: &Key, n: &Named, item: &Item) -> Result<bool, String> {
    let t = now();
    changing(sitting, |r| {
        let (pair, who) = (r.pair(*me, item.from), r.settings().who);
        let record = r.all.of(&item.from);
        let change = match n.door {
            By::Link => {
                let slot = |l: &Link| l.code().is_some_and(|c| hex::encode(c.slot().verifying_key().to_bytes()) == n.from);
                let Some(link) = r.all.links.iter().find(|l| slot(l)).cloned() else { return Ok(false) };
                // answered, whoever by
                r.mine.link(Link { closed: true, ..link.clone() });
                r.all.link(Link { closed: true, ..link.clone() });
                record.link_answered(pair, item, &link, who, t)
            }
            By::Stamp => record.receive(pair, item, Door::Stamp, who, t),
            By::Pass => record.receive(pair, item, Door::Pass, who, t),
        };
        let Some(c) = change else { return Ok(false) };
        let shows = c.record.state != record.state;
        r.keep(&item.from, c, None)?;
        Ok(shows)
    })
}

/// What a person may hear of as not sent yet: neither what no box knows the key
/// of, nor what comes after it under the same key. That is for the other side to
/// take or not, and nothing here is missing for it
pub(crate) fn waits(out: &[Out]) -> Vec<&Out> {
    let by = |o: &Out| key(o).ok().map(|k| k.verifying_key().to_bytes());
    let not_known: BTreeSet<Option<Key>> = out.iter().filter(|o| o.unknown_since.is_some()).map(by).collect();
    out.iter().filter(|o| !not_known.contains(&by(o))).collect()
}

// What waits to be sent. To one person in the order it was made: what comes
// after something not taken yet waits with it. What waits for a box to know its
// key holds up only what goes under the same one
fn send(sitting: &Sitting) -> Result<(), String> {
    let (mut held, mut unknown): (BTreeSet<Key>, BTreeSet<Key>) = Default::default();
    let mut no_key = false;
    for o in crate::reading(sitting)?.mine.out {
        let to = o.send.item.to;
        let by = key(&o)?.verifying_key().to_bytes();
        if held.contains(&to) || unknown.contains(&by) {
            continue;
        }
        if !sitting.now() {
            return Err("locked".into());
        }
        let theirs = match their_key(sitting, &to) {
            Ok(k) => k,
            Err(why) => {
                eprintln!("people: something waits for their key: {why}");
                no_key = true;
                held.insert(to);
                continue;
            }
        };
        match deliver(sitting, &o, &theirs) {
            Ok(Left::Taken) => done(sitting, &o, false)?,
            Ok(Left::Gone) => done(sitting, &o, true)?,
            Ok(Left::Unknown) => {
                unknown.insert(by);
                note_unknown(sitting, &o)?;
            }
            Ok(Left::Later(why)) | Err(why) => {
                eprintln!("people: something waits to be sent: {why}");
                held.insert(to);
            }
        }
    }
    if sitting.memory(|h: &mut Held| std::mem::replace(&mut h.post.no_key, no_key)) == Some(!no_key) {
        sitting.device().tell_page(crate::APP);
    }
    Ok(())
}

// the same thing to send, whatever was noted beside it since
fn same(a: &Out, b: &Out) -> bool {
    a.send == b.send
}

fn done(sitting: &Sitting, o: &Out, refused: bool) -> Result<(), String> {
    let shows = changing(sitting, |r| {
        r.mine.out.retain(|x| !same(x, o));
        let them = &o.send.item.to;
        let after = refused.then(|| r.all.of(them).refused(&o.send)).flatten();
        if let Some(record) = &after {
            r.mine.people.insert(hex::encode(them), record.clone());
        }
        Ok(after.is_some() || r.mine.out.is_empty())
    })?;
    if shows {
        sitting.device().tell_page(crate::APP);
    }
    Ok(())
}

fn note_unknown(sitting: &Sitting, o: &Out) -> Result<(), String> {
    if changing(sitting, |r| Ok(r.unknown(o, now())))? {
        sitting.device().tell_page(crate::APP);
    }
    Ok(())
}

// Of an account, what the names log says of keys that count no more: its
// recovery key and the devices taken off, from the day that is asked, which is
// when the key moves; done a day or more later, it says the same. A device more
// changes no key
struct TakenOff {
    ways: String,
    // how many there are, a recovery key replaced among them
    gone: u64,
    // how many its devices asked for since its recovery key was last replaced: one
    // called off is in no list, and may have moved the key
    asked: u64,
    // when its recovery key last asked for one, 0: never. How many it did, and how
    // many of those were called off, is not said
    by_root: u64,
    // how often its recovery key was replaced: what was asked before that, and
    // called off, is forgotten with it
    rotations: u64,
}

impl TakenOff {
    fn of(st: &Names, to: &Key) -> Option<TakenOff> {
        let w = &st.signin.accounts[signin::find(&st.signin, to)?];
        let gone: BTreeSet<Key> = w.removed.iter().copied().chain(w.pending.iter().map(|p| p.key)).collect();
        let asked = w.asks.iter().map(|a| a.n).sum::<u64>();
        let all = [&w.root[..], &w.asked_at.to_be_bytes(), &asked.to_be_bytes(), &gone.iter().flatten().copied().collect::<Vec<u8>>()].concat();
        Some(TakenOff { ways: blake3::hash(&all).to_hex().to_string(), gone: gone.len() as u64, asked, by_root: w.asked_at, rotations: w.rotations })
    }

    // how many newer keys may be to come since `had` was read, or since ever
    fn more(&self, had: Option<&crate::kept::Theirs>) -> u64 {
        let (gone, asked, by_root, rotations) = had.map_or((0, 0, 0, 0), |h| (h.gone, h.asked, h.by_root, h.rotations));
        // nothing says how many
        if self.rotations != rotations || (self.by_root != 0 && self.by_root != by_root) {
            return u64::MAX;
        }
        self.gone.saturating_sub(gone).max(self.asked.saturating_sub(asked)).max(u64::from(had.is_some()))
    }
}

// The key what goes to `to` is sealed to. Asking the users Worker for it tells
// it that this account writes to that one, so it is kept, and asked for only
// where there is none, theirs may have changed, or a message was not delivered.
// Each device taken off owes a newer key: which one a newer key was for, nothing
// says, so none is final before as many came, and until then it is asked for before
// each message. Without an answer that message waits: a device taken off may have
// the key read last
fn their_key(sitting: &Sitting, to: &Key) -> Result<Key, String> {
    let device = sitting.device();
    let names = device.fresh_state()?;
    let off = TakenOff::of(&names, to).ok_or("that account has no ways in")?;
    let (who, t) = (hex::encode(to), now());
    let had = crate::reading(sitting)?.all.keys.get(&who).cloned();
    let same = had.as_ref().filter(|h| h.ways == off.ways);
    if let Some(h) = same.filter(|h| !h.doubt && h.owed == 0) {
        return commonty_accounts::users::hex32(&h.key);
    }
    let (gen, key) = device.users()?.verified_mail_key(&names, to)?;
    // of a first one, which of them the key now there is from is not known
    let owed = same.map_or_else(|| off.more(had.as_ref()).saturating_add(had.as_ref().map_or(0, |h| h.owed)), |h| h.owed);
    let owed = owed.saturating_sub(had.as_ref().map_or(0, |h| gen.saturating_sub(h.gen)));
    let new = crate::kept::Theirs {
        key: hex::encode(key), gen, ways: off.ways, gone: off.gone, asked: off.asked, by_root: off.by_root, rotations: off.rotations, owed, doubt: false,
        at: had.as_ref().map_or(t, |h| t.max(h.at + 1)),
    };
    changing(sitting, |r| {
        r.mine.keys.insert(who, new);
        Ok(())
    })?;
    Ok(key)
}

// what an item is written with
fn key(o: &Out) -> Result<ed25519_dalek::SigningKey, String> {
    Ok(match o.send.with {
        With::Stamp(p) | With::Sent(p) | With::Pass(p) => p.key(),
        With::Link => o.link.as_deref().and_then(Code::parse).ok_or("a link that cannot be read")?.slot(),
    })
}

fn deliver(sitting: &Sitting, o: &Out, theirs: &Key) -> Result<Left, String> {
    let device = sitting.device();
    let to = o.send.item.to;
    let by = key(o)?;
    // their space on the boxes goes by another key than the account
    let names = device.users()?.display_state().0;
    let space = |st: &Names| signin::find(&st.signin, &to).map(|i| st.signin.accounts[i].storage);
    let owner = match space(&names) {
        Some(s) => s,
        None => space(&device.fresh_state()?).ok_or("that person has no space on the boxes")?,
    };
    let mut o = o.clone();
    // one that did not go yet is sealed anew when their key moved meanwhile
    let to_key = hex::encode(theirs);
    if o.sealed.as_ref().is_none_or(|s| s.to != to_key) {
        let text = match (&o.text, o.send.item.say) {
            (Some(t), _) => t.clone().into_bytes(),
            (None, Say::Face(hash)) => match crate::faces::beside(sitting, &hash)? {
                Some(t) => t,
                // another device of theirs set a newer one, which is told by itself
                None => return Ok(Left::Taken),
            },
            _ => vec![],
        };
        let signer = device.with_client(|c| Ok(c.device_key()))?;
        let item = STANDARD.encode(o.send.item.seal_with(&text, theirs, &signer.public(), &|m| signer.sign(m))?);
        let mut before = vec![];
        if let Some(mut s) = o.sealed.take() {
            before.append(&mut s.before);
            let was = STANDARD.decode(&s.item).map_err(|e| e.to_string())?;
            before.push(blake3::hash(&was).to_hex().to_string());
        }
        // one under a pass is read and gone, and may come twice
        before.retain(|_| !matches!(o.send.with, With::Pass(_)));
        o.sealed = Some(crate::kept::Sealed { to: to_key, item, before });
    }
    // a stamp of a month that is over buys nothing: another
    if is_ask(&o) {
        let good = o.stamp.as_deref().and_then(al::Token::parse).is_some_and(|k| al::accepted(k.month, now()));
        if !good {
            o.stamp = Some(stamp(sitting, &by, &owner)?);
        }
    }
    // noted before it goes: sent again, it is the very same
    changing(sitting, |r| {
        if let Some(x) = r.mine.out.iter_mut().find(|x| same(x, &o)) {
            *x = o.clone();
        }
        Ok(())
    })?;
    let sealed = STANDARD.decode(o.sealed.as_ref().map_or("", |s| &s.item)).map_err(|e| e.to_string())?;
    let door = match o.send.with {
        With::Stamp(_) | With::Sent(_) => By::Stamp,
        With::Pass(_) => By::Pass,
        With::Link => By::Link,
    };
    let change = matches!(o.send.with, With::Sent(_));
    let mut had: BTreeSet<Key> = o.sealed.iter().flat_map(|s| &s.before).filter_map(|h| commonty_accounts::users::hex32(h).ok()).collect();
    had.extend(change.then(|| *blake3::hash(&sealed).as_bytes()));
    device.with_client(|c| Ok(device.net.leave(c, &by, &owner, &body(door, o.stamp.as_deref(), &sealed), &had, change)))
}

// One stamp, a few more asked for when this device has none
fn stamp(sitting: &Sitting, by: &ed25519_dalek::SigningKey, owner: &Key) -> Result<String, String> {
    let device = sitting.device();
    let month = al::month_of(now());
    let wallet = Wallet::at(device.dir.join("stamps.json"), &STAMP)?;
    if wallet.left() == 0 {
        let witness = device.with_client(|c| device.net.stamp_key(c, by, owner).ok_or_else(|| "no box has this month's stamp key".to_string()))?;
        let me = device.with_client(|c| Ok(c.device_key()))?;
        wallet.refill(&*device.users()?, &device.account_key()?, &Speak(me.as_ref()), &witness).inspect_err(|e| {
            if e.contains("given already") {
                sitting.memory(|h: &mut Held| h.post.used_up = Some(month));
            }
        })?;
    }
    wallet.take_tokens(1).pop().ok_or_else(|| "this month's asks are used up".into())
}
