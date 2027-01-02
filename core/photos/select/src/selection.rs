//! A selection as it is made, step by step, and as the edit keeps it.
use crate::{Ask, Mask, Picture, Reading, Why};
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
    tapped: Option<(commonty_photos_core::recipe::Point, usize, Mask)>,
}

impl Selecting {
    /// `picture`: the same that the finder read.
    pub fn new(photo: &str, picture: Picture) -> Result<Selecting, Why> {
        let mask = Mask::none(picture.w, picture.h)?;
        Ok(Selecting { photo: photo.into(), picture, past: vec![(mask, vec![])], tapped: None })
    }

    /// Goes on with one that was kept.
    pub fn again(kept: &Selection, photo: &str, picture: Picture) -> Result<Selecting, Why> {
        kept.check()?;
        let mask = kept.mask(photo)?.clone();
        if mask.size() != (picture.w, picture.h) { return Err(Why::Bad("mask's size")); }
        Ok(Selecting { photo: photo.into(), picture, past: vec![(mask, kept.steps.clone())], tapped: None })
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
    /// part, and after the last part the whole again.
    pub fn ask(&mut self, reading: &dyn Reading, ask: Ask, how: How) -> Result<usize, Why> {
        ask.check()?;
        let (w, h) = self.mask().size();
        let by_hand = match &ask {
            Ask::Outline(line) => Some(soft(Mask::outline(w, h, line)?, &self.picture)?),
            Ask::Brush { line, size } => Some(Mask::stroke(w, h, line, *size)?),
            _ => None,
        };
        let mut tapped = None;
        let (found, n) = if let Some(m) = by_hand { (m, 1) } else {
            let all = reading.find(&ask)?;
            if all.is_empty() { return Ok(0); }
            let n = all.len();
            let mut m = Mask::none(w, h)?;
            if let Ask::Point(p) = &ask {
                // the next part takes the last one's place
                let (which, before) = match &self.tapped {
                    Some((q, k, before)) if (p.x - q.x).hypot(p.y - q.y) <= NEAR => ((k + 1) % n, before.clone()),
                    _ => (0, self.mask().clone()),
                };
                tapped = Some((*p, which, before));
                m.add(&all[which].mask)?;
            } else {
                for f in &all { m.add(&f.mask)?; }
            }
            (soft(m, &self.picture)?, n)
        };
        let mut mask = match &tapped { Some((_, _, before)) => before.clone(), None => self.mask().clone() };
        match how {
            How::New => mask = found,
            How::Add => mask.add(&found)?,
            How::Take => mask.take(&found)?,
        }
        self.push(mask, Step::Ask { ask, how })?;
        self.tapped = tapped;
        Ok(n)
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
        self.tapped = None;
        self.push(m, step)
    }

    /// One step back; false when there is none.
    pub fn undo(&mut self) -> bool {
        self.tapped = None;
        self.past.len() > 1 && self.past.pop().is_some()
    }

    /// As the edit keeps it.
    pub fn done(&self) -> Selection {
        let (mask, steps) = self.now().clone();
        Selection { v: 1, photo: self.photo.clone(), mask, steps }
    }
}

fn soft(m: Mask, picture: &Picture) -> Result<Mask, Why> { crate::soften_to(&m, picture, EDGE) }
