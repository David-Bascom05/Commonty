//! A picture file a person puts into a PDF: JPEG and PNG, hostile input like a
//! PDF's own pictures, so its size is checked before anything is decoded.
use crate::cancel::Cancel;
use crate::error::{Error, Result};
use crate::image::{jpeg, smaller, Picture};
use std::io::Cursor;

/// Its samples, 8 bits each, from the top left as the file has them
#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    pub width: usize,
    pub height: usize,
    /// gray (1) or RGB (3)
    pub colors: usize,
    pub data: Vec<u8>,
    /// how much of each dot is there, if any is less than whole
    pub alpha: Option<Vec<u8>>,
}

/// `None`: it is neither, or broken, or larger than `most` dots
pub fn raw(file: &[u8], most: u64) -> Option<Raw> {
    if file.starts_with(&[0xff, 0xd8]) {
        let (data, colors, width, height) = jpeg(file, most)?;
        return Some(Raw { width, height, colors, data, alpha: None });
    }
    let mut dec = png::Decoder::new_with_limits(Cursor::new(file), png::Limits { bytes: 64 << 20 });
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().ok()?;
    let (width, height) = (r.info().width as usize, r.info().height as usize);
    if (width as u64).saturating_mul(height as u64) > most {
        return None;
    }
    let mut data = vec![0; r.output_buffer_size()?];
    let there = r.next_frame(&mut data).ok()?;
    data.truncate(there.buffer_size());
    let (colors, clear) = match there.color_type {
        png::ColorType::Grayscale => (1, false),
        png::ColorType::GrayscaleAlpha => (1, true),
        png::ColorType::Rgb => (3, false),
        png::ColorType::Rgba => (3, true),
        png::ColorType::Indexed => return None,
    };
    if !clear {
        return Some(Raw { width, height, colors, data, alpha: None });
    }
    let dots = data.chunks_exact(colors + 1);
    let alpha: Vec<u8> = dots.clone().map(|d| d[colors]).collect();
    let alpha = Some(alpha).filter(|a| a.iter().any(|a| *a != 255));
    Some(Raw { width, height, colors, data: dots.flat_map(|d| d[..colors].iter().copied()).collect(), alpha })
}

/// The picture with its longer side at most `most` dots
pub fn small(raw: &Raw, most: usize, cancel: &Cancel) -> Result<Picture> {
    let (w, n) = (raw.width, raw.colors);
    let by = (most as f64 / w.max(raw.height) as f64).min(1.0);
    smaller(w, raw.height, Some((w as f64 * by, raw.height as f64 * by)), false, cancel, || |y: usize, out: &mut [u8]| {
        for (x, (o, p)) in out.chunks_exact_mut(4).zip(raw.data[y * w * n..][..w * n].chunks_exact(n)).enumerate() {
            let a = raw.alpha.as_ref().map_or(255, |a| a[y * w + x]);
            o.copy_from_slice(&[p[0], p[n / 2], p[n - 1], a]);
        }
    })
}

/// Samples packed as a PDF takes them: Flate, each row with the PNG filter that suits it (`/Predictor 15`)
pub fn packed(data: &[u8], width: usize, height: usize, colors: usize) -> Result<Vec<u8>> {
    let failed = || Error::Limit("the picture could not be written");
    let mut file = Vec::new();
    let mut e = png::Encoder::new(&mut file, u32::try_from(width).map_err(|_| failed())?, u32::try_from(height).map_err(|_| failed())?);
    e.set_color(if colors == 1 { png::ColorType::Grayscale } else { png::ColorType::Rgb });
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().map_err(|_| failed())?;
    w.write_image_data(data).map_err(|_| failed())?;
    w.finish().map_err(|_| failed())?;
    // its data parts, without what makes them a file
    let (mut out, mut left) = (Vec::new(), file.get(8..).unwrap_or_default());
    while let Some((head, rest)) = left.split_first_chunk::<8>() {
        let long = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let (Some(part), Some(next)) = (rest.get(..long), rest.get(long + 4..)) else { break };
        if head[4..] == *b"IDAT" {
            out.extend_from_slice(part);
        }
        left = next;
    }
    Ok(out)
}
