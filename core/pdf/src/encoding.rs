//! Simple-font encodings (9.6.6, Annex D): a code (one byte) to the character it stands for, and glyph names
//! to Unicode. For reading text out of a page; drawing a glyph by its name is the font's business.
use crate::glyphnames::NAMES;

/// The base encodings a font may name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    Standard,
    WinAnsi,
    MacRoman,
}

// WinAnsi 0x80..=0x9f (code page 1252); 0 where it has none
const WIN_80: [u32; 32] = [
    0x20AC, 0, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152, 0, 0x17D, 0,
    0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0, 0x17E, 0x178,
];

// Mac OS Roman 0x80..=0xff
const MAC_80: [u32; 128] = [
    0xC4, 0xC5, 0xC7, 0xC9, 0xD1, 0xD6, 0xDC, 0xE1, 0xE0, 0xE2, 0xE4, 0xE3, 0xE5, 0xE7, 0xE9, 0xE8,
    0xEA, 0xEB, 0xED, 0xEC, 0xEE, 0xEF, 0xF1, 0xF3, 0xF2, 0xF4, 0xF6, 0xF5, 0xFA, 0xF9, 0xFB, 0xFC,
    0x2020, 0xB0, 0xA2, 0xA3, 0xA7, 0x2022, 0xB6, 0xDF, 0xAE, 0xA9, 0x2122, 0xB4, 0xA8, 0x2260, 0xC6, 0xD8,
    0x221E, 0xB1, 0x2264, 0x2265, 0xA5, 0xB5, 0x2202, 0x2211, 0x220F, 0x3C0, 0x222B, 0xAA, 0xBA, 0x2126, 0xE6, 0xF8,
    0xBF, 0xA1, 0xAC, 0x221A, 0x192, 0x2248, 0x2206, 0xAB, 0xBB, 0x2026, 0xA0, 0xC0, 0xC3, 0xD5, 0x152, 0x153,
    0x2013, 0x2014, 0x201C, 0x201D, 0x2018, 0x2019, 0xF7, 0x25CA, 0xFF, 0x178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02,
    0x2021, 0xB7, 0x201A, 0x201E, 0x2030, 0xC2, 0xCA, 0xC1, 0xCB, 0xC8, 0xCD, 0xCE, 0xCF, 0xCC, 0xD3, 0xD4,
    0xF8FF, 0xD2, 0xDA, 0xDB, 0xD9, 0x131, 0x2C6, 0x2DC, 0xAF, 0x2D8, 0x2D9, 0x2DA, 0xB8, 0x2DD, 0x2DB, 0x2C7,
];

fn standard_high(code: u8) -> u32 {
    match code {
        161 => 0xA1, 162 => 0xA2, 163 => 0xA3, 164 => 0x2044, 165 => 0xA5, 166 => 0x192, 167 => 0xA7, 168 => 0xA4,
        169 => 0x27, 170 => 0x201C, 171 => 0xAB, 172 => 0x2039, 173 => 0x203A, 174 => 0xFB01, 175 => 0xFB02,
        177 => 0x2013, 178 => 0x2020, 179 => 0x2021, 180 => 0xB7, 182 => 0xB6, 183 => 0x2022, 184 => 0x201A,
        185 => 0x201E, 186 => 0x201D, 187 => 0xBB, 188 => 0x2026, 189 => 0x2030, 191 => 0xBF,
        193 => 0x60, 194 => 0xB4, 195 => 0x2C6, 196 => 0x2DC, 197 => 0xAF, 198 => 0x2D8, 199 => 0x2D9, 200 => 0xA8,
        202 => 0x2DA, 203 => 0xB8, 205 => 0x2DD, 206 => 0x2DB, 207 => 0x2C7, 208 => 0x2014,
        225 => 0xC6, 227 => 0xAA, 232 => 0x141, 233 => 0xD8, 234 => 0x152, 235 => 0xBA,
        241 => 0xE6, 245 => 0x131, 248 => 0x142, 249 => 0xF8, 250 => 0x153, 251 => 0xDF,
        _ => 0,
    }
}

/// The character `code` stands for in a base encoding, or none
pub fn decode(base: Base, code: u8) -> Option<char> {
    let u = match code {
        0x20..=0x7e => {
            // the quotes differ in the standard encoding
            match (base, code) {
                (Base::Standard, 0x27) => 0x2019,
                (Base::Standard, 0x60) => 0x2018,
                _ => code as u32,
            }
        }
        0x80..=0x9f if base == Base::WinAnsi => WIN_80[(code - 0x80) as usize],
        0xa0..=0xff if base == Base::WinAnsi => if code == 0xa0 { 0x20 } else { code as u32 },
        0x80..=0xff if base == Base::MacRoman => MAC_80[(code - 0x80) as usize],
        0x80..=0xff if base == Base::Standard => standard_high(code),
        _ => 0,
    };
    (u != 0).then(|| char::from_u32(u)).flatten()
}

/// A glyph name for a character, from the standard set (the first that stands for it)
pub fn glyph_name(c: char) -> Option<&'static str> {
    NAMES.iter().find(|(_, u)| *u == c as u32).map(|(n, _)| *n)
}

/// A base encoding by its name (`/WinAnsiEncoding`, `/MacRomanEncoding`, `/StandardEncoding`)
pub fn base_named(name: &str) -> Option<Base> {
    match name {
        "WinAnsiEncoding" => Some(Base::WinAnsi),
        "MacRomanEncoding" => Some(Base::MacRoman),
        "StandardEncoding" => Some(Base::Standard),
        _ => None,
    }
}

/// The character a glyph name stands for: the names of the standard set, `uniXXXX`, `uXXXX` to `uXXXXXX`, and the
/// part before a `.` (`a.alt` is `a`)
pub fn glyph_unicode(name: &str) -> Option<char> {
    let name = name.split('.').next().unwrap_or(name);
    if let Ok(i) = NAMES.binary_search_by(|(n, _)| (*n).cmp(name)) {
        return char::from_u32(NAMES[i].1);
    }
    if let Some(h) = name.strip_prefix("uni").filter(|h| h.len() >= 4 && h.is_char_boundary(4)) {
        return u32::from_str_radix(&h[..4], 16).ok().and_then(char::from_u32);
    }
    if let Some(h) = name.strip_prefix('u').filter(|h| (4..=6).contains(&h.len())) {
        return u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
    }
    None
}
