//! What a person's devices keep of other people, in their own storage: each
//! device writes one file of its own, `.commonty/people/<device>`, and reads
//! all of them as one (`Record::merge`), so two devices that change something
//! at once never write over each other. The file also holds what this device
//! has still to send.
use commonty_app_device::device::Device;
use commonty_app_device::privnet::LetIn;
use commonty_people::link::{Link, LIFE};
use commonty_people::list::{Record, Send, Settings, State, With, ASK_LIFE, QUIET};
use commonty_people::servers::{Mine, Shown};
use commonty_people::{Key, DAY, SKEW};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const FOLDER: &str = ".commonty/people/";

/// Something to send, kept until a box has it: the very same bytes each time,
/// so a box that has it already says so
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Out {
    pub send: Send,
    /// the link it answers
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<String>,
    /// what goes beside `Say::Servers` and `Say::Contact`. What goes beside `Say::Face` is read
    /// when it is sent (faces.rs)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Sealed>,
    /// since when no box known here knew its key, by the first that said so. It
    /// is sent again until that is over, and holds up nothing under another key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_since: Option<u64>,
}

/// An item as it goes, and the key of theirs it is sealed to
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sealed {
    pub to: String,
    pub item: String,
    /// the hashes of what it was before, sealed to a key of theirs that moved: a
    /// box may have taken one, and its answer been lost
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
}

impl Out {
    // Whether a box that does not know its key now is an answer for good. A link
    // is over a day after it was made, whoever heard of it. Of a pass, a box may
    // have yet to hear, for as long as it keeps an item
    fn over(&self, now: u64) -> bool {
        match self.send.with {
            With::Link => now >= self.send.item.at.saturating_add(LIFE + SKEW),
            _ => self.unknown_since.is_some_and(|t| now >= t.saturating_add(ASK_LIFE)),
        }
    }
}

/// One device's file; and, merged, what the person's devices know together
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub settings: Option<Settings>,
    pub links: Vec<Link>,
    /// by account, in hex
    pub people: BTreeMap<String, Record>,
    pub out: Vec<Out>,
    /// the game servers this person shows to friends, and who joined by it
    pub servers: Mine,
    /// what each friend was last told of them, by account in hex
    pub told: BTreeMap<String, Told>,
    /// what each friend last said they show
    pub theirs: BTreeMap<String, Told>,
    /// what this person asked to join, by the id it was shown under, and when
    pub joins: BTreeMap<String, u64>,
    /// game servers of people who are no friends, that this person said yes to
    /// being invited to (games.md), as invites name them, and when. Under an
    /// account alone, in hex: when that person was last blocked, which ends
    /// each yes to them until then, one of another device's as well. Under
    /// `org:` and an access record's id: a yes to that organisation, which
    /// `left:` and the id ends in the same way
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub agreed: BTreeMap<String, u64>,
    /// the published key of each account written to, so that the users Worker
    /// is not asked for it, and told who writes to whom, at every message
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, Theirs>,
    /// what a newer app wrote in this device's file, which this one does not
    /// know: written back as it was
    #[serde(flatten)]
    pub newer: BTreeMap<String, serde_json::Value>,
}

/// Another account's published mail key, as this person's devices last read it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theirs {
    pub key: String,
    pub gen: u64,
    /// what the names log said then of the devices taken off that account
    /// (`post::TakenOff`), and how many: when that changes, so does the key
    pub ways: String,
    pub gone: u64,
    /// how many its devices had asked for, called off or not, when its recovery
    /// key last asked, and how often that key was replaced
    #[serde(default)]
    pub asked: u64,
    #[serde(default)]
    pub by_root: u64,
    #[serde(default)]
    pub rotations: u64,
    /// how many newer keys are still to come for those; 0: this one stands
    pub owed: u64,
    /// when this was last read, or found to be in doubt
    pub at: u64,
    /// a message under it was not delivered: read again before the next one
    pub doubt: bool,
}

/// The servers one person showed another, and when that was said
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Told {
    pub at: u64,
    pub servers: Vec<Shown>,
}

fn later(mine: &mut BTreeMap<String, Told>, other: &BTreeMap<String, Told>) {
    for (k, t) in other {
        if mine.get(k).is_none_or(|m| t.at > m.at) {
            mine.insert(k.clone(), t.clone());
        }
    }
}

