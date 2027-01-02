//! Everything that can be done to a collage that moves its photos: made,
//! shuffled, given another template or shape, photos added and taken away.
//! The window, a program and the CLI all come through here.
use crate::arrange::{fill, line_up, Dice, Want};
use crate::cells::cells;
use crate::model::{Area, Collage, Node, Page, Part, Tile};
use crate::template::{template, Facts};
use crate::{sizes, Seen, Size, Template};
use commonty_photos_core::recipe::{Recipe, Rect};
use commonty_photos_pieces::{colour, Place};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Photos on one page, and pages of a collage, at most
pub const MOST_TILES: usize = 200;
pub const MOST_PAGES: usize = 100;

/// A photo on its way into a collage.
#[derive(Clone, Debug, Default)]
pub struct Fresh {
    /// its entry, in hex
    pub photo: String,
    pub edit: Option<Recipe>,
    /// its size as edited
    pub w: u32,
    pub h: u32,
    pub taken: i64,
    pub favourite: bool,
    pub seen: Seen,
    pub faces: Vec<Rect>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Change {
    /// another arrangement of a page; what the person placed stays
    Shuffle { page: String },
    /// another template, or none for a plain grid
    Template { page: String, template: Option<String> },
    /// loose, or back to its lines
    Free { page: String, on: bool },
    /// another shape, and everything arranged anew for it
    Size { size: Size },
    /// the photos given beside it, onto a page
    Add { page: String },
    Remove { page: String, tile: String },
    /// two photos of a page change places, and both stay there
    Swap { page: String, a: String, b: String },
    /// a page more, after another or last, with the photos given beside it
    Page { #[serde(default)] after: Option<String> },
    RemovePage { page: String },
}

impl Collage {
    /// Each photo has one place again, and each place a photo that is there.
    pub fn mend(&mut self) -> Result<(), String> {
        self.size.check()?;
        let aspect = self.size.aspect();
        for p in &mut self.pages { mend(p, aspect); }
        self.check()
    }

    /// A collage of these photos, arranged: a good one to begin with.
    pub fn new(title: &str, size: Size, with: Option<&str>, photos: &[Fresh], now: i64) -> Result<Collage, String> {
        size.check()?;
        let mut c = Collage { title: title.trim().into(), size, pages: Vec::new(), made: now, changed: now, other: Default::default() };
        c.pages.push(Page { id: "p1".into(), seed: 1, gap: 0.012, edge: 0.012, ..Page::default() });
        let facts = c.facts(photos, now);
        let aspect = c.size.aspect();
        let page = &mut c.pages[0];
        take(page, photos)?;
        dress(page, with, aspect, &facts)?;
        arrange(page, aspect);
        c.grow();
        c.check()?;
        Ok(c)
    }

    // a strip for a chat is as long as its photos are
    fn grow(&mut self) {
        let Some(strip) = sizes().iter().find(|s| s.id == "strip") else { return };
        let ([p], true) = (&mut self.pages[..], self.size.w == strip.size.w && self.size.unit == strip.size.unit) else { return };
        if p.way() != "strip" || p.hand || p.free || p.tiles.is_empty() { return; }
        let high: f32 = p.tiles.iter().map(|t| 1.0 / t.aspect().clamp(0.4, 4.0)).sum::<f32>() + (p.tiles.len() - 1) as f32 * p.gap;
        self.size.h = (self.size.w * high.clamp(0.4, 18.0)).round();
        let aspect = self.size.aspect();
        arrange(p, aspect);
    }

    fn facts(&self, photos: &[Fresh], now: i64) -> Facts {
        let of = |f: fn(i64, i64) -> i64| photos.iter().map(|p| p.taken).reduce(f).unwrap_or(now);
        Facts { title: self.title.clone(), from: of(i64::min), to: of(i64::max), now }
    }

    fn page(&mut self, id: &str) -> Result<&mut Page, String> { self.pages.iter_mut().find(|p| p.id == id).ok_or_else(|| "no such page".into()) }

    /// One change, all of it or none. `photos` are those it adds, and `dates`
    /// is from when to when all its photos were taken, for a template's words.
    pub fn change(&mut self, what: &Change, photos: &[Fresh], dates: Option<(i64, i64)>, now: i64) -> Result<(), String> {
        let mut c = self.clone();
        let mut facts = c.facts(photos, now);
        if let Some((from, to)) = dates { (facts.from, facts.to) = (from, to); }
        let aspect = c.size.aspect();
        match what {
            Change::Shuffle { page } => {
                let p = c.page(page)?;
                p.seed = p.seed.wrapping_add(1) % (1 << 50);
                if p.free { scatter(p, aspect); } else { arrange(p, aspect); }
            }
            Change::Template { page, template } => {
                let p = c.page(page)?;
                let free = std::mem::replace(&mut p.free, false);
                if p.template != *template || !free { dress(p, template.as_deref(), aspect, &facts)?; }
                mend(p, aspect);
            }
            Change::Free { page, on } => {
                let p = c.page(page)?;
                if *on && !p.free { loosen(p, aspect); } else if !on { p.free = false; mend(p, aspect); }
            }
            Change::Size { size } => {
                size.check()?;
                let (was, to) = (aspect, size.aspect());
                c.size = size.clone();
                for p in &mut c.pages {
                    if let Some(t) = p.template.clone().filter(|t| template(t).is_some()) { dress(p, Some(&t), to, &facts)?; }
                    // the lines of the other ways were for the old shape
                    p.was.clear();
                    p.hand = false;
                    let free = std::mem::replace(&mut p.free, false);
                    // what was placed by hand was placed in the old shape
                    let placed: Vec<bool> = p.tiles.iter_mut().map(|t| std::mem::take(&mut t.placed)).collect();
                    arrange(p, to);
                    for (t, was) in p.tiles.iter_mut().zip(placed) { t.placed = was; }
                    p.free = free;
                    // loose photos keep their share of the page
                    let by = (room(to) / room(was)).sqrt();
                    for a in p.tiles.iter_mut().filter_map(|t| t.at.as_mut()) { a.w *= by; a.h *= by; }
                }
            }
            Change::Add { page } => {
                let p = c.page(page)?;
                take(p, photos)?;
                mend(p, aspect);
                if p.free { loosen(p, aspect); }
            }
            Change::Remove { page, tile } => {
                let p = c.page(page)?;
                if p.tile(tile).is_none() { return Err("no such photo on the page".into()); }
                p.tiles.retain(|t| t.id != *tile);
                mend(p, aspect);
            }
            Change::Swap { page, a, b } => {
                let p = c.page(page)?;
                let (Some(x), Some(y)) = (p.tile(a).cloned(), p.tile(b).cloned()) else { return Err("no such photo on the page".into()) };
                if a != b {
                    for t in p.areas.iter_mut().filter_map(|t| t.tree.as_mut()) { t.rename(a, "-"); t.rename(b, a); t.rename("-", b); }
                    for t in &mut p.tiles {
                        let other = if t.id == *a { &y } else if t.id == *b { &x } else { continue };
                        (t.at, t.z, t.view, t.placed) = (other.at, other.z, None, true);
                    }
                }
            }
            Change::Page { after } => {
                let id = (1..).map(|i| format!("p{now}-{i}")).find(|n| c.pages.iter().all(|p| p.id != *n)).unwrap_or_default();
                let at = match after { Some(a) => c.pages.iter().position(|p| p.id == *a).ok_or("no such page")?, None => c.pages.len().saturating_sub(1) };
                // it goes with the page before it
                let mut p = c.pages.get(at).cloned().unwrap_or_default();
                (p.id, p.tiles, p.pieces, p.was, p.hand, p.free, p.template, p.seed) = (id, Vec::new(), Vec::new(), Default::default(), false, false, None, 1);
                p.areas = plain();
                take(&mut p, photos)?;
                arrange(&mut p, aspect);
                c.pages.insert((at + 1).min(c.pages.len()), p);
            }
            Change::RemovePage { page } => {
                if c.pages.len() < 2 { return Err("a collage has one page at least".into()); }
                c.page(page)?;
                c.pages.retain(|p| p.id != *page);
            }
        }
        if matches!(what, Change::Template { .. } | Change::Add { .. } | Change::Remove { .. }) { c.grow(); }
        c.changed = now;
        c.check()?;
        *self = c;
        Ok(())
    }
}

// a page's room in squares of its shorter side
fn room(aspect: f32) -> f32 { aspect.max(1.0 / aspect) }

fn plain() -> Vec<Area> { vec![Area { at: Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, turn: 0.0, askew: 0.0, tree: None, most: 0, form: None, gap: None, round: None, frame: None }] }

// the photos' tiles onto a page, without a place yet
fn take(p: &mut Page, photos: &[Fresh]) -> Result<(), String> {
    if p.tiles.len() + photos.len() > MOST_TILES { return Err(format!("a page holds {MOST_TILES} photos at most")); }
    for f in photos {
        // named by the photo, so that what two people add at once are two
        let name = f.photo.get(..12).unwrap_or(&f.photo);
        let id = (1..).map(|n| if n == 1 { format!("t{name}") } else { format!("t{name}-{n}") }).find(|id| p.tile(id).is_none()).unwrap_or_default();
        p.tiles.push(Tile { id, photo: f.photo.clone(), edit: f.edit.clone(), w: f.w, h: f.h, focus: f.seen.focus, faces: f.faces.clone(),
            score: f.seen.score * if f.favourite { 1.5 } else { 1.0 } * if f.faces.is_empty() { 1.0 } else { 1.15 }, color: Some(f.seen.color.clone()),
            view: None, placed: false, at: None, z: 0.0, locked: false, frame: None, kept: None, other: Default::default() });
    }
    Ok(())
}

// a page made ready for a template, or for a plain grid: its places, its
// ground, words and stickers. What the person put there stays; what the last
// template put there and nobody changed goes with it.
fn dress(p: &mut Page, with: Option<&str>, aspect: f32, facts: &Facts) -> Result<(), String> {
    let new: Option<&Template> = with.map(|n| template(n).ok_or_else(|| format!("no template is named {}", n.chars().take(40).collect::<String>()))).transpose()?;
    let left = p.way().to_string();
    let same = p.template.as_deref() == with;
    if !p.areas.is_empty() && !same { p.was.insert(left.clone(), std::mem::take(&mut p.areas)); }
    let dressed = p.template.is_some();
    p.template = with.map(str::to_string);
    p.pieces.retain(|x| x.by.is_none());
    match new.map(|t| t.shape(aspect)) {
        Some(s) => {
            (p.gap, p.edge, p.round, p.border, p.ground) = (s.gap, s.edge, s.round, s.border.clone(), s.ground.clone());
            p.areas = s.areas.clone();
            let top = p.pieces.iter().map(|x| x.z).fold(0.0, f32::max);
            let mut n = 0;
            for x in &s.pieces {
                let mut x = facts.say(x.clone(), with.unwrap_or_default());
                x.id = loop { n += 1; let id = format!("m{n}-{}", with.unwrap_or_default()); if p.pieces.iter().all(|o| o.id != id) { break id; } };
                x.z += top + n as f32;
                p.pieces.push(x);
            }
        }
        None => {
            // a page that never had a template keeps what the person set
            if dressed { let d = Page::default(); (p.gap, p.edge, p.round, p.border, p.ground) = (0.012, 0.012, 0.0, None, d.ground); }
            p.areas = plain();
        }
    }
    p.hand = false;
    if same { return Ok(()); }
    // as it was when it was left, if it still is the same division
    if let Some(was) = p.was.remove(with.unwrap_or("")) {
        if was.len() == p.areas.len() && was.iter().zip(&p.areas).all(|(a, b)| a.at == b.at) { p.areas = was; p.hand = true; }
    }
    Ok(())
}

fn want(t: &Tile) -> Want {
    let f = crate::cells::faces(t).map_or((0.0, 0.0), |f| (f.2 - f.0, f.3 - f.1));
    let c = t.color.as_deref().and_then(colour).unwrap_or([128; 4]);
    Want { id: t.id.clone(), aspect: t.aspect().clamp(0.05, 20.0), score: t.score.clamp(0.3, 4.0), color: [c[0], c[1], c[2]].map(|v| f32::from(v) / 255.0), faces: f }
}

// an area's photos divided, in its own room
fn divided(a: &Area, page: &Page, aspect: f32, of: &[Want], seed: u64) -> Option<Node> {
    let (pw, ph) = (aspect.max(1.0), (1.0 / aspect).max(1.0));
    let (w, h) = (a.at.w * pw, a.at.h * ph);
    let (w, h) = (if a.at.w >= 0.999 { w - 2.0 * page.edge } else { w }, if a.at.h >= 0.999 { h - 2.0 * page.edge } else { h });
    a.form.as_deref().and_then(|form| line_up(of, form, w, h)).or_else(|| fill(of, w, h, a.gap.unwrap_or(page.gap), seed))
}

/// Every photo of a page given its place anew, but those the person placed.
pub(crate) fn arrange(p: &mut Page, aspect: f32) {
    if p.areas.is_empty() { p.areas = plain(); }
    let placed: BTreeSet<String> = p.tiles.iter().filter(|t| t.placed).map(|t| t.id.clone()).collect();
    let there: BTreeSet<String> = p.areas.iter().filter_map(|a| a.tree.as_ref()).flat_map(Node::tiles).map(str::to_string).collect();
    if placed.iter().any(|t| there.contains(t)) { mend(p, aspect); return around(p, aspect, &placed); }
    let mut dice = Dice::new(p.seed);
    let wants: Vec<Want> = p.tiles.iter().map(want).collect();
    let shares = share_out(p, aspect, &wants, &mut dice);
    for (i, of) in shares.into_iter().enumerate() {
        let of: Vec<Want> = of.into_iter().map(|j| wants[j].clone()).collect();
        p.areas[i].tree = divided(&p.areas[i], p, aspect, &of, dice.next());
    }
    p.hand = false;
}

// which photos go to which area: as many as each has room for, each where
// its shape fits and the better where it is larger
fn share_out(p: &Page, aspect: f32, wants: &[Want], dice: &mut Dice) -> Vec<Vec<usize>> {
    let (n, k) = (wants.len(), p.areas.len());
    let mut out = vec![Vec::new(); k];
    if k == 1 { out[0] = (0..n).collect(); return out; }
    let size: Vec<f32> = p.areas.iter().map(|a| a.at.w * a.at.h).collect();
    // one each while they last, then to the one with the most room for each
    let mut take = vec![0usize; k];
    for i in 0..n {
        let open = |i: &usize| p.areas[*i].most == 0 || take[*i] < p.areas[*i].most as usize;
        let roomy = |i: usize| if take[i] == 0 { f32::MAX } else { size[i] / (take[i] + 1) as f32 };
        let best = if i < k { Some(i) } else { (0..k).filter(open).max_by(|a, b| roomy(*a).total_cmp(&roomy(*b))) };
        // full everywhere: they share all the same
        let best = best.or_else(|| (0..k).max_by(|a, b| roomy(*a).total_cmp(&roomy(*b)))).unwrap_or(0);
        take[best] += 1;
    }
    let ordered = p.areas.iter().any(|a| a.form.is_some());
    let mut order: Vec<usize> = (0..n).collect();
    if !ordered { dice.mix(&mut order); }
    let mut at = Vec::with_capacity(n);
    for (i, t) in take.iter().enumerate() { at.extend(std::iter::repeat_n(i, *t)); }
    if !ordered && n <= MOST_TILES {
        let usual = size.iter().sum::<f32>() / n.max(1) as f32;
        let cost = |w: usize, a: usize| {
            let (w, area, each) = (&wants[w], &p.areas[a], size[a] / take[a].max(1) as f32);
            let shape = area.at.w * aspect / area.at.h;
            let fit = if take[a] == 1 { let r = (shape / w.aspect).ln().abs(); let keep = (-r).exp(); let cut = (w.faces.0 - if shape < w.aspect { keep } else { 1.0 }).max(0.0) + (w.faces.1 - if shape > w.aspect { keep } else { 1.0 }).max(0.0); 4.0 * (1.0 - keep) + 30.0 * cut } else { 0.0 };
            fit + 0.5 * (each / usual / w.score).ln().powi(2)
        };
        for _ in 0..(60 * n).min(6000) {
            let (i, j) = (dice.below(n), dice.below(n));
            if at[i] != at[j] && cost(order[i], at[j]) + cost(order[j], at[i]) < cost(order[i], at[i]) + cost(order[j], at[j]) { order.swap(i, j); }
        }
    }
    for (i, a) in at.iter().enumerate() { out[*a].push(order[i]); }
    out
}

// arranged round the photos that stay: each part of the page without one of
// them is divided anew, with as many photos as it had
fn around(p: &mut Page, aspect: f32, placed: &BTreeSet<String>) {
    let mut dice = Dice::new(p.seed);
    let mut rest: Vec<Want> = p.tiles.iter().filter(|t| !placed.contains(&t.id)).map(want).collect();
    dice.mix(&mut rest);
    let (pw, ph) = (aspect.max(1.0), (1.0 / aspect).max(1.0));
    fn go(n: &mut Node, b: (f32, f32, f32, f32), gap: f32, keep: &BTreeSet<String>, rest: &mut Vec<Want>, dice: &mut Dice) {
        let inside = n.tiles().len();
        if !n.tiles().iter().any(|t| keep.contains(*t)) {
            let of = rest.split_off(rest.len().saturating_sub(inside));
            if let Some(new) = fill(&of, b.2 - gap, b.3 - gap, gap, dice.next()) { *n = new; }
            return;
        }
        if let Node::Split { across, parts } = n {
            let all: f32 = parts.iter().map(|p| p.share).sum();
            // those beside each other with nothing placed in them are one part
            let mut i = 0;
            while i < parts.len() {
                let mut j = i;
                while j < parts.len() && !parts[j].node.tiles().iter().any(|t| keep.contains(*t)) { j += 1; }
                if j > i + 1 {
                    let run: Vec<Part> = parts.splice(i..j, []).collect();
                    let share = run.iter().map(|p| p.share).sum();
                    parts.insert(i, Part { share, node: Node::Split { across: *across, parts: run } });
                }
                i += 1;
            }
            for p in parts {
                let s = p.share / all;
                go(&mut p.node, if *across { (0.0, 0.0, b.2 * s, b.3) } else { (0.0, 0.0, b.2, b.3 * s) }, gap, keep, rest, dice);
            }
        }
    }
    let (edge, usual) = (p.edge, p.gap);
    for a in &mut p.areas {
        let gap = a.gap.unwrap_or(usual);
        let (w, h) = (a.at.w * pw - if a.at.w >= 0.999 { 2.0 * edge } else { 0.0 }, a.at.h * ph - if a.at.h >= 0.999 { 2.0 * edge } else { 0.0 });
        if let Some(t) = &mut a.tree { go(t, (0.0, 0.0, w + gap, h + gap), gap, placed, &mut rest, &mut dice); tidy(t); }
    }
}

// a division within one of its own direction is one with it
fn tidy(n: &mut Node) {
    let Node::Split { across, parts } = n else { return };
    for p in parts.iter_mut() { tidy(&mut p.node); }
    let mut flat = Vec::new();
    for p in std::mem::take(parts) {
        match p.node {
            Node::Split { across: a, parts: inner } if a == *across => { let all: f32 = inner.iter().map(|p| p.share).sum(); flat.extend(inner.into_iter().map(|q| Part { share: q.share / all * p.share, node: q.node })); }
            node => flat.push(Part { share: p.share, node }),
        }
    }
    *parts = flat;
}

/// Each photo has one place, and each place a photo that is there: what came
/// gets one, what went gives its up. A page nobody touched is arranged anew.
pub(crate) fn mend(p: &mut Page, aspect: f32) {
    if p.areas.is_empty() { p.areas = plain(); }
    let have: BTreeSet<String> = p.tiles.iter().map(|t| t.id.clone()).collect();
    let mut seen = BTreeSet::new();
    let mut changed = false;
    for a in &mut p.areas {
        let Some(t) = a.tree.take() else { continue };
        let gone: Vec<String> = t.tiles().into_iter().filter(|t| !have.contains(*t) || !seen.insert(t.to_string())).map(str::to_string).collect();
        changed |= !gone.is_empty();
        a.tree = gone.iter().try_fold(t, |t, id| t.without(id));
        if let Some(t) = &mut a.tree { tidy(t); }
    }
    let new: Vec<String> = have.difference(&seen).cloned().collect();
    if new.is_empty() && !changed { return; }
    if !p.hand && !p.tiles.iter().any(|t| t.placed && seen.contains(&t.id)) {
        // arranged as a whole: nothing is there that has to stay
        for a in &mut p.areas { a.tree = None; }
        arrange(p, aspect);
        return;
    }
    for id in new {
        // an empty place first, else the largest is halved
        if let Some(a) = p.areas.iter_mut().find(|a| a.tree.is_none()) { a.tree = Some(Node::Tile(id)); continue; }
        let free: BTreeSet<&str> = p.tiles.iter().filter(|t| !t.placed).map(|t| t.id.as_str()).collect();
        let was = std::mem::replace(&mut p.free, false);
        let all = cells(p, aspect);
        p.free = was;
        let Some(big) = all.iter().max_by(|a, b| (free.contains(a.tile.as_str()), a.w * a.h).partial_cmp(&(free.contains(b.tile.as_str()), b.w * b.h)).unwrap_or(std::cmp::Ordering::Equal)) else { continue };
        let (of, across) = (big.tile.clone(), big.w > big.h);
        fn halve(n: &mut Node, of: &str, id: &str, across: bool) {
            match n {
                Node::Tile(t) => if t == of { *n = Node::Split { across, parts: vec![Part { share: 1.0, node: Node::Tile(of.into()) }, Part { share: 1.0, node: Node::Tile(id.into()) }] }; },
                Node::Split { parts, .. } => for p in parts { halve(&mut p.node, of, id, across); },
            }
        }
        for t in p.areas.iter_mut().filter_map(|a| a.tree.as_mut()) { halve(t, &of, &id, across); tidy(t); }
    }
}

// loose, each where it was; one that lay loose before is there again
fn loosen(p: &mut Page, aspect: f32) {
    p.free = false;
    mend(p, aspect);
    let (pw, ph) = (aspect.max(1.0), (1.0 / aspect).max(1.0));
    let top = p.tiles.iter().map(|t| t.z).chain(p.pieces.iter().map(|x| x.z)).fold(0.0, f32::max);
    for (i, c) in cells(p, aspect).into_iter().enumerate() {
        if let Some(t) = p.tile_mut(&c.tile).filter(|t| t.at.is_none()) {
            t.at = Some(Place { x: (c.x + c.w / 2.0) / pw, y: (c.y + c.h / 2.0) / ph, w: c.w, h: c.h, turn: c.turn });
            t.z = top + 1.0 + i as f32;
        }
    }
    // words and stickers stay over the photos
    if top == 0.0 || p.pieces.iter().any(|x| x.z <= top) { let n = p.tiles.len() as f32; for x in &mut p.pieces { x.z += top + n + 1.0; } }
    p.free = true;
}

// loose photos thrown down anew, a little turned, each whole
fn scatter(p: &mut Page, aspect: f32) {
    let keep: Vec<(String, Option<Place>, f32)> = p.tiles.iter().filter(|t| t.placed || t.locked).map(|t| (t.id.clone(), t.at, t.z)).collect();
    p.free = false;
    for a in &mut p.areas { a.tree = None; }
    let placed: Vec<bool> = p.tiles.iter_mut().map(|t| { t.at = None; std::mem::take(&mut t.placed) }).collect();
    arrange(p, aspect);
    let all = cells(p, aspect);
    let (pw, ph) = (aspect.max(1.0), (1.0 / aspect).max(1.0));
    let mut dice = Dice::new(p.seed ^ 0xF4EE);
    let mut order: Vec<usize> = (0..all.len()).collect();
    dice.mix(&mut order);
    for (i, c) in all.iter().enumerate() {
        let Some(t) = p.tile_mut(&c.tile) else { continue };
        // the photo's own shape, as large as its place and a little more
        let a = t.aspect();
        let h = (c.w * c.h * 1.12 / a).sqrt();
        t.at = Some(Place { x: (c.x + c.w / 2.0) / pw, y: (c.y + c.h / 2.0) / ph, w: h * a, h, turn: (dice.unit() - 0.5) * 14.0 });
        t.z = 1.0 + order[i] as f32;
    }
    for (t, was) in p.tiles.iter_mut().zip(placed) { t.placed = was; }
    for (id, at, z) in keep { if let Some(t) = p.tile_mut(&id) { (t.at, t.z) = (at, z); } }
    let least = p.pieces.iter().map(|x| x.z).fold(f32::MAX, f32::min);
    let n = p.tiles.len() as f32 + 1.0;
    if least <= n { for x in &mut p.pieces { x.z += n - least + 1.0; } }
    p.free = true;
}

