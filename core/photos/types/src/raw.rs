//! A camera's raw file developed: the sensor's own light, through the camera's
//! white balance and colour matrix, in the one space of `Light`. No curve, no
//! sharpening, no noise reduction: those are the editor's.
//!
//! rawler (LGPL-2.1) reads the files and fills in each pixel's missing colours;
//! what the sensor could not hold and the way to the one space are worked out
//! here. Its panics, and a picture too large, are an error, as for any file.
use crate::open::{guarded, Photo, Samples};
use crate::profile::{self, Reading, Said};
use crate::{by_rows, MOST_PIXELS};
use commonty_photos_core::{kept::Kind, raw};
use rawler::{decoders::RawDecodeParams, formats::tiff::{reader::TiffReader, GenericTiffReader, IFD}, imgop::{calibration, render::{self, BayerDemosaic, ProcessingStep as Step, RenderOptions, StepSet}}, rawsource::RawSource, RawImage};
use std::sync::Arc;

// a value this near to the sensor's most has lost light
const FULL: f32 = 0.985;
const UNBALANCED: &str = "a raw file without a white balance";
const COLOURS: &str = "a raw file whose colours are not known";
const LARGE: &str = "a raw file too large to develop";

/// A raw file's own data developed, or why not: a camera or a way of storing
/// it that is not known, or a damaged file. Its picture inside
/// (`raw::preview`) can still be shown then.
pub(crate) fn developed(file: &[u8], kind: Kind) -> Result<Photo, String> { within(file, kind, MOST_PIXELS) }

fn within(file: &[u8], kind: Kind, most: u64) -> Result<Photo, String> {
    guarded(|| {
        let image = sensor(file, kind, most)?;
        let mut photo = photo(image, raw::details(file, None).orientation.unwrap_or(1))?;
        if let Ok(inside) = inside(file) {
            let camera = inside.brightness();
            photo.brighter(brightness(&photo.brightness(), &camera));
            photo.camera = Some(camera);
        }
        Ok(photo)
    })
}

/// Whether a raw file can be developed here, or why not: its data read and its
/// colours known, and no picture made of it
pub(crate) fn readable(file: &[u8], kind: Kind) -> Result<(), String> {
    guarded(|| {
        let image = sensor(file, kind, MOST_PIXELS)?;
        if image.is_monochrome() { return Ok(()); }
        matrix(&image, balance(&image).ok_or(UNBALANCED)?).map(|_| ()).ok_or_else(|| COLOURS.into())
    })
}

fn sensor(file: &[u8], kind: Kind, most: u64) -> Result<RawImage, String> {
    if !raw::is_raw(kind) { return Err("not a raw file".into()); }
    if kind == Kind::RawTiff { allowed(file, most)?; }
    let source = RawSource::new_from_shared_vec(Arc::new(file.to_vec()));
    // how large it says it is, before its data is read
    let size = rawler::decode_dummy(&source).map_err(|e| e.to_string())?;
    let many = size.width as u64 * size.height as u64;
    if many == 0 || many > most || size.cpp > 4 { return Err(LARGE.into()); }
    rawler::decode(&source, &RawDecodeParams::default()).map_err(|e| e.to_string())
}

// rawler sets memory aside for the size a file names before it looks whether
// it can be, and memory that is not there ends the whole program: nothing
// catches that. So every size in the file's directories is asked first, as
// rawler itself reads them
fn allowed(file: &[u8], most: u64) -> Result<(), String> {
    // width and height: the picture's, a tile's, and Panasonic's own
    const SIZES: [(u16, u16); 3] = [(256, 257), (322, 323), (2, 3)];
    const SAMPLES: u16 = 277;
    let tiff = GenericTiffReader::new_with_buffer(file, 0, 0, None).map_err(|e| e.to_string())?;
    let mut rest: Vec<&IFD> = tiff.chains().iter().collect();
    while let Some(d) = rest.pop() {
        rest.extend(d.sub_ifds().values().flatten());
        let n = |tag: u16| d.get_entry(tag).and_then(|e| e.value.get_usize(0).ok().flatten()).unwrap_or(1) as u64;
        // a side of 65,535 at most: the longest any of these formats packs
        if SIZES.iter().any(|(w, h)| n(*w) > 0xffff || n(*h) > 0xffff || n(*w) * n(*h) > most) || n(SAMPLES) > 4 { return Err(LARGE.into()); }
    }
    Ok(())
}

