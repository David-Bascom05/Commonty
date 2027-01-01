//! Faces into groups of one person each, in two passes: first small groups
//! whose faces surely are one person, then these joined by the likeness of
//! all of one to all of the other, never by a chain of neighbours (as Apple
//! describes it in "Recognizing People in Photos Through Private On-Device
//! Machine Learning", 2021). What the person said comes first and is never
//! undone; two faces in one photo are two people; in doubt it is a question.
use crate::Place;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// At what likeness two faces are one person: the model's own
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub surely: f32,
    pub maybe: f32,
}

impl Limits {
    /// Where two groups are joined. The likeness of all faces to all is steadier than that of one pair, so less of it
    /// is enough
    fn joins(&self) -> f32 {
        self.maybe + (self.surely - self.maybe) * JOINS
    }
}

const JOINS: f32 = 0.35;

/// So many pairs are needed to measure by; until then only what would be one person for any model is
const PAIRS: usize = 300;
const UNKNOWN: Limits = Limits { surely: 0.7, maybe: 0.6 };

/// The limits of a model whose maker did not say them, by the person's own photos: two faces in one photo are two
/// people, and how alike those are, in the middle and how far spread, says from where on two are one. `photos`: the
/// numbers of each photo's clear faces
pub fn measured<'a>(photos: impl Iterator<Item = Vec<&'a [f32]>>) -> Limits {
    let mut like: Vec<f32> = photos.flat_map(|p| (0..p.len()).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| dot(p[i], p[j])).collect::<Vec<_>>()).take(200_000).collect();
    if like.len() < PAIRS {
        return UNKNOWN;
    }
    let middle = |v: &mut [f32]| *v.select_nth_unstable_by(v.len() / 2, f32::total_cmp).1;
    let mid = middle(&mut like);
    // from the middle, so that a mirror, or a picture of somebody in the picture, counts for little
    like.iter_mut().for_each(|l| *l = (*l - mid).abs());
    let far = middle(&mut like) * 1.4826;
    let (maybe, surely) = (mid + 2.3 * far, mid + 3.5 * far);
    Limits { maybe: maybe.clamp(0.05, 0.9), surely: surely.clamp(0.1, 0.95) }
}
/// A face less clear than this begins no group and teaches none anything
const CLEAR: f32 = 0.3;
/// Years between two groups after which a likeness that is not sure is a question
const GAP: i64 = 5;
/// Clothes this alike are the same, and another person's this alike leave it open
pub(crate) const DRESSED: f32 = 0.92;
/// The most questions
const MOST: usize = 200;

/// A face, as the model and the photo tell of it
#[derive(Debug, Clone, Default)]
pub struct One {
    /// which photo, any number that is its own
    pub photo: usize,
    pub place: Place,
    /// when it was taken, in seconds since 1970
    pub at: i64,
    /// photos near each other in time and place have one number
    pub event: usize,
    pub clear: f32,
    /// of length one
    pub numbers: Vec<f32>,
    /// the colours under the face, of length one; empty: not known
    pub clothes: Vec<f32>,
    /// the person the user said it is
    pub who: Option<usize>,
    /// those the user said it is not
    pub not: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// the person the user named, or spoke of
    pub who: Option<usize>,
    /// its faces, the clearest first
    pub faces: Vec<usize>,
}

/// Two groups that may be one person
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Question {
    pub one: usize,
    pub two: usize,
    pub like: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Groups {
    /// the largest first
    pub groups: Vec<Group>,
    /// the likest first
    pub questions: Vec<Question>,
}

/// A group while it is made
#[derive(Clone, Default)]
struct Part {
    who: Option<usize>,
    faces: Vec<usize>,
    photos: BTreeSet<usize>,
    not: BTreeSet<usize>,
    /// one, but for a person of whom the user said that faces are theirs which are not alike: with and without a beard,
    /// at four and at forty. The mean of them all would be like nobody
    looks: Vec<Look>,
    again: u32,
}

#[derive(Clone, Default)]
struct Look {
    /// of its clear faces: their numbers added up, and how many; and the same by year
    sum: Vec<f32>,
    count: f32,
    years: BTreeMap<i64, (Vec<f32>, f32)>,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    // in eights, which a compiler makes one step of
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(x, y)| x * y).sum();
    let mut s = [0.0f32; 8];
    for (x, y) in a8.zip(b8) {
        for i in 0..8 {
            s[i] += x[i] * y[i];
        }
    }
    s.iter().sum::<f32>() + rest
}

