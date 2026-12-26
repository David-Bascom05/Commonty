//! What a person is told outside the window (docs/design/people.md): somebody
//! asks to be their friend, or a friend let them in to a game server. The first
//! look after an unlock is what was there already, which the window shows; only
//! what comes after it is news. Nothing of it is kept.
use crate::Held;
use commonty_app_device::sitting::Sitting;
use commonty_people::list::State;
use commonty_people::Key;
use std::collections::BTreeSet;

/// Something to say, once
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// `person` (their id) asks to be a friend
    Asks { person: String, name: String },
    /// a friend's server that this person may join now
    LetIn { server: String, friend: String },
}

/// A game server this person may join, as the network's records say
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joinable {
    pub thing: String,
    pub name: String,
    pub owner: Key,
}

// what was there at the last look, by what tells one from a later one like it
#[derive(Default)]
pub(crate) struct Seen(Option<BTreeSet<String>>);

impl Seen {
    fn new_of(&mut self, all: Vec<(String, News)>) -> Vec<News> {
        let keys = all.iter().map(|(k, _)| k.clone()).collect();
        let Some(before) = self.0.replace(keys) else { return vec![] };
        all.into_iter().filter(|(k, _)| !before.contains(k)).map(|(_, n)| n).collect()
    }
}

/// What came since the last look. Nobody but a friend is heard of here for a
/// server: anybody who knows a username can put it on their server's list, under
/// a name they choose
pub(crate) fn news(sitting: &Sitting, servers: Vec<Joinable>) -> Result<Vec<News>, String> {
    let t = crate::now();
    let all = crate::reading(sitting)?.all;
    let st = sitting.device().users()?.display_state().0;
    let name = |k: &Key| crate::name_of(&st, k);
    let mut now = vec![];
    for (k, r) in all.people.iter().filter(|(_, r)| r.state_at(t) == State::Wants) {
        // an account the log no longer has asks nothing
        if let Some(name) = crate::person(k).ok().and_then(|k| name(&k)) {
            now.push((format!("ask {k} {}", r.at), News::Asks { person: k.clone(), name }));
        }
    }
    for s in servers {
        if all.of(&s.owner).state_at(t) != State::Friend {
            continue;
        }
        if let Some(friend) = name(&s.owner) {
            now.push((format!("server {}", s.thing), News::LetIn { server: s.name, friend }));
        }
    }
    sitting.memory(|h: &mut Held| h.news.new_of(now)).ok_or_else(|| "locked".to_string())
}
