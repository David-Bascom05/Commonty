//! A bare CFF font program (FontFile3, /Type1C) wrapped in the least OpenType file that `ttf-parser` takes
//! (the program itself, a `head`, a `hhea` and a `maxp`), so that its charstrings are drawn by the reader we already
//! have and not by one of our own. Names come from the CFF charset.

fn be16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]) as usize)
}

// an INDEX at `at`: its count, the start of its data, and the byte after it
fn index(b: &[u8], at: usize) -> Option<(usize, usize, usize)> {
    let count = be16(b, at)?;
    if count == 0 {
        return Some((0, at + 2, at + 2));
    }
    let off_size = *b.get(at + 2)? as usize;
    if !(1..=4).contains(&off_size) {
        return None;
    }
    let off = |i: usize| -> Option<usize> {
        let s = b.get(at + 3 + i * off_size..at + 3 + (i + 1) * off_size)?;
        Some(s.iter().fold(0usize, |a, x| (a << 8) | *x as usize))
    };
    let data = at + 3 + (count + 1) * off_size - 1;
    Some((count, data + off(0)?, data + off(count)?))
}

// the CharStrings offset (operator 17) of the first Top DICT
fn charstrings_at(dict: &[u8]) -> Option<usize> {
    let mut stack: Vec<i64> = vec![];
    let mut i = 0;
    while i < dict.len() {
        let b0 = dict[i] as i64;
        match b0 {
            0..=21 => {
                if b0 == 17 {
                    return stack.last().and_then(|v| usize::try_from(*v).ok());
                }
                i += if b0 == 12 { 2 } else { 1 };
                stack.clear();
            }
            28 => { stack.push(i16::from_be_bytes([*dict.get(i + 1)?, *dict.get(i + 2)?]) as i64); i += 3 }
            29 => { stack.push(i32::from_be_bytes([*dict.get(i + 1)?, *dict.get(i + 2)?, *dict.get(i + 3)?, *dict.get(i + 4)?]) as i64); i += 5 }
            30 => {
                // a real number: nibbles until one is 0xf
                i += 1;
                while i < dict.len() {
                    let b = dict[i];
                    i += 1;
                    if b & 0xf == 0xf || b >> 4 == 0xf {
                        break;
                    }
                }
                stack.push(0);
            }
            32..=246 => { stack.push(b0 - 139); i += 1 }
            247..=250 => { stack.push((b0 - 247) * 256 + *dict.get(i + 1)? as i64 + 108); i += 2 }
            251..=254 => { stack.push(-(b0 - 251) * 256 - *dict.get(i + 1)? as i64 - 108); i += 2 }
            _ => return None,
        }
    }
    None
}

// the first Top DICT: the data up to its second offset
fn top_dict(cff: &[u8]) -> Option<&[u8]> {
    let hdr = *cff.get(2)? as usize;
    let (_, _, after_names) = index(cff, hdr)?;
    let (n, top_start, after_top) = index(cff, after_names)?;
    if n == 0 {
        return None;
    }
    let off_size = *cff.get(after_names + 2)? as usize;
    let data = after_names + 3 + (n + 1) * off_size - 1;
    let second = cff.get(after_names + 3 + off_size..after_names + 3 + 2 * off_size)?.iter().fold(0usize, |a, x| (a << 8) | *x as usize);
    cff.get(top_start..(data + second).min(after_top))
}

/// The glyphs a CFF program holds, by its CharStrings INDEX
pub fn glyph_count(cff: &[u8]) -> Option<usize> {
    let dict = top_dict(cff)?;
    let at = charstrings_at(dict)?;
    index(cff, at).map(|(count, _, _)| count)
}

// a real number's text (nibbles) as a value
fn real(dict: &[u8], at: usize) -> Option<(f64, usize)> {
    let mut text = String::new();
    let mut i = at + 1;
    while i < dict.len() {
        let b = dict[i];
        i += 1;
        for nib in [b >> 4, b & 0xf] {
            match nib {
                0..=9 => text.push((b'0' + nib) as char),
                0xa => text.push('.'),
                0xb => text.push('e'),
                0xc => text.push_str("e-"),
                0xe => text.push('-'),
                0xf => return text.parse().ok().map(|v| (v, i)),
                _ => {}
            }
        }
    }
    None
}

