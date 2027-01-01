//! What a person keeps of each other person, one record each, and what
//! changes it: their own choices, and what is received. Two devices that
//! changed the same record merge to one, the same on both (`Record::merge`):
//! a later choice of the person wins, and nothing received ever counts as one.

use crate::item::{Item, Pass, Say};
use crate::link::Link;
use crate::{Id, Key, DAY};
use serde::{Deserialize, Serialize};

/// An ask, unanswered, is gone after this
pub const ASK_LIFE: u64 = 30 * DAY;
/// After a decline, that person's asks are dropped for this long
pub const QUIET: u64 = 90 * DAY;
/// Friends and open asks together: what the padded list of passes holds
pub const MOST: usize = 1000;
/// What the list of passes is padded to: the first that holds them
pub const PADS: [usize; 3] = [64, 256, 1024];

/// Who may ask. The person's own device keeps to it; an asker sees no difference
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    #[default]
    Anyone,
    Link,
    Nobody,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub who: Who,
    /// when `who` was chosen
    pub at: u64,
    /// the person's own secret passes are made from, so that two of their
    /// devices taking in one item give the same pass
    #[serde(with = "hex_key")]
    pub secret: [u8; 32],
}

// never printed whole: it makes keys
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Settings({:?} at {})", self.who, self.at)
    }
}

impl Settings {
    pub fn new() -> Result<Settings, String> {
        Ok(Settings { who: Who::default(), at: 0, secret: crate::random()? })
    }

    /// The later choice; of two at once the one that lets fewer ask. Of two
    /// secrets one, the same on both devices
    pub fn merge(self, other: Settings) -> Settings {
        let (who, at) = if (other.at, other.who) > (self.at, self.who) { (other.who, other.at) } else { (self.who, self.at) };
        Settings { who, at, secret: self.secret.min(other.secret) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Nothing,
    /// they asked
    Wants,
    /// I asked
    Asked,
    Friend,
    Declined,
    Removed,
    Blocked,
}

impl State {
    // of two changes in one second, the one that shuts more
    fn rank(self) -> u8 {
        self as u8
    }
}

mod key {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(k: &Option<[u8; 32]>, s: S) -> Result<S::Ok, S::Error> {
        match k {
            Some(k) => s.serialize_str(&hex::encode(k)),
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Option<[u8; 32]>, D::Error> {
        let Some(t) = Option::<String>::deserialize(d)? else { return Ok(None) };
        let mut k = [0; 32];
        hex::decode_to_slice(t, &mut k).map_err(D::Error::custom)?;
        Ok(Some(k))
    }
}

/// One person, as this one keeps them. Holds keys: stored sealed, never shown
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub state: State,
    /// when this person last chose something about them
    pub chosen: u64,
    /// when this last changed, by a choice or by something received
    pub at: u64,
    /// nothing received that is dated up to here counts any more
    pub floor: u64,
    /// the ask or link it stands on
    #[serde(with = "hex_key")]
    pub id: Id,
    /// the pass they were given, which writes to my inbox
    #[serde(default, with = "key", skip_serializing_if = "Option::is_none")]
    pub mine: Option<[u8; 32]>,
    /// the pass they gave, which writes to theirs
    #[serde(default, with = "key", skip_serializing_if = "Option::is_none")]
    pub theirs: Option<[u8; 32]>,
    /// the one-off key the ask went out under, to take it back with
    #[serde(default, with = "key", skip_serializing_if = "Option::is_none")]
    pub sent: Option<[u8; 32]>,
}

mod hex_key {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer, const N: usize>(k: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(k))
    }
    pub fn deserialize<'d, D: Deserializer<'d>, const N: usize>(d: D) -> Result<[u8; N], D::Error> {
        let mut k = [0; N];
        hex::decode_to_slice(String::deserialize(d)?, &mut k).map_err(D::Error::custom)?;
        Ok(k)
    }
}

impl std::fmt::Debug for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Record({:?} chosen {} at {} floor {} {})", self.state, self.chosen, self.at, self.floor, hex::encode(self.id))
    }
}

impl Default for Record {
    fn default() -> Record {
        Record { state: State::Nothing, chosen: 0, at: 0, floor: 0, id: [0; 16], mine: None, theirs: None, sent: None }
    }
}

