//! Windows: its imaging parts (WIC), with the HEIF and HEVC extensions of its
//! store. Without them no decoder is there, and the photo is not read. The
//! numbers are the file's own.
use crate::heic::{plain, Rgb};
use crate::heif::Heif;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat48bppRGB, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

pub(crate) fn picture(file: &[u8], _: &Heif, size: (u32, u32)) -> Result<Rgb, String> {
    let file = plain(file, size);
    // a thread of its own: the caller's may have COM set up in another way
    let numbers = std::thread::scope(|s| s.spawn(|| {
        // SAFETY: undone below, on the same thread, after all that was made with it is gone
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(|e| e.message())?;
        let made = made(&file, size).map_err(|e| format!("Windows cannot read this HEIC photo: {}", e.message()));
        // SAFETY: as above
        unsafe { CoUninitialize() };
        made
    }).join()).map_err(|_| "a file that cannot be read")??;
    Ok(Rgb { numbers, space: None })
}

fn made(file: &[u8], (w, h): (u32, u32)) -> windows::core::Result<Vec<u16>> {
    // SAFETY: calls of COM as it documents them. `file` outlives the stream
    // over it, and the bytes written are `bytes`' own, whose length is told.
    unsafe {
        let all: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = all.CreateStream()?;
        stream.InitializeFromMemory(file)?;
        let frame = all.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let as_rgb = all.CreateFormatConverter()?;
        as_rgb.Initialize(&frame, &GUID_WICPixelFormat48bppRGB, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut wide, mut high) = (0, 0);
        as_rgb.GetSize(&mut wide, &mut high)?;
        // none: refused by its length (heic.rs)
        if (wide, high) != (w, h) { return Ok(Vec::new()); }
        let row = w as usize * 6;
        let mut numbers = vec![0u16; w as usize * h as usize * 3];
        let mut bytes = vec![0u8; row * 256];
        // in parts: a length is 32 bits there
        for (n, part) in numbers.chunks_mut(row / 2 * 256).enumerate() {
            let bytes = &mut bytes[..part.len() * 2];
            let at = windows::Win32::Graphics::Imaging::WICRect { X: 0, Y: n as i32 * 256, Width: w as i32, Height: (part.len() * 2 / row) as i32 };
            as_rgb.CopyPixels(&at, row as u32, bytes)?;
            for (to, from) in part.iter_mut().zip(bytes.chunks_exact(2)) { *to = u16::from_le_bytes([from[0], from[1]]); }
        }
        Ok(numbers)
    }
}
