//! macOS and iOS: ImageIO, which gives the picture in its colours, drawn here
//! in Display P3, which holds all an iPhone's camera writes.
use crate::heic::{plain, Rgb};
use crate::heif::Heif;
use crate::Space;
use objc2_core_foundation::{CFData, CFDictionary, CFMutableData, CFNumber, CFString, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{kCGColorSpaceDisplayP3, CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo};
use objc2_image_io::{kCGImageDestinationLossyCompressionQuality, CGImageDestination, CGImageSource};

pub(crate) fn picture(file: &[u8], _: &Heif, size: (u32, u32)) -> Result<Rgb, String> {
    const BAD: &str = "the system cannot read this HEIC photo";
    let (w, h) = (size.0 as usize, size.1 as usize);
    let data = CFData::from_bytes(&plain(file, size));
    // SAFETY: no options are given, whose kinds would have to be right
    let image = unsafe {
        let source = CGImageSource::with_data(&data, None).ok_or(BAD)?;
        source.image_at_index(source.primary_image_index(), None).ok_or(BAD)?
    };
    if (CGImage::width(Some(&image)), CGImage::height(Some(&image))) != (w, h) { return Err("a picture that is not the size it says".into()); }

    // SAFETY: a name the system gives
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).ok_or(BAD)?;
    let mut four = vec![0u16; w * h * 4];
    let layout = CGImageAlphaInfo::NoneSkipLast.0 | CGImageByteOrderInfo::Order16Little.0;
    // SAFETY: `four` has h rows of w pixels of four times 16 bits, and is not
    // touched or let go before the context is gone
    let context = unsafe { CGBitmapContextCreate(four.as_mut_ptr().cast(), w, h, 16, w * 8, Some(&space), layout) }.ok_or(BAD)?;
    let whole = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: w as f64, height: h as f64 } };
    // see-through parts lie on white
    CGContext::set_rgb_fill_color(Some(&context), 1.0, 1.0, 1.0, 1.0);
    CGContext::fill_rect(Some(&context), whole);
    CGContext::draw_image(Some(&context), whole, Some(&image));
    drop(context);
    Ok(Rgb { numbers: four.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(), space: Some(Space::DisplayP3) })
}

/// A picture of 16 bits a colour as a HEIC, by the system's encoder
pub(crate) fn written(rgb: &[u16], size: (u32, u32), icc: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    const BAD: &str = "the system cannot write this photo as HEIC";
    let (w, h) = (size.0 as usize, size.1 as usize);
    if rgb.len() != w * h * 3 { return Err("no such picture".into()); }
    let profile = CFData::from_bytes(icc);
    // SAFETY: a profile's bytes are one of the kinds it takes
    let space = unsafe { CGColorSpace::with_icc_data(Some(&profile)) }.ok_or(BAD)?;
    let mut four: Vec<u16> = rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], u16::MAX]).collect();
    let layout = CGImageAlphaInfo::NoneSkipLast.0 | CGImageByteOrderInfo::Order16Little.0;
    // SAFETY: `four` has h rows of w pixels of four times 16 bits, and is not
    // let go before the context and its image are gone
    let context = unsafe { CGBitmapContextCreate(four.as_mut_ptr().cast(), w, h, 16, w * 8, Some(&space), layout) }.ok_or(BAD)?;
    let image = CGBitmapContextCreateImage(Some(&context)).ok_or(BAD)?;
    let file = CFMutableData::new(None, 0).ok_or(BAD)?;
    let good = CFNumber::new_f64(f64::from(quality.clamp(1, 100)) / 100.0);
    // SAFETY: the one option is the system's own name for it with a number,
    // as it asks
    let done = unsafe {
        let options = CFDictionary::from_slices(&[kCGImageDestinationLossyCompressionQuality], &[&*good]);
        let to = CGImageDestination::with_data(&file, &CFString::from_static_str("public.heic"), 1, None).ok_or(BAD)?;
        to.add_image(&image, Some(options.as_opaque()));
        to.finalize()
    };
    drop((image, context));
    if done { Ok(file.to_vec()) } else { Err(BAD.into()) }
}
