//! Light written as a file, with the profile of the space its colours are in.
//! Here, and nowhere before, what the space cannot hold is cut off.
use crate::profile::{apply, Space};
use crate::{by_rows, Light};

/// What a photo is written as
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Quality 1 to 100
    Jpeg(u8),
    /// 8 bits a channel, nothing lost beyond that
    Png,
    /// 16 bits a channel
    Png16,
    /// 16 bits a channel, for other programs; packed without loss
    Tiff,
    /// Quality 1 to 100, 10 bits a channel
    Avif(u8),
    /// Quality 1 to 100. Only where the system writes it (`WRITES_HEIC`)
    Heic(u8),
}

// steps of light's square root: closer than a 30th of a level of 255 in
// every space here
const STEPS: usize = 1 << 14;

/// Light to a space's own numbers
pub(crate) struct Coder { space: Space, matrix: [[f32; 3]; 3], table: Vec<u8> }

impl Coder {
    pub(crate) fn new(space: Space) -> Coder {
        let table = (0..=STEPS).map(|n| { let s = n as f32 / STEPS as f32; (space.encode(s * s) * 255.0 + 0.5) as u8 }).collect();
        Coder { space, matrix: space.light_to_own(), table }
    }
    // a number that is none is black (`as` makes it 0)
    pub(crate) fn eight(&self, light: &[f32], out: &mut [u8]) {
        for (p, o) in light.chunks_exact(3).zip(out.chunks_exact_mut(3)) {
            let v = apply(&self.matrix, [p[0], p[1], p[2]]);
            for i in 0..3 { o[i] = self.table[((v[i].clamp(0.0, 1.0).sqrt() * STEPS as f32 + 0.5) as usize).min(STEPS)]; }
        }
    }
    fn sixteen(&self, light: &[f32], out: &mut [u16]) {
        for (p, o) in light.chunks_exact(3).zip(out.chunks_exact_mut(3)) {
            let v = apply(&self.matrix, [p[0], p[1], p[2]]);
            for i in 0..3 { o[i] = (self.space.encode(v[i]) * 65535.0 + 0.5) as u16; }
        }
    }
}

/// The picture as a file whose numbers are `space`'s, and which says so
pub fn write(light: &Light, space: Space, format: Format) -> Result<Vec<u8>, String> {
    let (w, h) = (light.width as usize, light.height as usize);
    if w == 0 || h == 0 || light.pixels.len() != w * h * 3 { return Err("no such picture".into()); }
    let coder = Coder::new(space);
    let eight = || {
        let mut out = vec![0u8; w * h * 3];
        by_rows(&mut out, w * 3, |y, line| coder.eight(&light.pixels[y as usize * w * 3..][..w * 3], line));
        out
    };
    let sixteen = || {
        let mut out = vec![0u16; w * h * 3];
        by_rows(&mut out, w * 3, |y, line| coder.sixteen(&light.pixels[y as usize * w * 3..][..w * 3], line));
        out
    };
    match format {
        Format::Jpeg(quality) => {
            let (Ok(jw), Ok(jh)) = (u16::try_from(w), u16::try_from(h)) else { return Err("too large for a JPEG".into()) };
            let mut out = Vec::new();
            let mut e = jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100));
            e.add_icc_profile(&space.icc()?).map_err(|e| e.to_string())?;
            e.encode(&eight(), jw, jh, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
            Ok(out)
        }
        Format::Png => png(light, space, png::BitDepth::Eight, &eight()),
        Format::Png16 => {
            let out: Vec<u8> = sixteen().into_iter().flat_map(u16::to_be_bytes).collect();
            png(light, space, png::BitDepth::Sixteen, &out)
        }
        Format::Tiff => tiff(light, space, &sixteen()),
        Format::Avif(quality) => crate::avif_write::written(&sixteen(), w, h, space, quality),
        Format::Heic(quality) => crate::system::written(&sixteen(), (light.width, light.height), &space.icc()?, quality),
    }
}

fn png(light: &Light, space: Space, depth: png::BitDepth, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut info = png::Info::with_size(light.width, light.height);
    (info.color_type, info.bit_depth) = (png::ColorType::Rgb, depth);
    info.icc_profile = Some(space.icc()?.into());
    let mut w = png::Encoder::with_info(&mut out, info).map_err(|e| e.to_string())?.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(data).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

fn tiff(light: &Light, space: Space, data: &[u16]) -> Result<Vec<u8>, String> {
    use ::tiff::encoder::{colortype::RGB16, compression::DeflateLevel, Compression, Predictor, TiffEncoder};
    let bad = |e: ::tiff::TiffError| e.to_string();
    let mut out = std::io::Cursor::new(Vec::new());
    let mut file = TiffEncoder::new(&mut out).map_err(bad)?.with_compression(Compression::Deflate(DeflateLevel::Fast)).with_predictor(Predictor::Horizontal);
    let mut image = file.new_image::<RGB16>(light.width, light.height).map_err(bad)?;
    image.encoder().write_tag(::tiff::tags::Tag::IccProfile, &space.icc()?[..]).map_err(bad)?;
    image.write_data(data).map_err(bad)?;
    Ok(out.into_inner())
}
