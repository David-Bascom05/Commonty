//! Portrait's stage (photos.md, Portrait: the spec): each person by
//! themselves, by the settings photos-core reads. A face is worked on on a
//! sheet of its own (sheet.rs), its places from what was found and kept with
//! the edit: nothing is looked for here, so the photo looks the same on every
//! device.
pub(crate) mod ask;
mod eyes;
mod before;
mod behind;
mod bends;
mod body;
mod hair;
mod heal;
mod makeup;
mod places;
mod shape;
mod sheet;
mod skin;
mod worn;
pub use ask::look_of;
pub mod film;
pub use worn::worn;

use crate::{light::Picture, stages::See};
use commonty_photos_core::{found::Person, portrait::{One, Portrait, Stroke}};
use places::{Head, Places, Skin};
use sheet::{far, rise, Fine, Grid, Sheet};

// cells between the eyes: half a millimetre of a face
const CELLS: f32 = 128.0;
// and for what is only a shade over all of the skin
const COARSE: f32 = 64.0;

pub(crate) fn draw(p: &mut Picture, see: &See) -> Result<(), String> {
    let Some(tool) = see.recipe.tool("portrait") else { return Ok(()) };
    whole_of(p, &Portrait::of(tool)?, None);
    Ok(())
}
fn whole_of(p: &mut Picture, set: &Portrait, mut before: Option<&mut Vec<before::Before>>) {
    let keep = held(&set.hold, p.width as f32, p.height as f32);
    for one in &set.people { tone(p, one, &keep); muscle(p, one, &keep); hair(p, one, &keep); face(p, one, &keep); }
    // bent last: every tool above goes by where things were found
    for (i, one) in set.people.iter().enumerate() { bent(p, one, &[&set.people[..i], &set.people[i + 1..]].concat(), &keep, before.as_mut().map(|b| { if b.len() <= i { b.resize_with(i + 1, Default::default); } &mut b[i] })); }
}

// how much a pixel may change: nothing where a brush held it
fn held(lines: &[Stroke], w: f32, h: f32) -> impl Fn(f32, f32) -> f32 + Sync + use<> {
    type Line = (Vec<(f32, f32)>, f32, [f32; 4]);
    let all: Vec<Line> = lines.iter().map(|s| {
        let (at, r): (Vec<(f32, f32)>, f32) = (s.at.iter().map(|p| (p[0] * w, p[1] * h)).collect(), s.r * w);
        let b = at.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p.0 - r), b[1].min(p.1 - r), b[2].max(p.0 + r), b[3].max(p.1 + r)]);
        (at, r, b)
    }).collect();
    move |x, y| all.iter().filter(|(_, _, b)| x >= b[0] && y >= b[1] && x <= b[2] && y <= b[3]).fold(1.0, |k: f32, (at, r, _)| k.min(rise(0.6 * r, *r, far(at, x, y))))
}

// every tool that works on the face itself
fn face(p: &mut Picture, one: &One, keep: &(impl Fn(f32, f32) -> f32 + Sync)) {
    let works = ["skin", "plump", "eyes", "teeth", "brows", "makeup"].iter().any(|g| one.any(g)) || !one.spots.is_empty() || !one.conceal.is_empty();
    let size = (p.width, p.height);
    let Some(head) = one.found.face.as_ref().filter(|_| works).and_then(|f| Head::of(f, size)) else { return };
    let (lo, hi) = head.room(0.30, 0.55, if one.at("skin", "neck") > 0.0 { 1.6 } else { 0.5 });
    let Some(grid) = Grid::over(size, lo, hi, head.eyes / CELLS) else { return };
    let mut s = Sheet::of(p, grid);
    let at = Places::of(&head, grid);
    let Some(skin) = Skin::of(&s, &at, &one.found, size) else { return };
    let (e, on) = (at.e, |n: &str| one.at("skin", n));
    let mut fine = Fine::default();
    // what is taken out first, so that nothing after it is measured on it
    let k = on("blemishes");
    let cells = |s: &commonty_photos_core::portrait::Spot, sure: f32| { let (x, y) = grid.cell(s.x * size.0 as f32, s.y * size.1 as f32); heal::Blob { x, y, r: s.r * size.0 as f32 / grid.step, sure, red: 0.0 } };
    // the surest of them first, and each wholly rather than all by half
    let mut spots: Vec<_> = one.marks.iter().map(|m| cells(m, rise(1.0 - k, 1.35 - k, m.sure) * (k * 2.0).min(1.0))).filter(|b| b.sure > 0.0).collect();
    spots.extend(one.spots.iter().map(|m| cells(m, 1.0)));
    if !spots.is_empty() { fine.moved = heal::heal(&mut s, &skin.all, e, &spots); }
    if !one.conceal.is_empty() { conceal(&mut s, &skin, &one.conceal, size, e); }
    if on("shine") > 0.0 { skin::shine(&mut s, e, &skin, on("shine")); }
    if on("even") > 0.0 { skin::even(&mut s, e, &skin, on("even")); }
    skin::wrinkles(&mut s, &at, &skin, one);
    if one.any("plump") { skin::plump(&mut s, &at, &skin, one); }
    if one.much("eyes", "puff").any() { skin::puff(&mut s, &at, &skin, one); }
    if one.much("eyes", "under").any() { skin::under(&mut s, &at, &skin.face, one); }
    if on("smooth") > 0.0 { skin::smooth(&mut s, e, &skin.all, on("smooth")); }
    if on("glow") > 0.0 { skin::glow(&mut s, &at, &skin.face, on("glow")); }
    if one.any("eyes") { eyes::draw(&mut s, &at, one); }
    if one.any("teeth") { eyes::teeth(&mut s, &at, one.at("teeth", "white"), one.at("teeth", "stains")); }
    if one.at("makeup", "mend") > 0.0 { makeup::mend(&mut s, &at, &skin, one.at("makeup", "mend")); }
    if one.much("eyes", "lens").any() { makeup::lens(&mut s, &at, &skin, one); }
    if one.any("brows") { makeup::brows(&mut s, &at, &skin, one); }
    if one.any("makeup") { makeup::draw(&mut s, &at, &skin, one); }
    let detail = on("detail");
    if detail != 0.0 { fine.gain = Some(skin.all.each(|v| v * detail * if detail > 0.0 { 1.3 } else { 0.8 })); }
    s.onto(p, keep, Some(&fine));
}