/// The largest picture the camera put inside a raw file, upright
pub(crate) fn inside(file: &[u8]) -> Result<Photo, String> {
    let jpeg = raw::preview(file).ok_or("a raw file without a picture inside")?;
    Ok(crate::open(jpeg)?.turned(raw::details(file, Some(jpeg)).orientation.unwrap_or(1)))
}

// How much brighter a developed photo is made, so that it is as bright as the
// camera's own picture of it: cameras leave room above white, each its own
// much. Its middle or its brighter part is made as bright, whichever asks for
// more (a camera's curve darkens what is dark), but no more than one pixel in
// a hundred is pushed past white by it, and the photo is never made darker
fn brightness(own: &[f32], camera: &[f32]) -> f32 {
    let at = |v: &[f32], part: usize| v.get(v.len() * part / 100).copied().unwrap_or(0.0);
    let much = |part| if at(own, part) > 0.0 { at(camera, part) / at(own, part) } else { 1.0 };
    let high = at(own, 99);
    if high <= 0.0 { return 1.0; }
    much(50).max(much(80)).min(1.0 / high).clamp(1.0, 16.0)
}

fn photo(mut image: RawImage, orientation: u16) -> Result<Photo, String> {
    let planes = if image.is_monochrome() { 1 } else { 3 };
    // the camera's own white balance, its weakest channel at 1
    let balance = if planes == 1 { [1.0; 3] } else { balance(&image).ok_or(UNBALANCED)? };
    let most = balance.iter().fold(1f32, |a, b| a.max(*b));
    let matrix = if planes == 1 { None } else { Some(matrix(&image, balance).ok_or(COLOURS)?) };
    // rawler cuts off at the white level once it has balanced the colours. With
    // that level as many times higher nothing reaches it, and what a strong
    // channel saw beyond the weakest one's most is kept
    let room = most.ceil().clamp(1.0, 64.0);
    let black = image.blacklevel.levels.iter().map(|v| v.as_f32()).fold(0f32, f32::max).round() as u32;
    for w in &mut image.whitelevel.0 { *w = w.saturating_sub(black).saturating_mul(room as u32).saturating_add(black); }
    let gain = image.baseline_exposure.map_or(0.0, |e| e.as_f32()) + image.baseline_exposure_offset().unwrap_or(0.0);
    let gain = if gain.is_finite() { gain.clamp(-4.0, 4.0).exp2() } else { 1.0 };
    let steps = [Step::OpcodeList1, Step::Rescale, Step::OpcodeList2, Step::WhiteBalance, Step::Demosaic, Step::OpcodeList3, Step::FujiRotate, Step::CropActiveArea, Step::CropDefault, Step::CropUser, Step::DefaultScale];
    let options = RenderOptions { steps: steps.into_iter().collect::<StepSet>(), bayer_demosaic: BayerDemosaic::Rcd, ..Default::default() };
    let made = render::render(image, &options).map_err(|e| e.to_string())?;
    let (w, h, n) = (made.width, made.height, made.channels);
    if w == 0 || h == 0 || made.data.len() != w * h * n || !matches!(n, 1 | 3) { return Err(COLOURS.into()); }
    // 16 bits of the square root: finer than any sensor in the dark
    let top = most * 2.0;
    let mut out = vec![0u16; w * h * 3];
    by_rows(&mut out, w * 3, |y, line| for (p, o) in made.data[y as usize * w * n..][..w * n].chunks_exact(n).zip(line.chunks_exact_mut(3)) {
        let v = if n == 1 { [p[0] * room; 3] } else { regained([p[0] * room, p[1] * room, p[2] * room], balance) };
        for i in 0..3 { o[i] = ((v[i].max(0.0) / top).sqrt().min(1.0) * 65535.0 + 0.5) as u16; }
    });
    let scale = top * gain;
    let reading = Reading::Curves {
        curve: Arc::new(move |_, v| v * v * scale),
        matrix: matrix.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        hlg: false,
    };
    Ok(Photo::new((w as u32, h as u32), orientation, Samples::Sixteen(out), reading, Said::Profile))
}

fn balance(image: &RawImage) -> Option<[f32; 3]> {
    let as_shot = [image.wb_coeffs[0], image.wb_coeffs[1], image.wb_coeffs[2]];
    let good = |c: &[f32; 3]| c.iter().all(|v| v.is_finite() && *v > 0.0);
    let c = if good(&as_shot) { as_shot } else { rawler::imgop::color::d65_white_balance::<3>(&image.best_calibration_slot()?)? };
    let least = c.iter().fold(f32::MAX, |a, b| a.min(*b));
    let c = c.map(|v| v / least);
    // no light is so far from white
    (good(&c) && c.iter().all(|v| *v <= 64.0)).then_some(c)
}

