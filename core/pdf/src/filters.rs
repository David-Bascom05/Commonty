//! Stream filters (7.4): what turns a stream's bytes back into the data
//! they carry. Every one is bounded by the limits (`Limits::stream_bytes`
//! and `stream_ratio`), so a small file cannot ask for a large allocation.
//! A damaged stream gives what it decoded before the damage. Filters that
//! make pictures (DCT, JPX, CCITT, JBIG2) are not undone here: the chain
//! stops at them and says which, for the picture code.
use crate::cancel::Cancel;
use crate::error::{Error, Result};
use crate::limits::Limits;
use crate::object::{Dict, Name, Object};
use std::io::Read;

/// What a chain of filters gave
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub data: Vec<u8>,
    /// the first filter that makes a picture, with its parameters, when the
    /// chain reached one: `data` is what is left for it to read
    pub image: Option<(Name, Dict)>,
    /// the data ended early or was damaged: what is here is what could be read
    pub damaged: bool,
}

/// The filters of a stream dictionary, in the order they are undone: names
/// with their `/DecodeParms` (the entries of `/Filter` and `/DecodeParms`
/// already resolved by the caller, direct objects)
pub fn chain(dict: &Dict) -> Vec<(Name, Dict)> {
    let one_or_many = |o: Option<&Object>| -> Vec<Object> {
        match o {
            Some(Object::Array(a)) => a.clone(),
            Some(Object::Null) | None => vec![],
            Some(x) => vec![x.clone()],
        }
    };
    let filters = one_or_many(dict.get(&Name::new("Filter")).or_else(|| dict.get(&Name::new("F"))));
    let parms = one_or_many(dict.get(&Name::new("DecodeParms")).or_else(|| dict.get(&Name::new("DP"))));
    filters
        .into_iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let name = f.as_name()?.clone();
            let p = parms.get(i).and_then(|p| p.as_dict()).cloned().unwrap_or_default();
            Some((name, p))
        })
        .collect()
}

fn int(d: &Dict, key: &str, default: i64) -> i64 {
    d.get(&Name::new(key)).and_then(Object::as_i64).unwrap_or(default)
}

/// Undoes `chain` on `raw`
pub fn decode(raw: &[u8], chain: &[(Name, Dict)], limits: &Limits, cancel: &Cancel) -> Result<Decoded> {
    let mut data = raw.to_vec();
    let mut damaged = false;
    for (name, parms) in chain {
        cancel.check()?;
        let name = name.as_str().unwrap_or("");
        let cap = limits.stream_bytes.min(data.len().saturating_mul(limits.stream_ratio).max(1 << 16));
        match name {
            "FlateDecode" | "Fl" => {
                let (out, bad) = inflate(&data, cap)?;
                damaged |= bad;
                data = predict(out, parms, limits)?;
            }
            "LZWDecode" | "LZW" => {
                let (out, bad) = lzw(&data, int(parms, "EarlyChange", 1) != 0, cap)?;
                damaged |= bad;
                data = predict(out, parms, limits)?;
            }
            "ASCIIHexDecode" | "AHx" => data = ascii_hex(&data),
            "ASCII85Decode" | "A85" => {
                let (out, bad) = ascii85(&data, cap)?;
                damaged |= bad;
                data = out;
            }
            "RunLengthDecode" | "RL" => data = run_length(&data, cap)?,
            "Crypt" => {}
            "DCTDecode" | "DCT" | "JPXDecode" | "CCITTFaxDecode" | "CCF" | "JBIG2Decode" => {
                return Ok(Decoded { data, image: Some((Name::new(name), parms.clone())), damaged });
            }
            _ => return Err(Error::Unsupported("a stream filter this reader does not know")),
        }
    }
    Ok(Decoded { data, image: None, damaged })
}

fn read_capped(mut r: impl Read, cap: usize) -> Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut limited = (&mut r).take(cap as u64 + 1);
    let bad = limited.read_to_end(&mut out).is_err();
    if out.len() > cap {
        return Err(Error::Limit("a stream decodes to more than the limit"));
    }
    Ok((out, bad))
}

fn inflate(data: &[u8], cap: usize) -> Result<(Vec<u8>, bool)> {
    let (out, bad) = read_capped(flate2::read::ZlibDecoder::new(data), cap)?;
    if !out.is_empty() || data.is_empty() {
        return Ok((out, bad));
    }
    // no zlib header: raw deflate, as some writers leave it
    let (raw, bad2) = read_capped(flate2::read::DeflateDecoder::new(data), cap)?;
    if raw.is_empty() { Ok((out, bad)) } else { Ok((raw, bad2)) }
}

fn lzw(data: &[u8], early: bool, cap: usize) -> Result<(Vec<u8>, bool)> {
    use weezl::{decode::Decoder, BitOrder, LzwStatus};
    let mut dec = if early { Decoder::with_tiff_size_switch(BitOrder::Msb, 8) } else { Decoder::new(BitOrder::Msb, 8) };
    let mut out: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut input = data;
    loop {
        let r = dec.decode_bytes(input, &mut buf);
        input = &input[r.consumed_in..];
        out.extend_from_slice(&buf[..r.consumed_out]);
        if out.len() > cap {
            return Err(Error::Limit("a stream decodes to more than the limit"));
        }
        match r.status {
            Ok(LzwStatus::Done) => return Ok((out, false)),
            Ok(LzwStatus::NoProgress) => return Ok((out, true)),
            Ok(LzwStatus::Ok) => {
                if r.consumed_in == 0 && r.consumed_out == 0 {
                    return Ok((out, true));
                }
            }
            Err(_) => return Ok((out, true)),
        }
    }
}

