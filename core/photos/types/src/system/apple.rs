//! macOS and iOS: ImageIO, which gives the picture in its colours, drawn here
//! in Display P3, which holds all an iPhone's camera writes.
use crate::heic::{plain, Rgb};
use crate::heif::Heif;
use crate::Space;
use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{kCGColorSpaceDisplayP3, CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo};
use objc2_image_io::CGImageSource;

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