// the camera's colours, balanced, to the one space: as the DNG specification
// has it (chapter 6), by the matrices the file or rawler's list of cameras has
fn matrix(image: &RawImage, balance: [f32; 3]) -> Option<[[f32; 3]; 3]> {
    let slots = image.calibration_slots(image.as_shot_camera_profile_index()?);
    let analog = image.analog_balance.as_deref().and_then(|b| <[f32; 3]>::try_from(b).ok()).unwrap_or([1.0; 3]);
    let (xyz, _) = calibration::camera_to_xyz_d50::<3>(&slots, &analog, &balance.map(|c| 1.0 / c))?;
    let m = profile::xyz_to_light(xyz.map(|r| r.map(f64::from)));
    // white stays white, and no colour is made absurd
    let white = profile::apply(&m, [1.0; 3]);
    (white.iter().all(|v| (0.8..=1.25).contains(v)) && m.iter().flatten().all(|v| v.is_finite() && v.abs() < 12.0)).then_some(m)
}

// Where a channel is full, its light was at least what it says. Left so, a
// bright sky turns pink (green is full first). Each full channel is raised to
// the average of those that are not, and where all are, the spot is white.
// `most` is where each channel is full: its white balance
fn regained(v: [f32; 3], most: [f32; 3]) -> [f32; 3] {
    // 0 not full, 1 full, and no edge between
    let full: [f32; 3] = [0, 1, 2].map(|i| ((v[i] / most[i] - FULL + 0.05) / 0.05).clamp(0.0, 1.0));
    if full == [0.0; 3] { return v; }
    let seen: f32 = full.iter().map(|f| 1.0 - f).sum();
    let high = v.iter().fold(0f32, |a, b| a.max(*b));
    let others = if seen > 0.0 { (0..3).map(|i| v[i] * (1.0 - full[i])).sum::<f32>() / seen } else { high };
    // the fewer are left to say what colour it is, the whiter
    let sure = (seen / 2.0).min(1.0);
    let target = others * sure + high * (1.0 - sure);
    [0, 1, 2].map(|i| v[i] + (target.max(v[i]) - v[i]) * full[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common;

    // threat: a good file, only larger than is allowed
    #[test]
    fn a_raw_file_past_the_limit_is_not_developed() {
        let file = common::Dng::default().file(48, |_, _| [0.5; 3]);
        assert!(within(&file, Kind::RawTiff, 64 * 48).is_ok());
        assert_eq!(within(&file, Kind::RawTiff, 64 * 48 - 1).err().as_deref(), Some(LARGE));
    }

    #[test]
    fn as_bright_as_the_cameras_picture_and_no_sky_lost() {
        let light = |m: f32, high: f32| [vec![m; 98], vec![high; 2]].concat();
        assert_eq!(brightness(&light(0.1, 0.2), &light(0.3, 0.9)), 3.0);
        assert_eq!(brightness(&light(0.1, 0.5), &light(0.3, 0.9)), 2.0);
        // already past white, or brighter than the camera's: left
        for (own, camera) in [(light(0.1, 2.0), light(0.3, 0.9)), (light(0.4, 0.5), light(0.3, 0.9)), (light(0.0, 0.0), light(0.3, 0.9)), (vec![], vec![])] { assert_eq!(brightness(&own, &camera), 1.0); }
    }

    #[test]
    fn a_full_channel_is_raised_and_others_are_left() {
        let most = [2.0, 1.0, 1.5];
        assert_eq!(regained([1.2, 0.5, 0.3], most), [1.2, 0.5, 0.3]);
        // green full, red and blue saw more: the sky is grey, not pink
        let sky = regained([1.5, 1.0, 1.3], most);
        assert!((sky[1] - 1.4).abs() < 0.01 && sky[0] == 1.5 && sky[2] == 1.3, "{sky:?}");
        // all full: white, as bright as the brightest
        assert_eq!(regained(most, most), [2.0; 3]);
        // never darker, and no step on the way there
        let mut before = regained([1.5, 0.8, 1.3], most);
        for n in 1..=1000 {
            let now = regained([1.5, 0.8 + 0.2 * n as f32 / 1000.0, 1.3], most);
            assert!(now[1] >= before[1] && now[1] - before[1] < 0.03, "{now:?} after {before:?}");
            before = now;
        }
    }
}
