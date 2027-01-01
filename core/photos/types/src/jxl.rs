//! JPEG XL, by jxl-oxide (Rust). Its memory has a limit, and its picture is
//! upright as it comes.
use crate::open::{Photo, Samples};
use crate::profile::{self, Reading, Said, Space};
use crate::MOST_PIXELS;
use jxl_oxide::{AllocTracker, EnumColourEncoding, ExtraChannelType, JxlImage, RenderingIntent};

// pictures laid on one another before the first is shown: as many pixels as
// so many of the largest
const LAYERS: u64 = 4;

pub(crate) fn decoded(file: &[u8]) -> Result<Photo, String> { within(file, MOST_PIXELS) }

fn within(file: &[u8], most: u64) -> Result<Photo, String> {
    let bad = |e: Box<dyn std::error::Error + Send + Sync>| e.to_string();
    // some six numbers a pixel while it works
    let limit = usize::try_from(MOST_PIXELS * 24).unwrap_or(usize::MAX / 2);
    let mut image = JxlImage::builder().alloc_tracker(AllocTracker::with_limit(limit)).read(file).map_err(bad)?;
    let (w, h) = (image.width(), image.height());
    if w == 0 || h == 0 { return Err("an empty picture".into()); }
    if u64::from(w) * u64::from(h) > most { return Err("a picture too large to show".into()); }
    let layers = (0..image.num_loaded_frames()).map_while(|i| image.frame(i)).position(|f| f.header().is_keyframe()).map_or(1, |i| i as u64 + 1);
    if layers.saturating_mul(u64::from(w) * u64::from(h)) > most * LAYERS { return Err("a picture of too many layers".into()); }
    if image.pixel_format().has_black() { return Err("a picture in inks".into()); }
    let reading = match image.rendered_cicp().and_then(|c| Reading::of_codes(c[0], c[1])) {
        Some(r) => Some(r),
        None => Reading::of_icc(&image.rendered_icc(), image.pixel_format().is_grayscale()),
    };
    // a packed file is worked out from light by eye (XYB): taken as it is, as
    // the library would cut it to sRGB on its way to any wider space
    let light = image.image_header().metadata.xyb_encoded.then(|| Xyb::new(&image, reading.as_ref()));
    let reading = match &light { Some(l) => Some(l.reading()), None => reading };
    if light.is_some() { image.request_color_encoding(EnumColourEncoding::xyb(RenderingIntent::Perceptual)); }
    let frame = image.render_frame(0).map_err(bad)?;
    let mut stream = frame.stream();
    let n = stream.channels() as usize;
    if light.is_some() && n < 3 { return Err("a picture not of its kind".into()); }
    if (stream.width(), stream.height()) != (w, h) || !(1..=4).contains(&n) { return Err("a picture not of its size".into()); }
    let clear = n == 2 || n == 4;
    // colours already weakened where it is see-through
    let weakened = clear && frame.extra_channels().0.iter().any(|c| matches!(c.ty(), ExtraChannelType::Alpha { alpha_associated: true }));
    let mut line = vec![0f32; w as usize * n];
    let mut out = Vec::with_capacity(w as usize * h as usize * 3);
    for _ in 0..h {
        if stream.write_to_buffer(&mut line) != line.len() { return Err("a picture cut off".into()); }
        for p in line.chunks_exact(n) {
            let c = if n < 3 { [p[0]; 3] } else { [p[0], p[1], p[2]] };
            let c = light.as_ref().map_or(c, |l| l.number(c));
            let a = if clear { p[n - 1].clamp(0.0, 1.0) } else { 1.0 };
            // on white, as every see-through photo
            out.extend(c.map(|v| (((if weakened { v } else { v * a }) + 1.0 - a).clamp(0.0, 1.0) * 65535.0 + 0.5) as u16));
        }
    }
    let (said, reading) = reading.map_or((Said::Unreadable, Reading::of_space(Space::Srgb)), |r| (Said::Profile, r));
    Ok(Photo::new((w, h), 1, Samples::Sixteen(out), reading, said))
}

// from XYB to numbers of the file's own space: square roots of a part of the
// brightest, which are fine enough in the dark as well
struct Xyb { bias: [f32; 3], roots: [f32; 3], lms: f32, to_own: [[f32; 3]; 3], own: [[f32; 3]; 3], most: f32 }

impl Xyb {
    fn new(image: &JxlImage, reading: Option<&Reading>) -> Xyb {
        let meta = &image.image_header().metadata;
        let bias = meta.opsin_inverse_matrix.opsin_bias;
        let target = meta.tone_mapping.intensity_target;
        // white is 1, and where the file is brighter than a screen's white
        // its light is candela
        let (white, most) = if image.hdr_type().is_some() { (target / 203.0, 10_000.0 / 203.0) } else { (1.0, 1.0) };
        let space = |s: Space| match Reading::of_space(s) { Reading::Curves { matrix, .. } => matrix, Reading::Table(_) => profile::ONE };
        let own = match reading { Some(Reading::Curves { matrix, .. }) => *matrix, _ => space(Space::Rec2020) };
        let to_own = profile::after(&profile::back(&own), &profile::after(&space(Space::Srgb), &meta.opsin_inverse_matrix.inv_mat));
        Xyb { bias, roots: bias.map(f32::cbrt), lms: 255.0 / target * white, to_own, own, most }
    }

    fn reading(&self) -> Reading {
        let most = self.most;
        Reading::Curves { curve: std::sync::Arc::new(move |_, v| v * v * most), matrix: self.own, hlg: false }
    }

    fn number(&self, [x, y, b]: [f32; 3]) -> [f32; 3] {
        let g = [y + x, y - x, b];
        let lms = [0, 1, 2].map(|i| ((g[i] - self.roots[i]).powi(3) + self.bias[i]) * self.lms);
        profile::apply(&self.to_own, lms).map(|v| (v.max(0.0) / self.most).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // twelve whole layers with no time between them, in 284 bytes
    #[test]
    fn many_layers_are_work_and_have_a_limit() {
        let file = include_bytes!("../tests/files/layers.jxl");
        assert!(within(file, 48 * 32 * 3).is_ok());
        assert_eq!(within(file, 48 * 32 * 3 - 1).err().as_deref(), Some("a picture of too many layers"));
    }
}