fn add(to: &mut Vec<f32>, of: &[f32]) {
    if to.is_empty() {
        to.extend_from_slice(of);
    } else {
        to.iter_mut().zip(of).for_each(|(t, o)| *t += o);
    }
}

fn year(at: i64) -> i64 {
    at.div_euclid(31_556_952)
}

impl Look {
    fn of(one: &One) -> Look {
        let mut l = Look { sum: one.numbers.clone(), count: 1.0, years: BTreeMap::new() };
        l.years.insert(year(one.at), (one.numbers.clone(), 1.0));
        l
    }

    fn join(&mut self, o: &Look) {
        add(&mut self.sum, &o.sum);
        self.count += o.count;
        for (y, (sum, n)) in &o.years {
            let to = self.years.entry(*y).or_default();
            add(&mut to.0, sum);
            to.1 += n;
        }
    }

    /// The likeness of all its faces to all of the other's; or of those of neighbouring years alone where that is more,
    /// as a child of four is like itself at five and hardly at twelve
    fn like(&self, o: &Look) -> f32 {
        let all = dot(&self.sum, &o.sum) / (self.count * o.count);
        if self.years.len() == 1 && o.years.len() == 1 {
            return all;
        }
        let (mut near, mut pairs) = (0.0, 0.0);
        for (y, (a, n)) in &self.years {
            for (_, (b, m)) in o.years.range(y - 1..=y + 1) {
                near += dot(a, b);
                pairs += n * m;
            }
        }
        if pairs >= 4.0 { all.max(near / pairs) } else { all }
    }

    /// The years between the last of one and the first of the other
    fn gap(&self, o: &Look) -> i64 {
        let ends = |l: &Look| Some((*l.years.first_key_value()?.0, *l.years.last_key_value()?.0));
        let (Some(a), Some(b)) = (ends(self), ends(o)) else { return 0 };
        (b.0 - a.1).max(a.0 - b.1).max(0)
    }
}

impl Part {
    fn take(&mut self, i: usize, one: &One, learn: bool) {
        self.faces.push(i);
        self.photos.insert(one.photo);
        self.not.extend(&one.not);
        if learn {
            let new = Look::of(one);
            let at = self.nearest(&new).1;
            self.learn(new, at);
        }
    }

    fn learn(&mut self, look: Look, at: usize) {
        match self.looks.get_mut(at) {
            Some(l) => l.join(&look),
            None => self.looks.push(look),
        }
    }

    /// How like the look most like it is, and which
    fn nearest(&self, l: &Look) -> (f32, usize) {
        let all = self.looks.iter().enumerate().map(|(i, k)| (k.like(l), i));
        all.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((-1.0, 0))
    }

    /// A face the user said is this person, like the others or not
    fn told(&mut self, i: usize, one: &One, joins: f32) {
        self.take(i, one, false);
        let new = Look::of(one);
        let (like, at) = self.nearest(&new);
        let at = if like >= joins { at } else { self.looks.len() };
        self.learn(new, at);
    }

    fn join(&mut self, o: Part) {
        // the two looks that are alike become one
        let pair = self.likest(&o);
        self.who = self.who.or(o.who);
        self.faces.extend(o.faces);
        self.photos.extend(o.photos);
        self.not.extend(o.not);
        for (k, l) in o.looks.into_iter().enumerate() {
            let at = if k == pair.2 { pair.1 } else { self.looks.len() };
            self.learn(l, at);
        }
        self.again += 1;
    }

    /// How like the two looks are that are most alike, and which they are
    fn likest(&self, o: &Part) -> (f32, usize, usize) {
        let all = o.looks.iter().enumerate().map(|(k, l)| (self.nearest(l), k));
        all.max_by(|a, b| a.0 .0.total_cmp(&b.0 .0)).map_or((-1.0, 0, 0), |((like, at), k)| (like, at, k))
    }

    fn like(&self, o: &Part) -> f32 {
        self.likest(o).0
    }