impl Kept {
    fn take(&mut self, other: &Kept) {
        self.settings = match (self.settings, other.settings) {
            (Some(a), Some(b)) => Some(a.merge(b)),
            (a, b) => a.or(b),
        };
        for l in &other.links {
            self.link(l.clone());
        }
        for (k, r) in &other.people {
            self.person(k, r);
        }
        self.servers.merge(&other.servers);
        later(&mut self.told, &other.told);
        later(&mut self.theirs, &other.theirs);
        for (id, at) in &other.joins {
            let mine = self.joins.entry(id.clone()).or_default();
            *mine = (*mine).max(*at);
        }
        for (thing, at) in &other.agreed {
            let mine = self.agreed.entry(thing.clone()).or_default();
            *mine = (*mine).max(*at);
        }
        for (k, t) in &other.keys {
            if self.keys.get(k).is_none_or(|m| (t.at, t.gen, &t.key) > (m.at, m.gen, &m.key)) {
                self.keys.insert(k.clone(), t.clone());
            }
        }
    }

    pub fn link(&mut self, l: Link) {
        match self.links.iter_mut().find(|x| x.address == l.address) {
            Some(x) => *x = x.merge(&l),
            None => self.links.push(l),
        }
    }

    pub fn person(&mut self, k: &str, r: &Record) {
        let mine = self.people.entry(k.to_string()).or_default();
        *mine = mine.merge(r);
    }

    pub fn of(&self, account: &Key) -> Record {
        self.people.get(&hex::encode(account)).cloned().unwrap_or_default()
    }

    // What says nothing any more: a link a month old, someone whose ask came
    // to nothing. What the person chose about somebody stays for good: another
    // device writes its file only when something changes there, so it may say
    // friend or blocked for years after this one ended it, and with the end
    // gone that would count again
    fn tidy(&mut self, now: u64) {
        self.people.retain(|_, r| match r.state_at(now) {
            State::Friend | State::Blocked | State::Asked | State::Wants => true,
            State::Nothing | State::Declined | State::Removed => r.chosen > 0 || now < r.at.max(r.floor).saturating_add(QUIET),
        });
        self.links.retain(|l| now < l.made.saturating_add(ASK_LIFE + DAY));
        // unanswered as long as an ask: it may be said again
        self.joins.retain(|_, at| now < at.saturating_add(ASK_LIFE));
        // one whose key no box knew ends by the answer to it alone
        self.out.retain(|o| o.unknown_since.is_some() || now < o.send.item.at.saturating_add(ASK_LIFE));
        let done = |k: &String| self.people.get(k).is_some_and(|r| matches!(r.state_at(now), State::Nothing | State::Declined | State::Removed | State::Blocked));
        // the end itself is still to be sealed to it
        let waits: BTreeSet<String> = self.out.iter().map(|o| hex::encode(o.send.item.to)).collect();
        let over: Vec<String> = self.keys.keys().filter(|k| done(k) && !waits.contains(*k)).cloned().collect();
        over.iter().for_each(|k| drop(self.keys.remove(k)));
    }
}

/// This device's file, and all of them as one
pub struct Read {
    pub mine: Kept,
    pub all: Kept,
}

impl Read {
    /// No box knew the key of `o`, now. The first time is noted; once that is
    /// long enough ago, a yes, or what is said to a friend, was for something
    /// over on the other side, and is over here too. Never without this answer:
    /// a device that was off asks again before it ends anything. Whether the
    /// window shows a difference
    pub fn unknown(&mut self, o: &Out, now: u64) -> bool {
        let Some(i) = self.mine.out.iter().position(|x| x.send == o.send) else { return false };
        let new = self.mine.out[i].unknown_since.is_none();
        self.mine.out[i].unknown_since.get_or_insert(now);
        let k = hex::encode(o.send.item.to);
        // it was not delivered: their key is read again before the next one, once
        if let Some(t) = self.all.keys.get(&k).filter(|t| new && !t.doubt) {
            let t = Theirs { doubt: true, at: now.max(t.at + 1), ..t.clone() };
            self.all.keys.insert(k.clone(), t.clone());
            self.mine.keys.insert(k.clone(), t);
        }
        if !self.mine.out[i].over(now) {
            return new;
        }
        self.mine.out.remove(i);
        if let Some(record) = self.all.of(&o.send.item.to).refused(&o.send) {
            self.all.people.insert(k.clone(), record.clone());
            self.mine.people.insert(k, record);
            return true;
        }
        new
    }
}