/// Which key an item is written with. Items for one person are sent in the
/// order they were made, the next once the box answered the one before
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum With {
    /// a new one-off key, paid for with a stamp
    Stamp(Pass),
    /// the one-off key the ask went out under
    Sent(Pass),
    Pass(Pass),
    /// the link's one answer
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Send {
    pub item: Item,
    pub with: With,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub record: Record,
    pub send: Option<Send>,
}

/// Why a choice was not taken, for the person to read
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Not {
    Yourself,
    Blocked,
    AlreadyFriends,
    AlreadyAsked,
    NothingWaiting,
    NotFriends,
}

impl std::fmt::Display for Not {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Not::Yourself => "That is you.",
            Not::Blocked => "You blocked this person. Unblock them first.",
            Not::AlreadyFriends => "You are friends already.",
            Not::AlreadyAsked => "You asked already.",
            Not::NothingWaiting => "Nothing is waiting to be answered.",
            Not::NotFriends => "You are not friends.",
        })
    }
}

/// The two accounts a change is between, and the secret of `me`'s settings
#[derive(Clone, Copy)]
pub struct Pair {
    pub me: Key,
    pub them: Key,
    pub secret: [u8; 32],
}

/// How something received was written, as the box that kept it says
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    /// with a stamp, by anyone
    Stamp,
    /// with a pass this person gave
    Pass,
}

impl Pair {
    /// whether `item` is from the one to the other of these two
    pub fn between(&self, item: &Item) -> bool {
        item.to == self.me && item.from == self.them
    }
    // the pass for them that belongs to this ask or link
    fn pass(&self, id: Id) -> Pass {
        let text = [&b"pass"[..], &self.them, &id].concat();
        Pass(*blake3::keyed_hash(&self.secret, &text).as_bytes())
    }
    fn say(&self, id: Id, at: u64, say: Say, with: With) -> Option<Send> {
        Some(Send { item: Item { from: self.me, to: self.them, id, at, say }, with })
    }
}

impl Record {
    /// What it is now: an ask past its time is nothing, and so is a link opened
    /// when its answer can come no more (a box keeps the opening for ASK_LIFE,
    /// and what was said to it at the end of that for as long again)
    pub fn state_at(&self, now: u64) -> State {
        match self.state {
            State::Asked | State::Wants if now >= self.at.saturating_add(ASK_LIFE) => State::Nothing,
            State::Friend if self.theirs.is_none() && now >= self.at.saturating_add(2 * ASK_LIFE + DAY) => State::Nothing,
            s => s,
        }
    }

    /// Two devices' versions of one record. The later choice wins; of one
    /// choice, the later change. The same whichever way round, and however often
    pub fn merge(&self, other: &Record) -> Record {
        let order = |r: &Record| (r.chosen, r.at, r.state.rank(), r.id, r.theirs, r.mine, r.sent);
        let mut r = if order(other) > order(self) { other.clone() } else { self.clone() };
        r.floor = self.floor.max(other.floor);
        r
    }

    // the person chose, now: never earlier than what they chose before, nor
    // than what the other said last (`floor`). Their clock may be ahead of
    // this one, and they take nothing dated before their own end
    fn choose(&self, state: State, now: u64) -> Record {
        let t = now.max(self.chosen + 1).max(self.floor + 1);
        Record { state, chosen: t, at: t.max(self.at), ..Record { floor: self.floor, id: self.id, ..Record::default() } }
    }

    // the same, and nothing received before now counts any more. A link opened
    // and ended before its maker's pass came leaves no way to tell them: my
    // pass stays until it comes, so that they can be told then (`over`)
    fn end(&self, state: State, now: u64) -> Record {
        let r = self.choose(state, now);
        let untold = match self.state {
            State::Friend => self.theirs.is_none(),
            State::Asked | State::Wants => false,
            _ => true,
        };
        Record { floor: r.at, mine: self.mine.filter(|_| untold), ..r }
    }

    // something received changed it: their own choice stays as it was
    fn received(&self, state: State, item: &Item) -> Record {
        Record { state, at: item.at.max(self.at), ..self.clone() }
    }

