//! The order the editor's tools are drawn in, once for the editor's preview
//! and the export alike (photos.md, Adjust: the spec). Every stage works on
//! the whole photo as it was taken and upright, in linear light (light.rs), so
//! neither the crop nor the size it is shown at changes what it does. Turning,
//! straightening and cropping come after them all, then the marks (edit.rs).
use crate::adjust::{self, Adjust, Kept, Set};
use crate::light::Picture;
use commonty_photos_core::looks::{Look, LOOK};
use commonty_photos_core::recipe::Recipe;
use commonty_photos_core::tools::Tool;
use image::RgbImage;
use std::sync::{Arc, Mutex};

pub struct Stage {
    /// the tools it draws (photos-core, `TOOLS`): it runs where one of them is
    /// set in a version this app knows
    pub tools: &'static [&'static str],
    /// it asks `see.recipe` how they are set, and draws the version each says
    pub draw: fn(&mut Picture, &See) -> Result<(), String>,
}

/// Every stage, in the order they run.
pub const STAGES: &[Stage] = &[
    // 1 what is taken out of the photo or mended in it: Remove, Portrait
    Stage { tools: &["sharper"], draw: crate::sharper::draw },
    Stage { tools: &["remove"], draw: crate::remove::draw },
    Stage { tools: &["portrait"], draw: crate::portrait::draw },
    Stage { tools: &["background"], draw: crate::background::draw },
    // 2 light and colour: Adjust
    Stage { tools: &["noise"], draw: |p, see| { adjust::detail::noise(p, see.amount("noise") / 100.0, see.scale); Ok(()) } },
    Stage { tools: adjust::TOOLS, draw: light_and_colour },
    Stage { tools: &["masks"], draw: crate::masks::draw },
    Stage { tools: &["sharpen"], draw: |p, see| { adjust::detail::sharpen(p, see.amount("sharpen") / 100.0, see.whole, see.scale); Ok(()) } },
    // 3 looks: Filters
    Stage { tools: &["look"], draw: look },
    // 4 what lies over it all: vignette, grain
    Stage { tools: &["vignette"], draw: crate::over::vignette },
    Stage { tools: &["grain"], draw: crate::over::grain },
    // (a Live Photo's film as it plays: nothing of the picture)
    Stage { tools: &["motion"], draw: |_, _| Ok(()) },
];

/// The tools that move pixels and change none: drawn after every stage, by
/// warp.rs alone.
pub const PLACED: &[&str] = &[commonty_photos_core::frame::TOOL];

/// What a stage may look at beside the picture it draws on.
pub struct See<'a> {
    pub recipe: &'a Recipe,
    /// the original's size. The picture may be smaller, never of another shape
    pub whole: (u32, u32),
    /// one of the picture's pixels in the original's: a width said in those
    /// (sharpening, grain) is divided by it
    pub scale: f32,
    /// the whole photo as it comes to this stage, `MEASURED` on its longer
    /// side: what is measured of the photo is measured on this, whatever size
    /// is drawn
    pub small: &'a Picture,
    /// the photo as it was taken, of the picture's size: what is found by its
    /// own light or colour stays found whatever the tools before made of it
    pub taken: &'a Picture,
    /// and that, `MEASURED` on its longer side
    pub taken_small: &'a Picture,
    // what was measured of this very `small` before
    kept: Option<&'a Kept>,
    pub(crate) masks: Option<&'a crate::masks::Memo>,
}
pub const MEASURED: u32 = 512;

impl See<'_> {
    /// How far a tool's slider is, 0 where it is not set.
    pub fn amount(&self, tool: &str) -> f32 { self.recipe.tool(tool).map_or(0.0, |t| t.amount()) }
}

// the photo a picture is drawn of, the same for every stage (`See`)
#[derive(Clone, Copy)]
struct On<'a> { whole: (u32, u32), taken: [&'a Picture; 2], masks: Option<&'a crate::masks::Memo> }