    fn gap(&self, o: &Part) -> i64 {
        let (_, a, b) = self.likest(o);
        self.looks.get(a).zip(o.looks.get(b)).map_or(0, |(a, b)| a.gap(b))
    }

    /// Whether the two can be one person at all
    fn may(&self, o: &Part, apart: &BTreeSet<(usize, usize)>) -> bool {
        let said = match (self.who, o.who) {
            (Some(a), Some(b)) => a == b || !apart.contains(&(a.min(b), a.max(b))) && !self.not.contains(&b) && !o.not.contains(&a),
            (Some(a), None) => !o.not.contains(&a),
            (None, Some(b)) => !self.not.contains(&b),
            (None, None) => true,
        };
        let (few, many) = if self.photos.len() < o.photos.len() { (self, o) } else { (o, self) };
        said && !few.photos.iter().any(|p| many.photos.contains(p))
    }
}

/// What may be joined, the likest first
struct Pair {
    like: f32,
    a: usize,
    b: usize,
    /// how often each had been joined when this was worked out
    again: (u32, u32),
}
impl PartialEq for Pair {
    fn eq(&self, o: &Pair) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Pair {}
impl PartialOrd for Pair {
    fn partial_cmp(&self, o: &Pair) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Pair {
    fn cmp(&self, o: &Pair) -> std::cmp::Ordering {
        self.like.total_cmp(&o.like).then((o.a, o.b).cmp(&(self.a, self.b)))
    }
}

/// `apart`: people the user said are two, the lower number first. `go` is asked between steps: false ends it, with None
pub fn group(ones: &[One], limits: Limits, apart: &BTreeSet<(usize, usize)>, go: &mut dyn FnMut() -> bool) -> Option<Groups> {
    let mut parts: Vec<Part> = Vec::new();
    // what the user said
    let mut of: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, one) in ones.iter().enumerate() {
        if let Some(who) = one.who {
            let at = *of.entry(who).or_insert_with(|| {
                parts.push(Part { who: Some(who), ..Part::default() });
                parts.len() - 1
            });
            if one.clear >= CLEAR { parts[at].told(i, one, limits.joins()) } else { parts[at].take(i, one, false) }
        }
    }
    // a name given to unclear faces alone: they are all there is to go by
    for p in parts.iter_mut().filter(|p| p.looks.is_empty()) {
        let faces = std::mem::take(&mut p.faces);
        faces.into_iter().for_each(|i| p.told(i, &ones[i], limits.joins()));
    }
    // the first pass, the clearest first, so that the best faces begin the groups. One pair says nothing sure over many
    // years: that is for the second
    let mut order: Vec<usize> = (0..ones.len()).filter(|i| ones[*i].who.is_none() && ones[*i].clear >= CLEAR).collect();
    order.sort_by(|a, b| ones[*b].clear.total_cmp(&ones[*a].clear).then(a.cmp(b)));
    for i in order {
        if !go() {
            return None;
        }
        let mut one = Part::default();
        one.take(i, &ones[i], true);
        let best = parts.iter().enumerate().map(|(k, p)| (p.like(&one), k)).filter(|(l, k)| *l >= limits.surely && parts[*k].may(&one, apart) && parts[*k].gap(&one) < GAP).max_by(|a, b| {
            // as like the one as the other: to whom there is more of, never by whose photo comes first
            a.0.total_cmp(&b.0).then_with(|| parts[a.1].faces.len().cmp(&parts[b.1].faces.len())).then(b.1.cmp(&a.1))
        });
        match best {
            Some((_, k)) => parts[k].take(i, &ones[i], true),
            None => parts.push(one),
        }
    }
    // the second: the likest two become one, until none are like enough
    let joins = limits.joins();
    let mut heap = BinaryHeap::new();
    let ask = |parts: &[Part], a: usize, b: usize| {
        let like = parts[a].like(&parts[b]);
        (like >= joins && parts[a].may(&parts[b], apart)).then(|| Pair { like, a, b, again: (parts[a].again, parts[b].again) })
    };
    for a in 0..parts.len() {
        if !go() {
            return None;
        }
        heap.extend((a + 1..parts.len()).filter_map(|b| ask(&parts, a, b)));
    }
    let mut gone = vec![false; parts.len()];
    while let Some(Pair { like, a, b, again }) = heap.pop() {
        if gone[a] || gone[b] || again != (parts[a].again, parts[b].again) {
            continue;
        }
        // two the user named are joined by the user alone; and a likeness over many years must be a sure one
        if (parts[a].who.is_some() && parts[b].who.is_some()) || (like < limits.surely && parts[a].gap(&parts[b]) >= GAP) {
            continue;
        }
        if !go() {
            return None;
        }
        let other = std::mem::take(&mut parts[b]);
        gone[b] = true;
        parts[a].join(other);
        heap.extend((0..parts.len()).filter(|k| *k != a && !gone[*k]).filter_map(|k| ask(&parts, a.min(k), a.max(k))));
    }
    // the unclear ones, to who they are like, or by their clothes; they teach nothing
    let mut left: Vec<usize> = Vec::new();
    for i in (0..ones.len()).filter(|i| ones[*i].who.is_none() && ones[*i].clear < CLEAR) {
        let mut one = Part::default();
        one.take(i, &ones[i], true);
        let best = (0..parts.len()).filter(|k| !gone[*k]).map(|k| (parts[k].like(&one), k)).filter(|(l, k)| *l >= joins && parts[*k].may(&one, apart)).max_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, k)) => parts[k].take(i, &ones[i], false),
            None => left.push(i),
        }
    }
    dressed(ones, &mut parts, &left, limits, apart);

    let mut at: Vec<usize> = (0..parts.len()).filter(|k| !gone[*k] && !parts[*k].faces.is_empty()).collect();
    at.sort_by(|a, b| parts[*b].photos.len().cmp(&parts[*a].photos.len()).then(a.cmp(b)));
    // in doubt: two that are worth asking about, as one of them at least is somebody the user has several photos of
    let mut questions = Vec::new();
    for (i, a) in at.iter().enumerate() {
        if !go() {
            return None;
        }
        for (j, b) in at.iter().enumerate().skip(i + 1) {
            let (a, b) = (&parts[*a], &parts[*b]);
            if a.photos.len() < 3 || b.photos.len() < 2 && b.who.is_none() {
                continue;
            }
            let like = a.like(b);
            if like >= limits.maybe && a.may(b, apart) {
                questions.push(Question { one: i, two: j, like });
            }
        }
    }
    questions.sort_by(|a, b| b.like.total_cmp(&a.like));
    questions.truncate(MOST);
    let groups = at.into_iter().map(|k| {
        let mut faces = std::mem::take(&mut parts[k].faces);
        faces.sort_by(|a, b| ones[*b].clear.total_cmp(&ones[*a].clear).then(a.cmp(b)));
        Group { who: parts[k].who, faces }
    }).collect();
    Some(Groups { groups, questions })
}

