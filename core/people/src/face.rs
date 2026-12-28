//! The name and picture a person shows to their friends
//! (docs/design/people.md, Names and pictures). Both are what they set
//! themself, and there is none until they do. A friend reads them as a
//! stranger wrote them: the picture is one small JPEG of one size, with nothing
//! in it but the picture, so no place or camera travels along and none unfolds
//! into something large.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};

/// Its width and its height
pub const SIDE: u16 = 96;
/// The longest picture, so that it and the longest name fit one item
pub const MOST_PICTURE: usize = 2700;
/// The longest name, in characters
pub const MOST_NAME: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Face {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// a JPEG as `picture` makes it, in base64
    #[serde(skip_serializing_if = "String::is_empty")]
    pub picture: String,
}

impl Face {
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.picture.is_empty()
    }
}

// what shows as nothing or turns the text around it
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// A name as it is kept: one line, nothing in it that cannot be seen
pub fn name(typed: &str) -> Result<String, String> {
    let words: String = typed.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    let name = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() > MOST_NAME {
        return Err(format!("A name has at most {MOST_NAME} characters."));
    }
    Ok(name)
}

/// The first of `tries` (JPEGs in base64, the best first) that fits, without
/// what a camera or a program wrote beside the picture
pub fn picture(tries: &[String]) -> Result<String, String> {
    let bare = |t: &String| bare(&STANDARD.decode(t).ok()?);
    tries.iter().filter_map(bare).find(|p| p.len() <= MOST_PICTURE).map(|p| STANDARD.encode(p)).ok_or_else(|| "That picture cannot be used.".into())
}

// A JPEG of SIDE by SIDE with only the parts that draw it. None for anything
// else
fn bare(p: &[u8]) -> Option<Vec<u8>> {
    let mut out = p.get(..2).filter(|s| *s == [0xff, 0xd8])?.to_vec();
    let (mut at, mut sized, mut drawn) = (2, false, false);
    loop {
        if *p.get(at)? != 0xff {
            return None;
        }
        let kind = *p.get(at + 1)?;
        if kind == 0xff {
            at += 1; // filling
            continue;
        }
        if kind == 0xd9 {
            out.extend_from_slice(&[0xff, 0xd9]);
            return drawn.then_some(out);
        }
        let len = usize::from(u16::from_be_bytes([*p.get(at + 2)?, *p.get(at + 3)?]));
        let mut end = at + 2 + len;
        let part = p.get(at + 4..end)?;
        match kind {
            // the frame, plain or progressive: its size is what is unfolded
            0xc0..=0xc2 => {
                let side = SIDE.to_be_bytes();
                let good = part.len() > 5 && part[0] == 8 && part[1..3] == side && part[3..5] == side && matches!(part[5], 1 | 3);
                if sized || !good {
                    return None;
                }
                sized = true;
            }
            // tables, and how often it can start again
            0xc4 | 0xdb | 0xdd => {}
            // what is drawn, up to the next part
            0xda if sized => {
                while !matches!(p.get(end..end + 2)?, [0xff, k] if *k != 0 && !(0xd0..=0xd7).contains(k)) {
                    end += 1;
                }
                drawn = true;
            }
            // said beside the picture: left out
            0xe0..=0xef | 0xfe => {
                at = end;
                continue;
            }
            _ => return None,
        }
        out.extend_from_slice(&p[at..end]);
        at = end;
    }
}

/// The text beside `Say::Face`
pub fn text(face: &Face) -> Result<Vec<u8>, String> {
    serde_json::to_vec(face).map_err(|e| e.to_string())
}

/// Read as a stranger wrote it: anything odd and none of it counts
pub fn parse(text: &[u8]) -> Option<Face> {
    let f: Face = serde_json::from_slice(text).ok()?;
    let named = name(&f.name).is_ok_and(|n| n == f.name);
    let pictured = f.picture.is_empty() || picture(std::slice::from_ref(&f.picture)).is_ok_and(|p| p == f.picture);
    (named && pictured).then_some(f)
}