// one after another, what is measured on as well: a stage sees what those
// before it made. `kept` is what was measured of `small`; without it the small one
// is taken through the last stage too, and given back
fn through(stages: &[&Stage], p: &mut Picture, recipe: &Recipe, on: On, small: &Picture, kept: Option<&Kept>) -> Result<Picture, String> {
    let On { whole, taken, masks } = on;
    let scale = |p: &Picture| whole.0.max(whole.1) as f32 / p.width.max(p.height).max(1) as f32;
    let mut small = std::borrow::Cow::Borrowed(small);
    for (i, s) in stages.iter().enumerate() {
        (s.draw)(p, &See { recipe, whole, scale: scale(p), small: &small, taken: taken[0], taken_small: taken[1], kept: kept.filter(|_| i == 0), masks })?;
        if kept.is_none() || i + 1 < stages.len() {
            let mut next = small.as_ref().clone();
            (s.draw)(&mut next, &See { recipe, whole, scale: scale(&small), small: &small, taken: taken[1], taken_small: taken[1], kept: kept.filter(|_| i == 0), masks })?;
            small = std::borrow::Cow::Owned(next);
        }
    }
    Ok(small.into_owned())
}

/// Whether anything of an edit is drawn by a stage.
pub fn any(r: &Recipe) -> bool { STAGES.iter().any(|s| runs(s, r)) }
fn runs(s: &Stage, r: &Recipe) -> bool { s.tools.iter().any(|t| r.tool(t).is_some()) }

/// A photo ready to be drawn with one edit after another: the editor's, while
/// a slider is moved.
pub struct Photo {
    taken: Begun,
    whole: (u32, u32),
    // what each stage before Adjust made last, and of which tools: they are
    // slow, and while a slider moves those before its own make the same again
    before: Mutex<Vec<Before>>,
    // the memory the last one was drawn in, for the next: a slider asks for
    // one after another, and new memory takes longer than the sums
    spare: Mutex<Vec<[f32; 3]>>,
    masks: crate::masks::Memo,
}
type Before = (Vec<Option<Tool>>, Arc<Begun>);
// a picture, the small one of it that is measured on, and what was measured
struct Begun { p: Picture, small: Picture, around: Kept }
impl Begun { fn pair(&self) -> [&Picture; 2] { [&self.p, &self.small] } }
// the stages before this one are kept: those before light and colour
const KEPT: usize = 4;

impl Photo {
    /// A picture of it, upright, and the size of its original.
    pub fn of(img: &RgbImage, whole: (u32, u32)) -> Self { Self::taken(Picture::of(img), whole) }
    /// The same from linear light: a RAW developed, a file with more than
    /// eight bits or a colour profile of its own.
    pub fn taken(taken: Picture, whole: (u32, u32)) -> Self {
        // (a size nobody knew)
        let whole = if whole.0 == 0 || whole.1 == 0 { (taken.width, taken.height) } else { whole };
        Self { taken: Begun { small: taken.small(MEASURED), p: taken, around: Kept::default() }, whole, before: Mutex::default(), spare: Mutex::default(), masks: crate::masks::Memo::default() }
    }

    fn on<'a>(&'a self, masks: Option<&'a crate::masks::Memo>) -> On<'a> { On { whole: self.whole, taken: self.taken.pair(), masks } }

    // the photo as Adjust gets it: kept where a stage before it did something
    fn begun(&self, recipe: &Recipe) -> Result<Option<Arc<Begun>>, String> {
        let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let (mut last, mut n) = (None::<Arc<Begun>>, 0);
        for i in (0..KEPT).filter(|i| runs(&STAGES[*i], recipe)) {
            let set: Vec<Option<Tool>> = STAGES[..=i].iter().flat_map(|s| s.tools).map(|t| recipe.tool(t).cloned()).collect();
            if before.get(n).is_none_or(|(was, _)| *was != set) {
                // (and nothing made of what was there before)
                before.truncate(n);
                let b = last.as_deref().unwrap_or(&self.taken);
                let mut p = b.p.clone();
                let small = through(&[&STAGES[i]], &mut p, recipe, self.on(None), &b.small, None)?;
                before.push((set, Arc::new(Begun { p, small, around: Kept::default() })));
            }
            last = Some(before[n].1.clone());
            n += 1;
        }
        before.truncate(n);
        Ok(last)
    }