fn file(device: &Device) -> Result<String, String> {
    device.with_client(|c| Ok(format!("{FOLDER}{}", hex::encode(c.device_key().public()))))
}

/// A file that cannot be read is an error, never an empty list: one taken for
/// empty would be written over, and somebody blocked would be let in again
pub fn read(device: &Device) -> Result<Read, String> {
    let own = file(device)?;
    let mut names = device.with_client(|c| Ok(c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(FOLDER)).collect::<Vec<_>>()))?;
    // saved while a sync has the storage: not in its list yet
    if !names.contains(&own) && device.file_exists(&own)? {
        names.push(own.clone());
    }
    let (mut mine, mut all) = (Kept::default(), Kept::default());
    for n in names {
        let k: Kept = serde_json::from_slice(&device.get_file(&n)?).map_err(|e| format!("the list of people cannot be read: {e}"))?;
        all.take(&k);
        if n == own {
            mine = k;
        }
    }
    Ok(Read { mine, all })
}

impl Kept {
    /// A yes to being invited to `thing`, of `owner`
    pub(crate) fn agree(&mut self, owner: &Key, thing: &str, now: u64) {
        // later than the block it comes after
        let at = now.max(self.agreed.get(&hex::encode(owner)).map_or(0, |b| b + 1));
        self.agreed.insert(thing.into(), at);
    }

    /// `them` was blocked: no yes to their servers counts any more
    pub(crate) fn end_yes(&mut self, them: &Key, now: u64) {
        let theirs = self.agreed.iter().filter(|(t, _)| commonty_accounts_guests::thing_owner(t) == Some(*them));
        let at = theirs.map(|(_, at)| *at).max().unwrap_or(0).max(now);
        self.agreed.insert(hex::encode(them), at);
    }
}

const YES: &str = "org:";
const LEFT: &str = "left:";

impl Kept {
    /// The organisations this person said yes to, by their access records' ids
    pub(crate) fn orgs(&self) -> BTreeSet<Key> {
        let left = |id: &str| self.agreed.get(&format!("{LEFT}{id}")).copied().unwrap_or(0);
        let yes = self.agreed.iter().filter_map(|(k, at)| Some((k.strip_prefix(YES)?, *at)));
        yes.filter(|(id, at)| *at > left(id)).filter_map(|(id, _)| commonty_accounts::users::hex32(id).ok()).collect()
    }

    /// A yes to the organisation `id`, or its end: what is new in `agreed`
    pub(crate) fn org(&self, id: &Key, yes: bool, now: u64) -> (String, u64) {
        let id = hex::encode(id);
        let at = |p: &str| self.agreed.get(&format!("{p}{id}")).copied().unwrap_or(0);
        if yes { (format!("{YES}{id}"), now.max(at(LEFT) + 1)) } else { (format!("{LEFT}{id}"), now.max(at(YES))) }
    }
}

/// Whose game servers this person joins, beside their own: their friends', and
/// those they said yes to; never one of somebody blocked, nor by a yes from
/// before they were
pub(crate) fn let_in(all: &Kept, now: u64) -> LetIn {
    let of = |s: State| all.people.iter().filter(move |(_, r)| r.state_at(now) == s).filter_map(|(k, _)| commonty_accounts::users::hex32(k).ok());
    let blocked: BTreeSet<Key> = of(State::Blocked).collect();
    let ended = |o: &Key| all.agreed.get(&hex::encode(o)).copied().unwrap_or(0);
    let yes = |t: &str, at: u64| commonty_accounts_guests::thing_owner(t).is_some_and(|o| !blocked.contains(&o) && at > ended(&o));
    let things = all.agreed.iter().filter(|(t, at)| yes(t, **at)).map(|(t, _)| t);
    LetIn { all: false, owners: of(State::Friend).collect(), things: things.cloned().collect(), orgs: all.orgs() }
}

pub fn write(device: &Device, mine: &mut Kept, now: u64) -> Result<(), String> {
    mine.tidy(now);
    let text = serde_json::to_vec(mine).map_err(|e| e.to_string())?;
    device.by("people").save_file(&file(device)?, &text)
}