    /// Ask someone to be friends; a yes at once when they asked already
    pub fn ask(&self, pair: Pair, now: u64) -> Result<Change, String> {
        if pair.me == pair.them {
            return Err(Not::Yourself.to_string());
        }
        match self.state_at(now) {
            State::Blocked => Err(Not::Blocked.to_string()),
            State::Friend => Err(Not::AlreadyFriends.to_string()),
            State::Asked => Err(Not::AlreadyAsked.to_string()),
            State::Wants => self.accept(pair, now),
            State::Nothing | State::Declined | State::Removed => {
                let (id, sent) = (crate::random()?, Pass::new()?);
                let mine = pair.pass(id);
                let record = Record { id, mine: Some(mine.0), sent: Some(sent.0), ..self.choose(State::Asked, now) };
                let send = pair.say(id, record.at, Say::Ask(mine), With::Stamp(sent));
                Ok(Change { record, send })
            }
        }
    }

    /// Say yes to their ask
    pub fn accept(&self, pair: Pair, now: u64) -> Result<Change, String> {
        let (State::Wants, Some(theirs)) = (self.state_at(now), self.theirs) else {
            return Err(Not::NothingWaiting.to_string());
        };
        let mine = pair.pass(self.id);
        let record = Record { mine: Some(mine.0), theirs: Some(theirs), ..self.choose(State::Friend, now) };
        let send = pair.say(record.id, record.at, Say::Yes(mine), With::Pass(Pass(theirs)));
        Ok(Change { record, send })
    }

    /// Say no: nothing is sent
    pub fn decline(&self, now: u64) -> Result<Change, String> {
        if self.state_at(now) != State::Wants {
            return Err(Not::NothingWaiting.to_string());
        }
        Ok(Change { record: self.end(State::Declined, now), send: None })
    }

    /// Take back my ask
    pub fn withdraw(&self, pair: Pair, now: u64) -> Result<Change, String> {
        let (State::Asked, Some(sent)) = (self.state_at(now), self.sent) else {
            return Err(Not::NothingWaiting.to_string());
        };
        let record = self.end(State::Nothing, now);
        let send = pair.say(self.id, record.at, Say::Withdrawn, With::Sent(Pass(sent)));
        Ok(Change { record, send })
    }

    /// No longer friends: both lists lose the other
    pub fn remove(&self, pair: Pair, now: u64) -> Result<Change, String> {
        if self.state != State::Friend {
            return Err(Not::NotFriends.to_string());
        }
        let record = self.end(State::Removed, now);
        let send = self.theirs.and_then(|p| pair.say(self.id, record.at, Say::Ended, With::Pass(Pass(p))));
        Ok(Change { record, send })
    }

    /// Block: what is sent is what removing or withdrawing sends
    pub fn block(&self, pair: Pair, now: u64) -> Result<Change, String> {
        if pair.me == pair.them {
            return Err(Not::Yourself.to_string());
        }
        let send = match self.state_at(now) {
            State::Blocked => return Err(Not::Blocked.to_string()),
            State::Friend => self.remove(pair, now)?.send,
            State::Asked => self.withdraw(pair, now)?.send,
            _ => None,
        };
        Ok(Change { record: self.end(State::Blocked, now), send })
    }

    pub fn unblock(&self, now: u64) -> Result<Change, String> {
        if self.state != State::Blocked {
            return Err("You have not blocked this person.".into());
        }
        Ok(Change { record: self.end(State::Nothing, now), send: None })
    }

    /// Open somebody's link: they said yes by making it, this is the other
    pub fn open_link(&self, pair: Pair, code: &crate::link::Code, now: u64) -> Result<Change, String> {
        if code.maker != pair.them {
            return Err("This link is somebody else's.".into());
        }
        if pair.me == pair.them {
            return Err(Not::Yourself.to_string());
        }
        match self.state_at(now) {
            State::Blocked => return Err(Not::Blocked.to_string()),
            State::Friend => return Err(Not::AlreadyFriends.to_string()),
            _ => {}
        }
        // opened by this person before, and ended since
        if self.id == code.id() {
            return Err("This link was used already.".into());
        }
        let mine = self.pass_for(pair, code.id());
        let record = Record { id: code.id(), mine: Some(mine.0), ..self.choose(State::Friend, now) };
        let send = pair.say(record.id, record.at, Say::Yes(mine), With::Link);
        Ok(Change { record, send })
    }

    // the pass they have from me already, or the one for this ask or link
    fn pass_for(&self, pair: Pair, id: Id) -> Pass {
        self.mine.map_or_else(|| pair.pass(id), Pass)
    }