/// Within one event somebody turned away is known by the clothes, where nobody else there wears the like
fn dressed(ones: &[One], parts: &mut [Part], left: &[usize], limits: Limits, apart: &BTreeSet<(usize, usize)>) {
    let mut there: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for (k, p) in parts.iter().enumerate() {
        for i in p.faces.iter().filter(|i| !ones[**i].clothes.is_empty()) {
            there.entry(ones[*i].event).or_default().push((*i, k));
        }
    }
    for &i in left.iter().filter(|i| !ones[**i].clothes.is_empty()) {
        let mut by: BTreeMap<usize, f32> = BTreeMap::new();
        for (j, k) in there.get(&ones[i].event).into_iter().flatten() {
            let like = dot(&ones[i].clothes, &ones[*j].clothes);
            by.entry(*k).and_modify(|l| *l = l.max(like)).or_insert(like);
        }
        let mut best: Vec<(f32, usize)> = by.into_iter().map(|(k, l)| (l, k)).collect();
        best.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (Some(&(like, k)), next) = (best.first(), best.get(1)) else { continue };
        let mut one = Part::default();
        one.take(i, &ones[i], true);
        // a face that looks like somebody else is not that person, whatever it wears
        let face = parts[k].like(&one);
        if like >= DRESSED && next.is_none_or(|n| n.0 < DRESSED - 0.07) && face >= limits.maybe / 3.0 && parts[k].may(&one, apart) {
            parts[k].take(i, &ones[i], false);
        }
    }
}
