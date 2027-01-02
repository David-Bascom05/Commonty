//! The look of a camera's raw file (the tool `raw`): a curve that brings its
//! light near the camera's own picture of it, in brightness and in contrast.
//! Drawn first of all light and colour, on the photo as it was developed.
//!
//! The curve is y = (1 + k / w^P) x^P / (x^P + k), the shape a film's answer
//! to light has: steeper than the light in the middle, flatter towards both
//! ends. k is such that middle grey stays where it is, and w, the brightest
//! there is in the photo, comes out as white: a cloud that was past white has
//! its shape again. Only points smaller than one of the measured picture's
//! (`MEASURED`) may still be past it, and they are kept, as everywhere.
use crate::light::{luminance, Picture};
use crate::stages::See;
use commonty_photos_core::developed::Look;

/// What is known of a raw file's developing: how bright its camera's own
/// picture is, in the middle and in its brighter part (`PARTS`)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Raw { pub camera: Option<[f32; 2]> }

// measured over the 12 cameras' files of photos-types.md: of 1 to 2 the one
// nearest to the cameras is 1.6; a little less, as the photo is to be edited
const STEEP: f32 = 1.5;
const GREY: f32 = 0.18;
// of all pixels, the darkest first
pub(crate) const PARTS: [usize; 2] = [50, 80];

#[derive(Clone, Copy)]
struct Curve { gain: f32, k: f32, top: f32 }

// x^1.5
#[inline(always)]
fn steep(x: f32) -> f32 { const { assert!(STEEP == 1.5) }; x * x.sqrt() }

impl Curve {
    fn new(gain: f32, most: f32) -> Curve {
        let w = (most * gain).max(1.0);
        let (grey, white) = (steep(GREY), steep(w));
        let k = grey * (1.0 - GREY) / (GREY - grey / white);
        Curve { gain, k, top: 1.0 + k / white }
    }
    // rises everywhere, past w as well
    #[inline(always)]
    fn at(&self, v: f32) -> f32 {
        let x = steep((v * self.gain).max(0.0));
        self.top * x / (x + self.k)
    }
    // the brightest and the darkest colour by the curve, and the one between
    // as far between them as it was: a colour keeps its hue
    #[inline(always)]
    fn pixel(&self, p: [f32; 3]) -> [f32; 3] {
        let (low, high) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        let (a, b) = (self.at(low), self.at(high));
        if high <= low { return [a; 3]; }
        let much = (b - a) / (high - low);
        p.map(|v| a + (v - low) * much)
    }
}

// how light it looks: CIE's L*, without its straight part
fn light(y: f32) -> f32 { y.max(0.0).cbrt() }

fn curve(small: &Picture, raw: &Raw) -> Curve {
    let most = small.px.iter().flatten().copied().filter(|v| v.is_finite()).fold(0f32, f32::max);
    let (Some(camera), Some(own)) = (raw.camera, parts(small.px.iter().map(|p| luminance(*p)).collect())) else { return Curve::new(1.0, most) };
    // as light as the camera's, both parts together: more light is always lighter
    let wanted: f32 = camera.iter().map(|v| light(*v)).sum();
    let (mut less, mut more) = (-1f32, 2f32);
    for _ in 0..20 {
        let stops = (less + more) / 2.0;
        let c = Curve::new(stops.exp2(), most);
        if own.iter().map(|v| light(c.at(*v))).sum::<f32>() < wanted { less = stops } else { more = stops }
    }
    Curve::new(((less + more) / 2.0).exp2(), most)
}

/// How bright the two parts of a picture are
pub(crate) fn parts(mut bright: Vec<f32>) -> Option<[f32; 2]> {
    bright.retain(|v| v.is_finite());
    if bright.is_empty() { return None; }
    bright.sort_by(f32::total_cmp);
    Some(PARTS.map(|p| bright[(bright.len() - 1) * p / 100]))
}

pub(crate) fn draw(p: &mut Picture, see: &See) -> Result<(), String> {
    // the camera's own picture has its look already
    let Some(raw) = see.raw else { return Ok(()) };
    if Look::of(Some(see.recipe)) == Look::Plain { return Ok(()); }
    let c = curve(see.small, raw);
    p.each(|v| c.pixel(v));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Photo;

    // light from almost none to `most`, in even steps of stops
    fn ramp(most: f32) -> Picture {
        Picture { width: 400, height: 2, px: (0..800).map(|i| [most * ((i % 400) as f32 / 399.0 * 12.0 - 12.0).exp2(); 3]).collect() }
    }
    fn drawn(p: &Picture, camera: Option<[f32; 2]>) -> Picture { Photo::taken(p.clone(), (4000, 20)).raw(Some(Raw { camera })).light(&Look::Camera.alone()).unwrap() }

    // threat: a highlight the file holds cut off by the look
    #[test]
    fn nothing_past_white_is_lost_and_every_step_stays_one() {
        for most in [0.4, 1.0, 1.4, 4.2, 16.0] {
            for camera in [None, Some([0.27, 0.43]), Some([0.02, 0.05]), Some([0.9, 1.0]), Some([0.0, 0.0])] {
                let out = drawn(&ramp(most), camera);
                let line: Vec<f32> = out.px[..400].iter().map(|p| p[0]).collect();
                assert!(line.windows(2).all(|w| w[1] > w[0]), "{most} {camera:?}");
                assert!(line[399] <= 1.0001, "{most} {camera:?}: {}", line[399]);
            }
        }
    }

    #[test]
    fn it_is_as_light_as_the_cameras_and_has_more_contrast() {
        let p = ramp(2.0);
        let camera = [0.1, 0.5];
        let out = drawn(&p, Some(camera));
        let [a, b] = parts(out.px.iter().map(|p| p[0]).collect()).unwrap();
        let sum = |v: [f32; 2]| light(v[0]) + light(v[1]);
        assert!((sum([a, b]) - sum(camera)).abs() < 0.01, "{a} {b}");
        // round middle grey, for the same step of light
        let c = Curve::new(1.0, 1.0);
        assert!((c.at(GREY) - GREY).abs() < 1e-4);
        assert!((c.at(0.2) / c.at(0.16)).log2() / (0.2f32 / 0.16).log2() > 1.2);
    }

    #[test]
    fn a_colour_keeps_its_hue_and_grey_is_grey() {
        let c = Curve::new(1.3, 3.0);
        for p in [[0.9, 0.3, 0.1], [0.02, 0.5, 2.9], [0.4, 0.05, 0.3]] {
            let q = c.pixel(p);
            let order = |p: [f32; 3]| { let mut i = [0, 1, 2]; i.sort_by(|a, b| p[*a].total_cmp(&p[*b])); i };
            let between = |p: [f32; 3]| { let i = order(p); (p[i[1]] - p[i[0]]) / (p[i[2]] - p[i[0]]) };
            assert!(order(p) == order(q) && (between(p) - between(q)).abs() < 1e-3, "{p:?} {q:?}");
        }
        assert_eq!(c.pixel([0.3; 3]), [c.at(0.3); 3]);
        assert!(c.pixel([-0.1, 0.2, f32::MAX.sqrt()]).iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_plain_one_and_any_other_photo_are_left_as_they_are() {
        let p = ramp(2.0);
        let raw = |on: bool| Photo::taken(p.clone(), (4000, 20)).raw(on.then(Raw::default));
        assert_eq!(raw(true).light(&Look::Plain.alone()).unwrap(), p);
        assert_eq!(raw(false).light(&Look::Camera.alone()).unwrap(), p);
        assert_ne!(raw(true).light(&Look::Camera.alone()).unwrap(), p);
    }
}