    // They said yes (an ask, or an answer to my link) and so did I: friends,
    // and they are sent my yes. When both did this at once each takes the
    // other's in, and the smaller id stays on both
    fn both(&self, pair: Pair, item: &Item, theirs: Pass, now: u64) -> Change {
        let mine = self.pass_for(pair, item.id);
        let mut record = self.received(State::Friend, item);
        record.id = match (self.state, self.theirs) {
            (State::Friend, Some(t)) if t == theirs.0 => self.id.min(item.id),
            // a link of theirs is opened too: that stands if this is taken back
            (State::Friend, None) => self.id,
            _ => item.id,
        };
        (record.mine, record.theirs, record.sent) = (Some(mine.0), Some(theirs.0), None);
        Change { record, send: pair.say(item.id, now, Say::Yes(mine), With::Pass(theirs)) }
    }

    /// An answer to a link of mine. None when it changes nothing; the link is
    /// closed either way, since its one answer came
    pub fn link_answered(&self, pair: Pair, item: &Item, link: &Link, who: Who, now: u64) -> Option<Change> {
        let Say::Yes(theirs) = item.say else { return None };
        if !pair.between(item) || link.code().is_none_or(|c| c.id() != item.id || c.maker != item.to) {
            return None;
        }
        // already taken in, by this device or another
        if self.state == State::Friend && self.id == item.id {
            return None;
        }
        // the yes was the link's making: a later no to this person stands
        let since = self.chosen >= link.made && matches!(self.state, State::Removed | State::Declined);
        if !link.open(now) || who == Who::Nobody || self.state == State::Blocked || since {
            return self.over(pair, item.id, theirs, now);
        }
        let mut c = self.both(pair, item, theirs, now);
        c.record.chosen = c.record.chosen.max(link.made);
        Some(c)
    }

    // they hold something this list does not: told it is over, as Remove
    // does; not when a yes of this person's is on its way to them, which
    // settles it
    fn over(&self, pair: Pair, id: Id, theirs: Pass, now: u64) -> Option<Change> {
        if matches!(self.state_at(now), State::Asked | State::Friend) {
            return None;
        }
        Some(Change { record: Record { mine: None, ..self.clone() }, send: pair.say(id, now, Say::Ended, With::Pass(theirs)) })
    }

    /// Something received, opened and checked (`Item::open`). None when it
    /// changes nothing and nothing is sent
    pub fn receive(&self, pair: Pair, item: &Item, door: Door, who: Who, now: u64) -> Option<Change> {
        if !pair.between(item) || now >= item.at.saturating_add(ASK_LIFE + DAY) {
            return None;
        }
        // a stamp lets anyone in, to ask and nothing more
        if (door == Door::Stamp) != matches!(item.say, Say::Ask(_) | Say::Withdrawn) {
            return None;
        }
        let state = self.state_at(now);
        let old = item.at <= self.floor;
        let same = self.id == item.id;
        match item.say {
            Say::Ask(_) if old => None,
            Say::Ask(theirs) => match state {
                State::Blocked => None,
                State::Declined if now < self.chosen.saturating_add(QUIET) => None,
                State::Friend if same || (self.theirs.is_some() && item.at <= self.at) => None,
                // both asked, so both said yes; or a friend whose list lost
                // this person, whose yes here still stands
                State::Asked | State::Friend => Some(self.both(pair, item, theirs, now)),
                _ if who != Who::Anyone => None,
                State::Wants if item.at <= self.at => None,
                _ => {
                    let mut record = self.received(State::Wants, item);
                    (record.id, record.mine, record.theirs, record.sent) = (item.id, None, Some(theirs.0), None);
                    Some(Change { record, send: None })
                }
            },
            Say::Yes(theirs) => match state {
                State::Asked if same => Some(self.answered(item, theirs, item.id)),
                // from before the end of an earlier friendship
                State::Friend if old => None,
                State::Friend if self.theirs.is_none() => Some(self.answered(item, theirs, self.id.min(item.id))),
                State::Friend if self.theirs == Some(theirs.0) && item.id < self.id => Some(self.answered(item, theirs, item.id)),
                // another pass, for the same or a newer yes
                State::Friend if self.theirs != Some(theirs.0) && (same || item.at > self.at) => Some(self.answered(item, theirs, item.id)),
                State::Friend => None,
                _ => self.over(pair, item.id, theirs, now),
            },
            // the app takes those; they change nothing between the two
            Say::Servers(_) | Say::Join(_) | Say::Face(_) | Say::Contact(_) => None,
            Say::Withdrawn | Say::Ended if old && !same => None,
            // It is over from their side: what they sent before no longer
            // counts, whatever order it comes in. A yes here and a withdrawal
            // there can cross, and it is withdrawn
            // friends by something else than the ask taken back
            Say::Withdrawn if state == State::Friend && !same => None,
            Say::Withdrawn | Say::Ended => {
                let later = item.at > self.at && matches!(state, State::Wants | State::Friend);
                if later || (same && matches!(state, State::Wants | State::Friend | State::Asked)) {
                    return Some(self.gone(item));
                }
                Some(Change { record: Record { floor: item.at, ..self.clone() }, send: None })
            }
        }
    }