// a brush that hides what it passes over: the skin round it, over it
fn conceal(s: &mut Sheet, skin: &Skin, lines: &[Stroke], size: (u32, u32), e: f32) {
    let g = s.grid;
    for l in lines {
        let at: Vec<(f32, f32)> = l.at.iter().map(|p| g.cell(p[0] * size.0 as f32, p[1] * size.1 as f32)).collect();
        let r = l.r * size.0 as f32 / g.step;
        let on = sheet::Plane { w: g.w, h: g.h, v: (0..g.w * g.h).map(|i| rise(r, r * 0.5, far(&at, (i % g.w) as f32, (i / g.w) as f32)) * skin.all.v[i]).collect() };
        let round = skin.all.with(&on, |s, o| s * (1.0 - o).powi(2) + 1e-4);
        let to = sheet::three(|c| s.now[c].blur_in(&round, (r * 0.9).max(0.03 * e)));
        let soft = sheet::three(|c| s.now[c].blur(0.012 * e));
        for c in 0..3 { for i in 0..on.v.len() { s.now[c].v[i] += (to[c].v[i] - soft[c].v[i]) * on.v[i] * 0.85; } }
    }
}

// the light and shade on the body's bare skin stronger: a line that is there, and
// none that is not
fn muscle(p: &mut Picture, one: &One, keep: &(impl Fn(f32, f32) -> f32 + Sync)) {
    let k = one.at("body", "muscle");
    let (size, Some(b)) = ((p.width, p.height), one.found.body.as_ref()) else { return };
    let head = one.found.face.as_ref().and_then(|f| Head::of(f, size));
    let Some(f) = (k > 0.0).then(|| body::Frame::of(one, head.as_ref(), size)).flatten() else { return };
    let (lo, hi) = whole(one, size);
    let Some(grid) = Grid::over(size, lo, hi, f.long / 250.0) else { return };
    let mut s = Sheet::of(p, grid);
    let on = places::part(&b.round, &[commonty_photos_core::found::Part::Body], grid, size).each(|v| rise(0.3, 0.8, v));
    let t = f.long / grid.step;
    let (fine, wide) = (s.now[0].blur_in(&on, 0.010 * t), s.now[0].blur_in(&on, 0.055 * t));
    for i in 0..on.v.len() { s.now[0].v[i] += ((fine.v[i] - wide.v[i]) * 1.3 * k).clamp(-0.35, 0.25) * on.v[i]; }
    s.onto(p, keep, None);
}

// a person's shape: the background stays as it is
fn bent(p: &mut Picture, one: &One, others: &[One], keep: &(impl Fn(f32, f32) -> f32 + Sync), before: Option<&mut before::Before>) {
    let size = (p.width, p.height);
    let mut field = shape::Field::default();
    let head = one.found.face.as_ref().and_then(|f| Head::of(f, size));
    if let Some(head) = &head { bends::face(one, head, &mut field); }
    let of_face = !field.is_empty();
    let frame = one.any("body").then(|| body::Frame::of(one, head.as_ref(), size)).flatten();
    if let Some(f) = &frame { body::body(one, f, &mut field); }
    body::push(&one.push, size, &mut field);
    if field.is_empty() { return; }
    // the face alone, or all that is seen of them and where that may go
    let whole = || { let (l, g) = whole(one, size); let more = (g.0 - l.0) * 0.06; ((l.0 - more, l.1 - more), (g.0 + more, g.1 + more)) };
    let area = match &head { Some(h) if of_face && frame.is_none() && one.push.is_empty() => h.room(1.6, 2.2, 1.9), _ => whole() };
    let eyes = head.map(|h| h.eyes).or(frame.map(|f| f.long * 0.13)).unwrap_or((area.1.0 - area.0.0) * 0.03);
    shape::bend(p, one, others, &field, (area, eyes), keep, before);
}