    /// Through every stage, and not yet cut to what a screen shows.
    pub fn light(&self, recipe: &Recipe) -> Result<Picture, String> {
        let begun = self.begun(recipe)?;
        let b = begun.as_deref().unwrap_or(&self.taken);
        let mut px = std::mem::take(&mut *self.spare.lock().unwrap_or_else(|e| e.into_inner()));
        px.clone_from(&b.p.px);
        let mut p = Picture { width: b.p.width, height: b.p.height, px };
        through(&STAGES[KEPT..].iter().filter(|s| runs(s, recipe)).collect::<Vec<_>>(), &mut p, recipe, self.on(Some(&self.masks)), &b.small, Some(&b.around))?;
        Ok(p)
    }
    /// The same as a screen shows it, not turned, not cropped, without marks:
    /// what the editor lays its own frame and marks on.
    pub fn draw(&self, recipe: &Recipe) -> Result<RgbImage, String> {
        // light and colour last, as while most sliders are dragged: straight to
        // the screen's picture, by the same sums
        if let [one] = STAGES[KEPT..].iter().filter(|s| runs(s, recipe)).collect::<Vec<_>>()[..] {
            if one.tools == adjust::TOOLS {
                let begun = self.begun(recipe)?;
                let b = begun.as_deref().unwrap_or(&self.taken);
                return Ok(Adjust::kept(&Set::recipe(recipe), &b.small, &b.around).shown(&b.p));
            }
        }
        let p = self.light(recipe)?;
        let img = p.shown();
        *self.spare.lock().unwrap_or_else(|e| e.into_inner()) = p.px;
        Ok(img)
    }
    /// `img`, drawn of it, with one mask of the edit laid over in red.
    pub fn masked(&self, img: &mut RgbImage, recipe: &Recipe, which: usize) -> Result<(), String> {
        let list = recipe.tool("masks").map_or(Ok(Vec::new()), commonty_photos_core::masks::masks)?;
        crate::masks::shown(img, &self.taken.p, list.get(which).ok_or("no such mask")?)
    }
    /// What Auto sets on this photo, `much` from 0 to 1.
    pub fn auto(&self, much: f32) -> [(&'static str, f32); 9] { adjust::auto::auto(&self.taken.small, much) }
}

// a look's own tools, at its strength, each by the stage it has here. None of
// them is a look
fn look(p: &mut Picture, see: &See) -> Result<(), String> {
    let Some(t) = see.recipe.tool(LOOK) else { return Ok(()) };
    let mut own = Recipe { tools: Look::of(t)?.at_strength(), markup: Vec::new(), ..see.recipe.clone() };
    // where the photo's places go stays the edit's: a vignette in it asks
    for n in PLACED { own.set(n, see.recipe.tool(n).cloned()); }
    let stages: Vec<_> = STAGES.iter().filter(|s| runs(s, &own) && !s.tools.contains(&LOOK)).collect();
    through(&stages, p, &own, On { whole: see.whole, taken: [see.taken, see.taken_small], masks: see.masks }, see.small, Some(&Kept::default())).map(|_| ())
}

// Adjust's, in one pass (adjust/mod.rs)
fn light_and_colour(p: &mut Picture, see: &See) -> Result<(), String> {
    see.kept.map_or_else(|| Adjust::new(&Set::recipe(see.recipe), see.small), |k| Adjust::kept(&Set::recipe(see.recipe), see.small, k)).draw(p);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::tools::{Tool, TOOLS};
    use image::Rgb;
    use serde_json::json;

    fn with(name: &str, v: u32, amount: f32) -> Recipe { let mut r = Recipe::default(); r.set(name, Some(Tool::new(v, json!({ "amount": amount })))); r }

    // a tool that can be saved is drawn, by one stage
    #[test]
    fn every_tool_has_its_stage() {
        for t in TOOLS { assert_eq!(STAGES.iter().filter(|s| s.tools.contains(&t.name)).count() + PLACED.iter().filter(|n| **n == t.name).count(), 1, "{}", t.name); }
        for n in STAGES.iter().flat_map(|s| s.tools).chain(PLACED) { assert!(TOOLS.iter().any(|t| t.name == *n), "{n}"); }
    }

    #[test]
    fn a_stop_is_twice_the_light_and_a_tool_of_a_later_version_is_not_drawn() {
        let img = RgbImage::from_fn(64, 8, |x, _| Rgb([x as u8 * 2, 60, 90]));
        let photo = Photo::of(&img, (64, 8));
        let (was, twice) = (photo.light(&Recipe::default()).unwrap(), photo.light(&with("exposure", 1, 1.0)).unwrap());
        for (a, b) in was.px.iter().zip(&twice.px) { for k in 0..3 { assert!((a[k] * 2.0 - b[k]).abs() < 1e-6); } }
        for r in [with("exposure", 2, 1.0), with("later", 1, 1.0)] {
            assert!(!any(&r));
            assert_eq!(photo.draw(&r).unwrap(), img);
            assert_eq!(r.newer().len(), 1);
        }
    }

    // a look is its tools at its strength, over the edit's own; and that edit,
    // saved as a look, is both
    #[test]
    fn a_look_is_its_tools_drawn_once_more() {
        let photo = Photo::of(&RgbImage::from_fn(64, 8, |x, _| Rgb([x as u8 * 2, 60, 90])), (64, 8));
        let look = |strength: f32, tools| Look { strength, ..Look::new("x", tools) }.tool();
        let own = with("exposure", 1, 1.0);
        let mut r = own.clone();
        r.set("look", Some(look(50.0, own.tools.clone())));
        let near = |a: &Recipe, stops: f32| { let (x, y) = (photo.light(a).unwrap(), photo.light(&with("exposure", 1, stops)).unwrap()); assert!(x.px.iter().flatten().zip(y.px.iter().flatten()).all(|(p, q)| (p - q).abs() < 1e-5)); };
        near(&r, 1.5);
        // that edit as a look, at twice its strength
        let mut again = Recipe::default();
        again.set("look", Some(look(200.0, commonty_photos_core::looks::made_of(&r.tools))));
        near(&again, 3.0);
        // its vignette lies round what is left, as the edit's own does
        let crop = Recipe { crop: Some(commonty_photos_core::recipe::Rect { x: 0.0, y: 0.0, w: 0.4, h: 0.4 }), ..with("perspective", 1, 0.0) };
        let crop = Recipe { tools: [("perspective".to_string(), Tool::new(1, json!({ "vertical": 40, "horizontal": 0, "skew": 0, "lens": 1.44 })))].into(), ..crop };
        let (mut a, mut b) = (crop.clone(), crop);
        a.set("vignette", Some(Tool::new(1, json!({ "amount": -60 }))));
        b.set("look", Some(look(100.0, [("vignette".to_string(), Tool::new(1, json!({ "amount": -60 })))].into())));
        assert_eq!(photo.light(&a).unwrap().px, photo.light(&b).unwrap().px);
    }

    #[test]
    fn a_stage_measures_what_the_one_before_it_made() {
        // the second sets every pixel to the brightest of what it may measure
        let twice = Stage { tools: &[], draw: |p, _| { p.each(|c| c.map(|v| v * 2.0)); Ok(()) } };
        let most = Stage { tools: &[], draw: |p, see| { let m = see.small.px.iter().map(|p| p[0]).fold(0.0, f32::max); p.each(|_| [m; 3]); Ok(()) } };
        let mut p = Picture { width: 2, height: 1, px: vec![[0.1; 3], [0.4; 3]] };
        let small = p.clone();
        through(&[&twice, &most], &mut p, &Recipe::default(), On { whole: (2, 1), taken: [&small, &small], masks: None }, &small, None).unwrap();
        assert!(p.px.iter().all(|p| (p[0] - 0.8).abs() < 1e-6), "{:?}", p.px);
    }

    // while a slider moves, what stands before its stage is not made again:
    // each of those is slow
    #[test]
    fn the_stages_before_adjust_are_each_kept() {
        assert_eq!(STAGES[KEPT].tools, ["noise"], "the first of light and colour");
        let photo = Photo::of(&RgbImage::from_fn(64, 48, |x, y| Rgb([x as u8 * 3, y as u8 * 4, 90])), (64, 48));
        let blur = |n: i32| Tool::new(1, json!({ "amount": n, "blur": 1.0 }));
        let mut r = with("exposure", 1, 1.0);
        r.set("sharper", Some(blur(40)));
        let made = |r: &Recipe| { photo.light(r).unwrap(); photo.before.lock().unwrap().iter().map(|b| b.1.clone()).collect::<Vec<_>>() };
        let first = made(&r);
        assert_eq!(first.len(), 1);
        r.set("exposure", with("exposure", 1, 0.5).tool("exposure").cloned());
        assert!(Arc::ptr_eq(&first[0], &made(&r)[0]), "a slider of Adjust");
        r.set("sharper", Some(blur(60)));
        assert!(!Arc::ptr_eq(&first[0], &made(&r)[0]), "its own");
        r.set("sharper", None);
        assert!(made(&r).is_empty(), "and none is held that is not asked for");
    }

    // nothing is cut off between two stages: what one makes too bright the
    // next brings back
    #[test]
    fn what_is_brighter_than_white_is_still_there() {
        let photo = Photo::of(&RgbImage::from_pixel(4, 4, Rgb([250, 200, 128])), (4, 4));
        let p = photo.light(&with("exposure", 1, 4.0)).unwrap();
        assert!(p.px[0][0] > 8.0);
    }
}
