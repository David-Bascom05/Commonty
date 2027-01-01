//! Android 11 and later: its own decoder of pictures (AImageDecoder). It is
//! looked for when it is needed, as the app runs on Android 9 as well, where a
//! HEIC keeps the picture the phone made of it.
use crate::heic::{half, plain, Rgb};
use crate::heif::Heif;
use crate::Space;
use std::ffi::{c_char, c_int, c_void, CStr};

const DISPLAY_P3: i32 = 143_261_696;
const FOUR_HALF_FLOATS: i32 = 9;
const NOW: c_int = 2;

unsafe extern "C" {
    fn dlopen(name: *const c_char, how: c_int) -> *mut c_void;
    fn dlsym(of: *mut c_void, name: *const c_char) -> *mut c_void;
}

pub(crate) fn picture(file: &[u8], _: &Heif, size: (u32, u32)) -> Result<Rgb, String> {
    const BAD: &str = "the system cannot read this HEIC photo";
    // let go on every way out
    struct Decoder(*mut c_void, unsafe extern "C" fn(*mut c_void));
    impl Drop for Decoder {
        // SAFETY: made by the library and not let go before
        fn drop(&mut self) { unsafe { (self.1)(self.0) } }
    }
    let file = plain(file, size);
    let (w, h) = (size.0 as usize, size.1 as usize);
    // SAFETY: each function is taken under the name and with the arguments the
    // NDK's imagedecoder.h gives it. The decoder reads `file`, which outlives
    // it, and writes `stride * h` bytes at most, which `out` has.
    unsafe {
        let library = dlopen(c"libjnigraphics.so".as_ptr(), NOW);
        if library.is_null() { return Err(BAD.into()); }
        let find = |name: &CStr| Some(dlsym(library, name.as_ptr())).filter(|f| !f.is_null()).ok_or("a HEIC photo: it needs Android 11");
        type Two = unsafe extern "C" fn(*mut c_void, i32) -> c_int;
        type Size = unsafe extern "C" fn(*const c_void) -> i32;
        let create: unsafe extern "C" fn(*const c_void, usize, *mut *mut c_void) -> c_int = std::mem::transmute(find(c"AImageDecoder_createFromBuffer")?);
        let delete: unsafe extern "C" fn(*mut c_void) = std::mem::transmute(find(c"AImageDecoder_delete")?);
        let set_format: Two = std::mem::transmute(find(c"AImageDecoder_setAndroidBitmapFormat")?);
        let set_space: Two = std::mem::transmute(find(c"AImageDecoder_setDataSpace")?);
        let head: unsafe extern "C" fn(*const c_void) -> *const c_void = std::mem::transmute(find(c"AImageDecoder_getHeaderInfo")?);
        let wide: Size = std::mem::transmute(find(c"AImageDecoderHeaderInfo_getWidth")?);
        let high: Size = std::mem::transmute(find(c"AImageDecoderHeaderInfo_getHeight")?);
        let least: unsafe extern "C" fn(*mut c_void) -> usize = std::mem::transmute(find(c"AImageDecoder_getMinimumStride")?);
        let decode: unsafe extern "C" fn(*mut c_void, *mut c_void, usize, usize) -> c_int = std::mem::transmute(find(c"AImageDecoder_decodeImage")?);

        let mut decoder = std::ptr::null_mut();
        if create(file.as_ptr().cast(), file.len(), &mut decoder) != 0 || decoder.is_null() { return Err(BAD.into()); }
        let decoder = Decoder(decoder, delete);
        let info = head(decoder.0);
        if (wide(info), high(info)) != (size.0 as i32, size.1 as i32) { return Err("a picture that is not the size it says".into()); }
        if set_format(decoder.0, FOUR_HALF_FLOATS) != 0 || set_space(decoder.0, DISPLAY_P3) != 0 { return Err(BAD.into()); }
        let stride = w * 8;
        if least(decoder.0) != stride { return Err(BAD.into()); }
        let mut out = vec![0u16; w * h * 4];
        if decode(decoder.0, out.as_mut_ptr().cast(), stride, out.len() * 2) != 0 { return Err(BAD.into()); }
        let numbers = out.chunks_exact(4).flat_map(|p| {
            // see-through parts lie on white: its colours are weakened already
            let clear = 1.0 - half(p[3]).clamp(0.0, 1.0);
            [p[0], p[1], p[2]].map(|v| ((half(v) + clear).clamp(0.0, 1.0) * 65535.0 + 0.5) as u16)
        }).collect();
        Ok(Rgb { numbers, space: Some(Space::DisplayP3) })
    }
}