fn ascii_hex(data: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    let mut half: Option<u8> = None;
    for &b in data {
        if b == b'>' {
            break;
        }
        let v = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => continue,
        };
        match half.take() {
            Some(h) => out.push(h * 16 + v),
            None => half = Some(v),
        }
    }
    if let Some(h) = half {
        out.push(h * 16);
    }
    out
}

fn ascii85(data: &[u8], cap: usize) -> Result<(Vec<u8>, bool)> {
    let mut out = vec![];
    let mut group = [0u32; 5];
    let mut n = 0;
    let mut bad = false;
    let mut i = 0;
    // an optional `<~`
    while data.get(i).is_some_and(|b| crate::lexer::is_space(*b)) { i += 1; }
    if data.get(i..i + 2) == Some(b"<~") { i += 2; }
    for &b in &data[i.min(data.len())..] {
        match b {
            b'~' => break,
            b'z' if n == 0 => out.extend_from_slice(&[0, 0, 0, 0]),
            b'!'..=b'u' => {
                group[n] = (b - b'!') as u32;
                n += 1;
                if n == 5 {
                    let v = group.iter().fold(0u64, |a, d| a * 85 + *d as u64);
                    out.extend_from_slice(&(v as u32).to_be_bytes());
                    n = 0;
                }
            }
            b if crate::lexer::is_space(b) => {}
            _ => bad = true,
        }
        if out.len() > cap {
            return Err(Error::Limit("a stream decodes to more than the limit"));
        }
    }
    if n > 1 {
        for g in group.iter_mut().skip(n) {
            *g = 84;
        }
        let v = group.iter().fold(0u64, |a, d| a * 85 + *d as u64);
        out.extend_from_slice(&(v as u32).to_be_bytes()[..n - 1]);
    }
    Ok((out, bad))
}

fn run_length(data: &[u8], cap: usize) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut i = 0;
    while let Some(&l) = data.get(i) {
        i += 1;
        match l {
            128 => break,
            0..=127 => {
                let n = l as usize + 1;
                out.extend_from_slice(data.get(i..(i + n).min(data.len())).unwrap_or(&[]));
                i += n;
            }
            _ => {
                let n = 257 - l as usize;
                if let Some(&b) = data.get(i) {
                    out.extend(std::iter::repeat_n(b, n));
                }
                i += 1;
            }
        }
        if out.len() > cap {
            return Err(Error::Limit("a stream decodes to more than the limit"));
        }
    }
    Ok(out)
}

// Predictors (7.4.4.4): the PNG filters of rows, and TIFF's difference of neighbours
fn predict(data: Vec<u8>, parms: &Dict, limits: &Limits) -> Result<Vec<u8>> {
    let predictor = int(parms, "Predictor", 1);
    if predictor < 2 {
        return Ok(data);
    }
    let colors = int(parms, "Colors", 1).clamp(1, 32) as usize;
    let bpc = int(parms, "BitsPerComponent", 8);
    let columns = int(parms, "Columns", 1).clamp(1, 1 << 24) as usize;
    if !matches!(bpc, 1 | 2 | 4 | 8 | 16) {
        return Err(Error::Unsupported("a predictor with these bits per component"));
    }
    let bits_per_pixel = colors * bpc as usize;
    let row = (columns * bits_per_pixel).div_ceil(8);
    let bpp = bits_per_pixel.div_ceil(8).max(1);
    if row == 0 || row > limits.stream_bytes {
        return Err(Error::Limit("a predictor row"));
    }
    if predictor == 2 {
        // TIFF: each sample is the difference from the one before it in its row (8 and 16 bits; others left)
        let mut data = data;
        if bpc == 8 {
            for r in data.chunks_mut(row) {
                for i in colors..r.len() {
                    r[i] = r[i].wrapping_add(r[i - colors]);
                }
            }
        } else if bpc == 16 {
            for r in data.chunks_mut(row) {
                let mut i = colors * 2;
                while i + 1 < r.len() {
                    let prev = u16::from_be_bytes([r[i - colors * 2], r[i - colors * 2 + 1]]);
                    let cur = u16::from_be_bytes([r[i], r[i + 1]]).wrapping_add(prev);
                    r[i..i + 2].copy_from_slice(&cur.to_be_bytes());
                    i += 2;
                }
            }
        }
        return Ok(data);
    }
    // PNG: a filter byte at the start of every row
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut prev = vec![0u8; row];
    for chunk in data.chunks(row + 1) {
        let kind = chunk[0];
        let mut cur: Vec<u8> = chunk[1..].to_vec();
        cur.resize(row, 0);
        for i in 0..row {
            let a = if i >= bpp { cur[i - bpp] as i32 } else { 0 };
            let b = prev[i] as i32;
            let c = if i >= bpp { prev[i - bpp] as i32 } else { 0 };
            let add = match kind {
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
                }
                _ => 0,
            };
            cur[i] = cur[i].wrapping_add(add as u8);
        }
        out.extend_from_slice(&cur);
        prev = cur;
    }
    Ok(out)
}
