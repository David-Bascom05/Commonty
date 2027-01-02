//! A selection as it is made, step by step, and as the edit keeps it.
use crate::{wire, Ask, Found, Mask, Picture, Reading, Why};
use commonty_photos_core::recipe::Point;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How { New, Add, Take }

/// What was done, for showing it and changing it later.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Ask { ask: Ask, how: How },
    Invert,
    /// by a fraction of the photo's width; smaller if below 0
    Grow(f32),
    Soften(f32),
}

const MOST_STEPS: usize = 500;

/// What the edit keeps. The mask goes with it, so every device shows the same
/// whatever model it has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    /// this form's version
    pub v: u32,
    photo: String,
    mask: Mask,
    steps: Vec<Step>,
}

impl Selection {
    /// Its mask, for the photo it was made on and no other.
    pub fn mask(&self, photo: &str) -> Result<&Mask, Why> { if self.photo == photo { Ok(&self.mask) } else { Err(Why::OtherPhoto) } }
    pub fn steps(&self) -> &[Step] { &self.steps }

    /// One from a program or a file is checked before it is used.
    pub fn check(&self) -> Result<(), Why> {
        if self.v != 1 || self.photo.is_empty() || self.steps.len() > MOST_STEPS { return Err(Why::Bad("selection")); }
        self.steps.iter().try_for_each(|s| match s {
            Step::Ask { ask, .. } => ask.check(),
            Step::Grow(by) if by.abs() <= 1.0 => Ok(()),
            Step::Soften(by) if (0.0..=1.0).contains(by) => Ok(()),
            Step::Invert => Ok(()),
            _ => Err(Why::Bad("selection")),
        })
    }
}

/// How far a second tap may be from the first and mean the same place.
const NEAR: f32 = 0.02;
/// How sure a finder is of what it need not share with a line there.
const SURE: f32 = 0.85;
/// How far an edge is looked for, of the photo's width.
const EDGE: f32 = 0.006;

/// A selection being made. Nothing of the photo changes by it.
pub struct Selecting {
    photo: String,
    picture: Picture,
    // the mask and the steps after each step, the last one shown
    past: Vec<(Mask, Vec<Step>)>,
    // the last tap: where, which of what was found there is shown, and the
    // mask before it
    tapped: Option<(Point, usize, Mask)>,
    // the taps since the one that began it, each in the thing or not; empty
    // once anything but a tap was done
    places: Vec<(Point, bool)>,
    // each thing that words, a ready one or a box found, so that a tap takes
    // just that one off, or puts it back
    things: Vec<Mask>,
}

impl Selecting {
    /// `picture`: the same that the finder read.
    pub fn new(photo: &str, picture: Picture) -> Result<Selecting, Why> {
        let mask = Mask::none(picture.w, picture.h)?;
        Ok(Selecting { photo: photo.into(), picture, past: vec![(mask, vec![])], tapped: None, places: vec![], things: vec![] })
    }

    /// Goes on with one that was kept.
    pub fn again(kept: &Selection, photo: &str, picture: Picture) -> Result<Selecting, Why> {
        kept.check()?;
        let mask = kept.mask(photo)?.clone();
        if mask.size() != (picture.w, picture.h) { return Err(Why::Bad("mask's size")); }
        Ok(Selecting { photo: photo.into(), picture, past: vec![(mask, kept.steps.clone())], tapped: None, places: vec![], things: vec![] })
    }

    fn now(&self) -> &(Mask, Vec<Step>) { &self.past[self.past.len() - 1] }
    pub fn mask(&self) -> &Mask { &self.now().0 }

    fn push(&mut self, mask: Mask, step: Step) -> Result<(), Why> {
        let mut steps = self.now().1.clone();
        if steps.len() >= MOST_STEPS { return Err(Why::Bad("selection")); }
        steps.push(step);
        self.past.push((mask, steps));
        Ok(())
    }

