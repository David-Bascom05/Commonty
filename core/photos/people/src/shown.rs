//! What the People page shows: the groups worked out from the numbers and
//! from what was said. What the person says is shown at once by `follow`,
//! without the numbers; the whole is then worked out anew behind the window.
use crate::group::{group, Limits, One};
use crate::said::{Id, People, Word};
use crate::{Photo, Place, Spot};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A face as the model in use found it
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub place: Place,
    pub clear: f32,
    pub numbers: Vec<f32>,
    pub clothes: Vec<f32>,
}

/// A photo that was looked at
#[derive(Debug, Clone, Default)]
pub struct Looked {
    pub photo: Photo,
    pub taken: i64,
    pub at: Option<(f64, f64)>,
    pub faces: Vec<Found>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub spot: Spot,
    /// which face of its photo
    pub nth: usize,
    pub taken: i64,
    pub clear: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub who: Option<Id>,
    /// the clearest first
    pub faces: Vec<usize>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub seen: Vec<Seen>,
    pub groups: Vec<Group>,
    /// photos somebody is in, as was said, where this model finds no face
    pub lost: BTreeMap<Id, BTreeSet<Photo>>,
    /// two groups that may be one person, by their keys, the likest first
    pub questions: Vec<(String, String)>,
}

/// Longer than this between two photos, and another event has begun; and an event is no longer than a day
const PAUSE: i64 = 3 * 3600;
const LONGEST: i64 = 16 * 3600;
/// Nor further than this from where it began, in kilometres
const FAR: f64 = 30.0;

fn kilometres(a: (f64, f64), b: (f64, f64)) -> f64 {
    let along = (a.1 - b.1).to_radians() * ((a.0 + b.0) / 2.0).to_radians().cos();
    (a.0 - b.0).to_radians().hypot(along) * 6371.0
}

/// Each photo's event, by a number
pub fn events(photos: &[Looked]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..photos.len()).collect();
    order.sort_by_key(|i| (photos[*i].taken, *i));
    let mut out = vec![0; photos.len()];
    let (mut n, mut began, mut last, mut place) = (0, i64::MIN, i64::MIN, None);
    for i in order {
        let p = &photos[i];
        let far = p.at.zip(place).is_some_and(|(a, b)| kilometres(a, b) > FAR);
        if p.taken.saturating_sub(last) > PAUSE || p.taken.saturating_sub(began) > LONGEST || far {
            (n, began, place) = (n + 1, p.taken, None);
        }
        last = p.taken;
        place = place.or(p.at);
        out[i] = n;
    }
    out
}

/// How many of a person's clearest faces of each year a word said of a whole group is tied to
const TIED: usize = 12;

impl Shown {
    /// Worked out anew. None: `go` ended it
    pub fn of(photos: &[Looked], said: &People, limits: Limits, go: &mut dyn FnMut() -> bool) -> Option<Shown> {
        let events = events(photos);
        let ids: Vec<Id> = said.all().into_keys().collect();
        let at: HashMap<&str, usize> = ids.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
        let (mut ones, mut out) = (Vec::new(), Shown::default());
        for (n, p) in photos.iter().enumerate() {
            let places: Vec<Place> = p.faces.iter().map(|f| f.place).collect();
            let (words, lost) = said.words(&p.photo, &places);
            for who in lost {
                out.lost.entry(who).or_default().insert(p.photo.clone());
            }
            for (nth, (f, w)) in p.faces.iter().zip(words).enumerate() {
                ones.push(One {
                    photo: n,
                    place: f.place,
                    at: p.taken,
                    event: events[n],
                    clear: f.clear,
                    numbers: f.numbers.clone(),
                    clothes: f.clothes.clone(),
                    who: w.who.and_then(|w| at.get(w.as_str()).copied()),
                    not: w.not.iter().filter_map(|w| at.get(w.as_str()).copied()).collect(),
                });
                out.seen.push(Seen { spot: Spot { photo: p.photo.clone(), place: f.place }, nth, taken: p.taken, clear: f.clear });
            }
        }
        let apart = said.apart().iter().filter_map(|(a, b)| Some((*at.get(a.as_str())?, *at.get(b.as_str())?))).collect();
        let g = group(&ones, limits, &apart, go)?;
        out.groups = g.groups.into_iter().map(|g| Group { who: g.who.map(|w| ids[w].clone()), faces: g.faces }).collect();
        out.questions = g.questions.iter().map(|q| (out.key(&out.groups[q.one]), out.key(&out.groups[q.two]))).collect();
        Some(out)
    }

    /// What a group is called until it is worked out anew: the person's id, or its clearest face
    pub fn key(&self, g: &Group) -> String {
        g.who.clone().unwrap_or_else(|| g.faces.first().map_or(String::new(), |f| format!("{}-{}", self.seen[*f].spot.photo, self.seen[*f].nth)))
    }

    pub fn group(&self, key: &str) -> Option<&Group> {
        self.groups.iter().find(|g| self.key(g) == key)
    }

    /// The photos of a group, each once
    pub fn photos(&self, g: &Group) -> BTreeSet<&Photo> {
        let lost = g.who.as_ref().and_then(|w| self.lost.get(w));
        g.faces.iter().map(|f| &self.seen[*f].spot.photo).chain(lost.into_iter().flatten()).collect()
    }

    /// The faces a word said of a whole group is tied to: some of the clearest of every year, so that it holds for
    /// another model and a child grown up, and no record grows without end
    pub fn tied(&self, g: &Group) -> Vec<Spot> {
        let mut years: BTreeMap<i64, usize> = BTreeMap::new();
        let mut out = Vec::new();
        for f in &g.faces {
            let s = &self.seen[*f];
            let n = years.entry(s.taken.div_euclid(31_556_952)).or_default();
            if *n < TIED {
                *n += 1;
                out.push(s.spot.clone());
            }
        }
        out
    }

