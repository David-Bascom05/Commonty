//! A page's JPEG, saying how many dots to the inch it is made for.
use image::RgbImage;

pub fn jpeg(img: &RgbImage, quality: u8, dpi: u16) -> Result<Vec<u8>, String> {
    let (w, h) = (u16::try_from(img.width()), u16::try_from(img.height()));
    let (Ok(w), Ok(h)) = (w, h) else { return Err("a picture too large for a JPEG".into()) };
    let mut out = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut out, quality);
    e.set_density(jpeg_encoder::PixelDensity::dpi(dpi));
    // colours at full size: words have sharp edges
    e.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    e.encode(img.as_raw(), w, h, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
    Ok(out)
}
