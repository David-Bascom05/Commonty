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

/// The glyphs a CFF program holds, by its CharStrings INDEX
pub fn glyph_count(cff: &[u8]) -> Option<usize> {
    let hdr = *cff.get(2)? as usize;
    let (_, _, after_names) = index(cff, hdr)?;
    let (n, top_start, after_top) = index(cff, after_names)?;
    if n == 0 {
        return None;
    }
    // the first Top DICT is the data up to its second offset
    let off_size = *cff.get(after_names + 2)? as usize;
    let data = after_names + 3 + (n + 1) * off_size - 1;
    let second = cff.get(after_names + 3 + off_size..after_names + 3 + 2 * off_size)?.iter().fold(0usize, |a, x| (a << 8) | *x as usize);
    let dict = cff.get(top_start..(data + second).min(after_top))?;
    let at = charstrings_at(dict)?;
    index(cff, at).map(|(count, _, _)| count)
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
    head.extend_from_slice(&1000u16.to_be_bytes());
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
