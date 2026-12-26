//! What a person's devices keep of other people, in their own storage: each
//! device writes one file of its own, `.commonty/people/<device>`, and reads
//! all of them as one (`Record::merge`), so two devices that change something
//! at once never write over each other. The file also holds what this device
//! has still to send.
use commonty_app_device::device::Device;
use commonty_people::link::{Link, LIFE};
use commonty_people::list::{Record, Send, Settings, State, With, ASK_LIFE, QUIET};
use commonty_people::servers::{Mine, Shown};
use commonty_people::{Key, DAY, SKEW};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    /// what goes beside `Say::Servers`. What goes beside `Say::Face` is read
    /// when it is sent (faces.rs)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<String>,
    /// no box known here knows its key yet. It is sent again until its time is
    /// over, and holds up nothing under another key
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unknown: bool,
}

impl Out {
    // from when the other side lets nobody in by its key any more
    fn over(&self, now: u64) -> bool {
        let life = if self.send.with == With::Link { LIFE + SKEW } else { ASK_LIFE };
        now >= self.send.item.at.saturating_add(life)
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
        self.out.retain(|o| now < o.send.item.at.saturating_add(ASK_LIFE));
    }
}

/// This device's file, and all of them as one
pub struct Read {
    pub mine: Kept,
    pub all: Kept,
}

impl Read {
    /// What no box ever knew the key of, and whose time is over: a yes, or what
    /// is said to a friend, was for something over on the other side, and is over
    /// here too
    pub fn end_unknown(&mut self, now: u64) {
        let (over, left) = std::mem::take(&mut self.mine.out).into_iter().partition::<Vec<_>, _>(|o| o.unknown && o.over(now));
        self.mine.out = left;
        for o in over {
            let them = &o.send.item.to;
            if let Some(record) = self.all.of(them).refused(&o.send) {
                self.all.people.insert(hex::encode(them), record.clone());
                self.mine.people.insert(hex::encode(them), record);
            }
        }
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

pub fn write(device: &Device, mine: &mut Kept, now: u64) -> Result<(), String> {
    mine.tidy(now);
    let text = serde_json::to_vec(mine).map_err(|e| e.to_string())?;
    device.by("people").save_file(&file(device)?, &text)
}