/// Glyph units to the em: the other way round of the first number of the Top DICT's FontMatrix (12 7), 1000 when
/// it has none or one that is not a plain scale
pub fn units_per_em(cff: &[u8]) -> u16 {
    let Some(dict) = top_dict(cff) else { return 1000 };
    let (mut nums, mut i): (Vec<f64>, usize) = (vec![], 0);
    while i < dict.len() {
        let b0 = dict[i] as i64;
        match b0 {
            12 => {
                if dict.get(i + 1) == Some(&7) {
                    return match nums.first() {
                        Some(m) if *m > 1.0 / 16384.0 && *m < 1.0 / 16.0 => (1.0 / m).round() as u16,
                        _ => 1000,
                    };
                }
                nums.clear();
                i += 2;
            }
            0..=21 => { nums.clear(); i += 1 }
            28 => { nums.push(i16::from_be_bytes([dict.get(i + 1).copied().unwrap_or(0), dict.get(i + 2).copied().unwrap_or(0)]) as f64); i += 3 }
            29 => { nums.push(i32::from_be_bytes([dict.get(i + 1).copied().unwrap_or(0), dict.get(i + 2).copied().unwrap_or(0), dict.get(i + 3).copied().unwrap_or(0), dict.get(i + 4).copied().unwrap_or(0)]) as f64); i += 5 }
            30 => match real(dict, i) { Some((v, next)) => { nums.push(v); i = next } None => return 1000 },
            32..=246 => { nums.push((b0 - 139) as f64); i += 1 }
            247..=250 => { nums.push(((b0 - 247) * 256 + dict.get(i + 1).copied().unwrap_or(0) as i64 + 108) as f64); i += 2 }
            251..=254 => { nums.push((-(b0 - 251) * 256 - dict.get(i + 1).copied().unwrap_or(0) as i64 - 108) as f64); i += 2 }
            _ => return 1000,
        }
    }
    1000
}

/// An OpenType file around `cff`, or none when it is not a CFF program
pub fn wrap(cff: &[u8]) -> Option<Vec<u8>> {
    if cff.first() != Some(&1) {
        return None;
    }
    let glyphs = glyph_count(cff)?.min(65535) as u16;
    let mut head = Vec::with_capacity(54);
    head.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    head.extend_from_slice(&[0; 4]);
    head.extend_from_slice(&[0; 4]);
    head.extend_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head.extend_from_slice(&0u16.to_be_bytes());
    head.extend_from_slice(&units_per_em(cff).to_be_bytes());
    head.extend_from_slice(&[0; 16]);
    head.extend_from_slice(&[0; 8]);
    head.extend_from_slice(&0u16.to_be_bytes());
    head.extend_from_slice(&8u16.to_be_bytes());
    head.extend_from_slice(&2i16.to_be_bytes());
    head.extend_from_slice(&0i16.to_be_bytes());
    head.extend_from_slice(&0i16.to_be_bytes());
    // the horizontal header: no metrics of its own (advances come from the PDF's widths)
    let mut hhea = 0x0001_0000u32.to_be_bytes().to_vec();
    hhea.extend_from_slice(&[0; 32]);
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend_from_slice(&glyphs.to_be_bytes());
    let tables: [(&[u8; 4], &[u8]); 4] = [(b"CFF ", cff), (b"head", &head), (b"hhea", &hhea), (b"maxp", &maxp)];
    let mut out = Vec::new();
    out.extend_from_slice(b"OTTO");
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&64u16.to_be_bytes());
    out.extend_from_slice(&2u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    let mut at = 12 + 16 * tables.len();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        at += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // a CFF with a name and a Top DICT of `dict` (and no more: only the header's INDEXes are read)
    fn with_top_dict(dict: &[u8]) -> Vec<u8> {
        let mut f = vec![1, 0, 4, 1, 0, 1, 1, 1, 2, b'A', 0, 1, 1, 1];
        f.push(1 + dict.len() as u8);
        f.extend_from_slice(dict);
        f
    }

    #[test]
    fn the_font_matrix_of_the_top_dict_sets_the_units_to_the_em() {
        // 0.0005 as a real (30, nibbles 0 . 0 0 0 5 f), then 0 0 0.0005 0 0, then FontMatrix (12 7)
        let half_milli = [30u8, 0x0a, 0x00, 0x05, 0xff];
        let mut d = vec![];
        for n in [Some(half_milli), None, None, Some(half_milli), None, None] {
            match n { Some(r) => d.extend_from_slice(&r), None => d.push(139) }
        }
        d.extend_from_slice(&[12, 7]);
        assert_eq!(units_per_em(&with_top_dict(&d)), 2000);
        // none, or one that is no plain scale: 1000
        assert_eq!(units_per_em(&with_top_dict(&[139, 15])), 1000);
        assert_eq!(units_per_em(&with_top_dict(&[139, 139, 139, 139, 139, 139, 12, 7])), 1000);
        assert_eq!(units_per_em(&[]), 1000);
    }
}