    /// Selects what is asked for; how many things that was, and for a tap how
    /// many it goes through: the whole and its parts. None found leaves all
    /// as it was. A tap where the last one was takes the thing's next
    /// part, and after the last part the whole again. A tap that adds or
    /// takes away first puts right what the taps before it found.
    pub fn ask(&mut self, reading: &dyn Reading, ask: Ask, how: How) -> Result<usize, Why> {
        ask.check()?;
        let (w, h) = self.mask().size();
        let by_hand = match &ask {
            Ask::Outline(line) => Some(soft(Mask::outline(w, h, line)?, &self.picture)?),
            Ask::Brush { line, size } => Some(Mask::stroke(w, h, line, *size)?),
            _ => None,
        };
        let again = |p: &Point, q: &Point| (p.x - q.x).hypot(p.y - q.y) <= NEAR;
        if let (Ask::Point(p), true) = (&ask, how != How::New && !self.places.is_empty()) {
            if self.tapped.as_ref().is_none_or(|(q, ..)| !again(p, q)) {
                let mut places = self.places.clone();
                places.push((*p, how == How::Add));
                if let Some(m) = reading.mend(self.mask(), &places)?.filter(|m| mends(self.mask(), m, *p, how)) {
                    let m = soft(m, &self.picture)?;
                    self.push(m, Step::Ask { ask, how })?;
                    (self.tapped, self.places) = (None, places);
                    return Ok(1);
                }
            }
        }
        if let (Ask::Point(p), true) = (&ask, how != How::New) {
            if let Some(mask) = self.one(p, how)? {
                (self.tapped, self.places) = (None, vec![]);
                self.push(mask, Step::Ask { ask, how })?;
                return Ok(1);
            }
        }
        let places = match &ask { Ask::Point(p) if how == How::New => vec![(*p, true)], _ => vec![] };
        let mut tapped = None;
        let (found, n) = if let Some(m) = by_hand { (m, 1) } else {
            let mut all = reading.find(&ask)?;
            let mut thin = None;
            if let Ask::Point(p) = &ask {
                // what a model is sure of comes before a line on it, and the line before a guess
                if let Some(mask) = wire(&self.picture, *p)? {
                    let at = usize::from(all.first().is_some_and(|f| f.sure >= SURE));
                    all.insert(at, Found { name: String::new(), sure: 1.0, mask });
                    thin = Some(at);
                }
            }
            if all.is_empty() { return Ok(0); }
            let n = all.len();
            let mut m = Mask::none(w, h)?;
            if let Ask::Point(p) = &ask {
                // the next part takes the last one's place
                let (which, before) = match &self.tapped {
                    Some((q, k, before)) if again(p, q) => ((k + 1) % n, before.clone()),
                    _ => (0, self.mask().clone()),
                };
                tapped = Some((*p, which, before));
                m.add(&all[which].mask)?;
            } else {
                if how == How::New { self.things.clear(); }
                for f in all { m.add(&f.mask)?; if how != How::Take { self.things.push(soft(f.mask, &self.picture)?); } }
            }
            // (a line's edge is its own already)
            (if thin.is_some() && tapped.as_ref().map(|t| t.1) == thin { m } else { soft(m, &self.picture)? }, n)
        };
        let mut mask = match &tapped { Some((_, _, before)) => before.clone(), None => self.mask().clone() };
        match how {
            How::New => mask = found,
            How::Add => mask.add(&found)?,
            How::Take => mask.take(&found)?,
        }
        self.push(mask, Step::Ask { ask, how })?;
        // the taps tell of the thing shown first, no longer of one of its parts
        self.places = if tapped.as_ref().is_some_and(|(_, k, _)| *k == 0) { places } else { vec![] };
        self.tapped = tapped;
        Ok(n)
    }

    // the thing found before that is at `p`, off or on again; None where there
    // is none, or nothing would change
    fn one(&self, p: &Point, how: How) -> Result<Option<Mask>, Why> {
        let on = |m: &Mask| m.at(p.x, p.y) >= 0.5;
        if on(self.mask()) != (how == How::Take) { return Ok(None); }
        let much = |m: &Mask| m.cover().iter().map(|&v| u64::from(v)).sum::<u64>();
        // the smallest: one may stand in front of another
        let Some(i) = (0..self.things.len()).filter(|&i| on(&self.things[i])).min_by_key(|&i| much(&self.things[i])) else { return Ok(None) };
        let mut mask = self.mask().clone();
        if how == How::Add { mask.add(&self.things[i])?; } else { mask.take(&self.things[i])?; }
        Ok(Some(mask))
    }

    pub fn invert(&mut self) -> Result<(), Why> { self.change(Step::Invert) }
    pub fn grow(&mut self, by: f32) -> Result<(), Why> { self.change(Step::Grow(by)) }
    pub fn soften(&mut self, by: f32) -> Result<(), Why> { self.change(Step::Soften(by)) }

    fn change(&mut self, step: Step) -> Result<(), Why> {
        let mut m = self.mask().clone();
        match step {
            Step::Invert => m.invert(),
            Step::Grow(by) if by.abs() <= 1.0 => m.grow(by),
            Step::Soften(by) if (0.0..=1.0).contains(&by) => m.soften(by),
            _ => return Err(Why::Bad("selection")),
        }
        (self.tapped, self.places) = (None, vec![]);
        self.push(m, step)
    }

    /// One step back; false when there is none.
    pub fn undo(&mut self) -> bool {
        (self.tapped, self.places) = (None, vec![]);
        self.past.len() > 1 && self.past.pop().is_some()
    }

    /// As the edit keeps it.
    pub fn done(&self) -> Selection {
        let (mask, steps) = self.now().clone();
        Selection { v: 1, photo: self.photo.clone(), mask, steps }
    }
}

// whether `to` is `now` put right at `p`, and not another thing: it has what was
// asked there, and lost (or won) little else
fn mends(now: &Mask, to: &Mask, p: Point, how: How) -> bool {
    if to.size() != now.size() { return false; }
    let whole = |m: &Mask| m.cover().iter().map(|&v| u64::from(v)).sum::<u64>();
    let both: u64 = now.cover().iter().zip(to.cover()).map(|(&a, &b)| u64::from(a.min(b))).sum();
    let kept = |of: u64| both as f32 >= KEPT * of as f32;
    match how {
        How::Add => to.at(p.x, p.y) >= 0.5 && kept(whole(now)),
        How::Take => to.at(p.x, p.y) < 0.5 && both > 0 && kept(whole(to)),
        How::New => false,
    }
}
/// How much of what is right already a further tap must leave as it is.
const KEPT: f32 = 0.9;

fn soft(m: Mask, picture: &Picture) -> Result<Mask, Why> { crate::soften_to(&m, picture, EDGE) }
