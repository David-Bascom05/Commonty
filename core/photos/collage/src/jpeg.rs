//! A page's JPEG, saying how many dots to the inch it is made for, its PNG,
//! and a photo's picture read.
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

pub fn png(img: &RgbImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// What is drawn over others, with what is see-through in it.
pub fn png_over(w: u32, h: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("no such picture")?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// A picture Photos made, its longer side no more than `long`.
pub fn read(jpeg: &[u8], long: u32) -> Result<RgbImage, String> { Ok(smaller(image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?.into_rgb8(), long)) }

pub fn smaller(img: RgbImage, long: u32) -> RgbImage {
    let most = img.width().max(img.height());
    if most <= long.max(1) { return img; }
    let of = |v: u32| (u64::from(v) * u64::from(long) / u64::from(most)).max(1) as u32;
    let (w, h) = (of(img.width()), of(img.height()));
    let mut to = fast_image_resize::images::Image::new(w, h, fast_image_resize::PixelType::U8x3);
    let made = fast_image_resize::images::ImageRef::new(img.width(), img.height(), img.as_raw(), fast_image_resize::PixelType::U8x3).ok()
        .and_then(|from| fast_image_resize::Resizer::new().resize(&from, &mut to, None).ok()).and_then(|()| RgbImage::from_raw(w, h, to.into_vec()));
    made.unwrap_or(img)
}
