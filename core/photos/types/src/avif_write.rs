//! AVIF written: 10 bits, a colour for every four pixels, which is what every
//! program that reads AVIF reads. The pixels are coded by heifer-av1-enc, and
//! its boxes are made here (ISO 14496-12, 23008-12 and AV1's own).
use crate::by_rows;
use crate::profile::Space;
use heifer_av1_enc::encoder::{encode_image, EncoderConfig, Planes};

// H.273's numbers: nothing said, as the profile says it, and Rec. 601's
// matrix, which takes brightness and colour out of any red, green and blue
const CODES: (u8, u8, u8) = (2, 2, 6);

/// `rgb`'s 16 bit numbers are `space`'s own. Quality 1 to 100.
pub(crate) fn written(rgb: &[u16], w: usize, h: usize, space: Space, quality: u8) -> Result<Vec<u8>, String> {
    let ours = |w: usize| u32::try_from(w).ok().filter(|w| *w <= 1 << 16).ok_or("too large for an AVIF");
    let (wide, high) = (ours(w)?, ours(h)?);
    let ten = |v: f32| (v * 1023.0 + 0.5).clamp(0.0, 1023.0) as u16;
    // brightness, and what is left of blue and of red without it
    let at = |x: usize, y: usize| {
        let [r, g, b] = std::array::from_fn(|i| f32::from(rgb[(y.min(h - 1) * w + x.min(w - 1)) * 3 + i]) / 65535.0);
        let y = 0.299 * r + 0.587 * g + 0.114 * b;
        [y, (b - y) / 1.772, (r - y) / 1.402]
    };
    let mut light = vec![0u16; w * h];
    by_rows(&mut light, w, |y, line| for (x, o) in line.iter_mut().enumerate() { *o = ten(at(x, y as usize)[0]); });
    let (half, low) = (w.div_ceil(2), h.div_ceil(2));
    let colour = |i: usize| {
        let mut out = vec![0u16; half * low];
        by_rows(&mut out, half, |y, line| for (x, o) in line.iter_mut().enumerate() {
            let (x, y) = (x * 2, y as usize * 2);
            *o = ten((at(x, y)[i] + at(x + 1, y)[i] + at(x, y + 1)[i] + at(x + 1, y + 1)[i]) / 4.0 + 512.0 / 1023.0);
        });
        out
    };
    let (blue, red) = (colour(1), colour(2));
    let step = (255 * (100 - u32::from(quality.clamp(1, 100))) / 100).max(1) as u8;
    let config = EncoderConfig::default().with_base_q_idx(step).with_full_range(true).with_colour(CODES);
    let coded = encode_image(wide, high, Planes { y: &light, chroma: Some((&blue, &red)), bit_depth: 10 }, &config).map_err(|e| e.to_string())?;

    let (p, t, m) = CODES;
    let size = [&[0; 4][..], &wide.to_be_bytes(), &high.to_be_bytes()].concat();
    // AV1's own head: 10 bits, colours at half the width and height
    let head = [&[0x81, coded.profile << 5 | coded.level_idx & 31, 0x4c, 0][..], &coded.sequence_header].concat();
    let props = [
        boxed(b"ispe", &size),
        boxed(b"pixi", &[0, 0, 0, 0, 3, 10, 10, 10]),
        boxed(b"av1C", &head),
        boxed(b"colr", &[&b"prof"[..], &space.icc()?].concat()),
        boxed(b"colr", &[b'n', b'c', b'l', b'x', 0, p, 0, t, 0, m, 0x80]),
    ];
    // picture 1 has all five of them; the third is one a reader has to know
    let has = [0u8, 0, 0, 0, 0, 0, 0, 1, 0, 1, 5, 1, 2, 0x83, 4, 5];
    let meta = |at: u32| -> Vec<u8> {
        let place = [&[0u8, 0, 0, 0, 0x44, 0, 0, 1, 0, 1, 0, 0, 0, 1][..], &at.to_be_bytes(), &(coded.data.len() as u32).to_be_bytes()].concat();
        boxed(b"meta", &[
            &[0; 4][..],
            &boxed(b"hdlr", b"\0\0\0\0\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0"),
            &boxed(b"pitm", &[0, 0, 0, 0, 0, 1]),
            &boxed(b"iloc", &place),
            &boxed(b"iinf", &[&[0u8, 0, 0, 0, 0, 1][..], &boxed(b"infe", b"\x02\0\0\0\0\x01\0\0av01\0")].concat()),
            &boxed(b"iprp", &[boxed(b"ipco", &props.concat()), boxed(b"ipma", &has)].concat()),
        ].concat())
    };
    let kind = boxed(b"ftyp", b"avif\0\0\0\0avifmif1miaf");
    let at = kind.len() + meta(0).len() + 8;
    Ok([kind, meta(u32::try_from(at).map_err(|_| "too large for an AVIF")?), boxed(b"mdat", &coded.data)].concat())
}

fn boxed(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [&(data.len() as u32 + 8).to_be_bytes()[..], name, data].concat()
}