    // my ask, or my opening of a link, was answered
    fn answered(&self, item: &Item, theirs: Pass, id: Id) -> Change {
        let mut record = self.received(State::Friend, item);
        (record.id, record.theirs, record.sent) = (id, Some(theirs.0), None);
        Change { record, send: None }
    }

    // they ended it: the keys go, and nothing sent before counts
    fn gone(&self, item: &Item) -> Change {
        let r = self.received(State::Nothing, item);
        Change { record: Record { floor: self.floor.max(item.at), mine: None, theirs: None, sent: None, ..r }, send: None }
    }

    /// The other's box refused what was sent, for good: that key writes there
    /// no longer, or the link was answered or is old. So a yes was for
    /// something already over there, and is over here too; and so is a
    /// friendship whose own key it was, whatever was said. Not for a box that
    /// did not answer: that is sent again
    pub fn refused(&self, sent: &Send) -> Option<Record> {
        let stood = self.state == State::Friend
            && match sent.with {
                With::Pass(p) => self.theirs == Some(p.0),
                With::Link => matches!(sent.item.say, Say::Yes(_)) && self.theirs.is_none() && self.id == sent.item.id,
                _ => false,
            };
        stood.then(|| Record { state: State::Nothing, at: self.at.max(sent.item.at), mine: None, theirs: None, sent: None, ..self.clone() })
    }

    /// Whether something only a friend may say counts, from the friend it says:
    /// dated after the last end of a friendship with them, and not too old
    pub fn heeds(&self, pair: Pair, item: &Item, door: Door, now: u64) -> bool {
        self.state == State::Friend
            && door == Door::Pass
            && pair.between(item)
            && item.at > self.floor
            && now < item.at.saturating_add(ASK_LIFE + DAY)
    }

    /// Whether something only a friend may say came before the yes that makes them
    /// one, or before this device heard of it: it is looked at again for a day
    pub fn early(&self, pair: Pair, item: &Item, door: Door, now: u64) -> bool {
        matches!(self.state, State::Nothing | State::Asked | State::Wants)
            && door == Door::Pass
            && pair.between(item)
            && item.at > self.floor
            && now < item.at.saturating_add(DAY)
    }

    /// Something said to a friend, under the pass they gave. None while there is
    /// none: an opened link not answered yet
    pub fn tell(&self, pair: Pair, say: Say, at: u64) -> Option<Send> {
        let theirs = self.theirs.filter(|_| self.state == State::Friend)?;
        pair.say(self.id, at, say, With::Pass(Pass(theirs)))
    }

    /// Whether an invitation from this person is shown
    pub fn hears(&self) -> bool {
        self.state != State::Blocked
    }
}

/// The public keys that may write to this person's inbox, for their boxes:
/// one for each friend and open ask, in an order and a number that say
/// nothing of how many there are. `secret` is the settings' own
pub fn passes<'a>(records: impl IntoIterator<Item = &'a Record>, secret: &[u8; 32], now: u64) -> Result<Vec<Key>, String> {
    let mut keys: Vec<Key> = records
        .into_iter()
        .filter(|r| match r.state_at(now) {
            State::Friend => true,
            _ => now < r.at.saturating_add(ASK_LIFE),
        })
        .filter_map(|r| r.mine.map(|m| Pass(m).public()))
        .collect();
    let size = PADS.into_iter().find(|n| keys.len() <= *n).filter(|_| keys.len() <= MOST).ok_or("Your list is full.")?;
    for i in keys.len()..size {
        let seed = blake3::keyed_hash(secret, &[&b"pad"[..], &(i as u64).to_be_bytes()].concat());
        keys.push(Pass(*seed.as_bytes()).public());
    }
    keys.sort_unstable();
    Ok(keys)
}