    /// The faces of a group that are in these photos
    pub fn faces_in(&self, g: &Group, photos: &BTreeSet<Photo>) -> Vec<Spot> {
        g.faces.iter().map(|f| &self.seen[*f].spot).filter(|s| photos.contains(&s.photo)).cloned().collect()
    }

    /// After something was said: every face that was spoken of is where it belongs, and who was joined is one. What
    /// else follows from it, for faces like these, comes with the next `of`
    pub fn follow(&mut self, said: &People) {
        let mut by: HashMap<&Photo, Vec<usize>> = HashMap::new();
        self.seen.iter().enumerate().for_each(|(i, s)| by.entry(&s.spot.photo).or_default().push(i));
        let spoken: BTreeSet<&Photo> = said.0.values().flat_map(|p| p.faces.values()).map(|f| &f.spot.photo).collect();
        let mut words: HashMap<usize, Word> = HashMap::new();
        let mut lost: BTreeMap<Id, BTreeSet<Photo>> = BTreeMap::new();
        for photo in spoken {
            // only a photo of the library: one that is hidden or gone is not shown for a word once said of it
            let Some(faces) = by.get(photo) else {
                for (who, photos) in &self.lost {
                    if photos.contains(photo) && said.0.contains_key(who) {
                        lost.entry(said.root(who)).or_default().insert(photo.clone());
                    }
                }
                continue;
            };
            let places: Vec<Place> = faces.iter().map(|i| self.seen[*i].spot.place).collect();
            let (w, l) = said.words(photo, &places);
            words.extend(faces.iter().copied().zip(w));
            l.into_iter().for_each(|who| { lost.entry(who).or_default().insert(photo.clone()); });
        }
        let mut of: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
        let mut rest: Vec<Group> = Vec::new();
        for g in std::mem::take(&mut self.groups) {
            let who = g.who.filter(|w| said.0.contains_key(w)).map(|w| said.root(&w));
            // the group is a person's as soon as most of what was said of its faces says so
            let mut votes: BTreeMap<&Id, usize> = BTreeMap::new();
            g.faces.iter().filter_map(|f| words.get(f)?.who.as_ref()).for_each(|w| *votes.entry(w).or_default() += 1);
            let who = who.or_else(|| votes.into_iter().max_by_key(|(_, n)| *n).map(|(w, _)| w.clone()));
            let mut left = Vec::new();
            for f in g.faces {
                let w = words.get(&f);
                match (w.and_then(|w| w.who.clone()), &who) {
                    (Some(w), _) => of.entry(w).or_default().push(f),
                    (None, Some(who)) if w.is_some_and(|w| w.not.contains(who)) => left.push(f),
                    (None, Some(who)) => of.entry(who.clone()).or_default().push(f),
                    (None, None) => left.push(f),
                }
            }
            if !left.is_empty() {
                rest.push(Group { who: None, faces: left });
            }
        }
        rest.extend(of.into_iter().map(|(who, faces)| Group { who: Some(who), faces }));
        for g in &mut rest {
            g.faces.sort_by(|a, b| self.seen[*b].clear.total_cmp(&self.seen[*a].clear).then(a.cmp(b)));
        }
        self.lost = lost;
        self.groups = rest;
        let many: Vec<usize> = self.groups.iter().map(|g| self.photos(g).len()).collect();
        let mut order: Vec<usize> = (0..many.len()).collect();
        order.sort_by(|a, b| many[*b].cmp(&many[*a]));
        self.groups = order.into_iter().map(|i| self.groups[i].clone()).collect();
        // a question is open while both are there and nobody said they are two
        let apart = said.apart();
        let keys: BTreeSet<String> = self.groups.iter().map(|g| self.key(g)).collect();
        let now = |k: &str| if said.0.contains_key(k) { said.root(k) } else { k.to_string() };
        let mut asked = BTreeSet::new();
        self.questions = std::mem::take(&mut self.questions).into_iter().map(|(a, b)| (now(&a), now(&b))).filter(|(a, b)| {
            let pair = if a < b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
            a != b && keys.contains(a) && keys.contains(b) && !apart.contains(&pair) && asked.insert(pair)
        }).collect();
    }

    /// Without these photos: hidden, put in Trash or deleted
    pub fn without(&mut self, gone: &dyn Fn(&Photo) -> bool) {
        let keep: Vec<Option<usize>> = self.seen.iter().scan(0, |n, s| {
            let k = (!gone(&s.spot.photo)).then(|| { *n += 1; *n - 1 });
            Some(k)
        }).collect();
        let keys: Vec<String> = self.groups.iter().map(|g| self.key(g)).collect();
        self.seen.retain(|s| !gone(&s.spot.photo));
        for g in &mut self.groups {
            g.faces = g.faces.iter().filter_map(|f| keep[*f]).collect();
        }
        self.lost.values_mut().for_each(|p| p.retain(|p| !gone(p)));
        self.lost.retain(|_, p| !p.is_empty());
        // one without a face is told by another from now on, and a question by its new name
        let renamed: HashMap<String, String> = keys.into_iter().zip(&self.groups).filter(|(_, g)| !g.faces.is_empty()).map(|(k, g)| (k, self.key(g))).collect();
        self.questions = std::mem::take(&mut self.questions).into_iter().filter_map(|(a, b)| Some((renamed.get(&a)?.clone(), renamed.get(&b)?.clone()))).collect();
        self.groups.retain(|g| !g.faces.is_empty() || g.who.as_ref().is_some_and(|w| self.lost.contains_key(w)));
    }
}