// the head's hair, and the hairs on the rest of the body
fn hair(p: &mut Picture, one: &One, keep: &(impl Fn(f32, f32) -> f32 + Sync)) {
    let size = (p.width, p.height);
    let Some(f) = &one.found.face else { return };
    let Some(head) = Head::of(f, size) else { return };
    if let Some(grid) = hair::grid(&head, f, size).filter(|_| one.any("hair") || !one.dye.is_empty()) {
        let mut s = Sheet::of(p, grid);
        let at = Places::of(&head, grid);
        let (beard, fill) = (one.at("hair", "beard") > 0.0, one.at("hair", "fill") > 0.0);
        let skin = (beard || fill).then(|| Skin::of(&s, &at, &one.found, size)).flatten();
        if let Some(hair) = hair::Hair::of(&s, &at, f, size) { hair::draw(&mut s, &at, &hair, skin.as_ref().map(|k| k.tone.map(|t| t.0)), one, size); }
        if let Some(skin) = skin.filter(|_| beard) { hair::beard(&mut s, &at, &skin, one); }
        s.onto(p, keep, None);
    }
    if let Some(grid) = hair::fine(&head, size, whole(one, size)).filter(|_| one.at("skin", "hairs") > 0.0) {
        let mut s = Sheet::of(p, grid);
        let at = Places::of(&head, grid);
        let Some(skin) = Skin::of(&s, &at, &one.found, size) else { return };
        hair::on_limbs(&mut s, &at, &skin, one.at("skin", "hairs"));
        s.onto(p, keep, None);
    }
}

// the part of the photo all that is seen of a person is in
fn whole(one: &One, size: (u32, u32)) -> ((f32, f32), (f32, f32)) {
    one.found.body.iter().map(|b| &b.round).chain(one.found.face.iter().map(|f| &f.round)).fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(l, g), a| {
        let (x, y, r) = (a.mid.x * size.0 as f32, a.mid.y * size.1 as f32, a.half * size.0 as f32 * if a.turn == 0.0 { 1.0 } else { std::f32::consts::SQRT_2 });
        ((l.0.min(x - r), l.1.min(y - r)), (g.0.max(x + r), g.1.max(y + r)))
    })
}

// a shade over all of the skin, the body's too
fn tone(p: &mut Picture, one: &One, keep: &(impl Fn(f32, f32) -> f32 + Sync)) {
    let painted = one.at("makeup", "foundation") > 0.0;
    if !painted && !["light", "warmth", "match"].iter().any(|n| one.at("skin", n) != 0.0) { return; }
    let size = (p.width, p.height);
    let Some(f) = &one.found.face else { return };
    let Some(head) = Head::of(f, size) else { return };
    let (lo, hi) = whole(one, size);
    let Some(grid) = Grid::over(size, lo, hi, head.eyes / COARSE) else { return };
    let mut s = Sheet::of(p, grid);
    let Some(skin) = Skin::of(&s, &Places::of(&head, grid), &one.found, size) else { return };
    skin::tone(&mut s, &skin, one);
    if painted { makeup::foundation(&mut s, &skin, one); }
    s.onto(p, keep, None);
}

/// The blemishes of a person's face, each `[x, y, r, sure]` in fractions of
/// the photo: kept with the edit when `skin.blemishes` is first used.
pub fn marks(p: &Picture, who: &Person) -> Vec<[f32; 4]> {
    let size = (p.width, p.height);
    let Some(head) = who.face.as_ref().and_then(|f| Head::of(f, size)) else { return Vec::new() };
    let (lo, hi) = head.room(0.30, 0.55, 0.5);
    let Some(grid) = Grid::over(size, lo, hi, head.eyes / CELLS) else { return Vec::new() };
    let s = Sheet::of(p, grid);
    let at = Places::of(&head, grid);
    let Some(skin) = Skin::of(&s, &at, who, size) else { return Vec::new() };
    let part = |v: f32| (v * 100_000.0).round() / 100_000.0;
    heal::find(&s, &at, &skin).iter().map(|b| [part((grid.x + b.x * grid.step) / size.0 as f32), part((grid.y + b.y * grid.step) / size.1 as f32), part(b.r * grid.step / size.0 as f32), part(b.sure)]).collect()
}
