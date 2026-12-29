//! A package's files, by its directory, unpacked no further than allowed: the
//! sizes it states are its own word, so what comes out is counted
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::io::{BufReader, Read};

/// files in one package, and all it may unpack to
const FILES: usize = 10_000;
const OPEN: u64 = 512 << 20;
/// tags inside one another
const DEEP: usize = 256;

pub(crate) struct Zip<'a> {
    b: &'a [u8],
    files: HashMap<String, (u16, usize, usize)>,
    left: u64,
}

// (added with care: on a small phone a place is 32 bits)
fn u16_at(b: &[u8], at: usize, plus: usize) -> Option<usize> {
    let at = at.checked_add(plus)?;
    b.get(at..at.checked_add(2)?).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize)
}
fn u32_at(b: &[u8], at: usize, plus: usize) -> Option<usize> {
    let at = at.checked_add(plus)?;
    b.get(at..at.checked_add(4)?).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
}
fn name_of(s: &str) -> String {
    s.replace('\\', "/").trim_start_matches('/').to_lowercase()
}

impl<'a> Zip<'a> {
    pub(crate) fn open(b: &'a [u8]) -> Option<Zip<'a>> {
        let last = b.len().checked_sub(22)?;
        let end = (last.saturating_sub(65_535)..=last).rev().find(|at| b[*at..].starts_with(b"PK\x05\x06"))?;
        let (n, mut at) = (u16_at(b, end, 10)?, u32_at(b, end, 16)?);
        if n > FILES {
            return None;
        }
        let mut files = HashMap::new();
        for _ in 0..n {
            if u32_at(b, at, 0)? != 0x0201_4b50 {
                return None;
            }
            let (long, more, said) = (u16_at(b, at, 28)?, u16_at(b, at, 30)?, u16_at(b, at, 32)?);
            let name = name_of(&String::from_utf8_lossy(b.get(at.checked_add(46)?..at.checked_add(46 + long)?)?));
            // one locked with a password is not there
            if u16_at(b, at, 8)? & 1 == 0 {
                files.insert(name, (u16_at(b, at, 10)? as u16, u32_at(b, at, 20)?, u32_at(b, at, 42)?));
            }
            at = at.checked_add(46 + long + more + said)?;
        }
        Some(Zip { b, files, left: OPEN })
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.files.contains_key(&name_of(name))
    }

    /// Every tag and text of one of its files, in order; `each` stops it with false
    pub(crate) fn xml(&mut self, name: &str, each: &mut dyn FnMut(Piece) -> bool) -> Option<()> {
        let (how, packed, at) = *self.files.get(&name_of(name))?;
        if u32_at(self.b, at, 0)? != 0x0403_4b50 {
            return None;
        }
        let from = at.checked_add(30 + u16_at(self.b, at, 26)? + u16_at(self.b, at, 28)?)?;
        let data = self.b.get(from..from.checked_add(packed)?)?;
        let raw: Box<dyn Read + '_> = match how {
            0 => Box::new(data),
            8 => Box::new(flate2::read::DeflateDecoder::new(data)),
            _ => return None,
        };
        let mut counted = BufReader::with_capacity(64 << 10, raw.take(self.left));
        let done = pieces(&mut counted, each);
        self.left = counted.get_ref().limit();
        if self.left == 0 { None } else { done }
    }
}

pub(crate) enum Piece<'p, 'b> {
    Open(&'p str, &'p BytesStart<'b>),
    Close(&'p str),
    Text(&'p str),
}

/// A tag's or an attribute's name without what stands before its colon
fn own(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

pub(crate) fn attr(tag: &BytesStart, key: &str) -> Option<String> {
    tag.attributes().flatten().find(|a| own(a.key.as_ref()) == key)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.to_string()))
}

fn pieces(from: &mut dyn std::io::BufRead, each: &mut dyn FnMut(Piece) -> bool) -> Option<()> {
    let mut r = quick_xml::Reader::from_reader(from);
    r.config_mut().trim_text_start = false;
    r.config_mut().trim_text_end = false;
    let (mut buf, mut deep) = (Vec::new(), 0);
    loop {
        buf.clear();
        let on = match r.read_event_into(&mut buf).ok()? {
            Event::Start(e) => {
                deep += 1;
                if deep > DEEP {
                    return None;
                }
                each(Piece::Open(own(e.name().as_ref()), &e))
            }
            Event::Empty(e) => each(Piece::Open(own(e.name().as_ref()), &e)) && each(Piece::Close(own(e.name().as_ref()))),
            Event::End(e) => {
                deep = deep.saturating_sub(1);
                each(Piece::Close(own(e.name().as_ref())))
            }
            Event::Text(t) => each(Piece::Text(&t.xml10_content())),
            Event::CData(c) => each(Piece::Text(&c)),
            Event::GeneralRef(g) => match g.resolve_char_ref() {
                Ok(Some(c)) => each(Piece::Text(c.encode_utf8(&mut [0; 4]))),
                // the five XML has; none of a file's own, so none can grow
                _ => match &*g {
                    "lt" => each(Piece::Text("<")),
                    "gt" => each(Piece::Text(">")),
                    "amp" => each(Piece::Text("&")),
                    "quot" => each(Piece::Text("\"")),
                    "apos" => each(Piece::Text("'")),
                    _ => true,
                },
            },
            Event::Eof => return Some(()),
            _ => true,
        };
        if !on {
            return Some(());
        }
    }
}

/// A package's links from one of its files: by id, the file each names
pub(crate) fn links(zip: &mut Zip, of: &str) -> HashMap<String, String> {
    let (dir, file) = of.rsplit_once('/').unwrap_or(("", of));
    let mut out = HashMap::new();
    let _ = zip.xml(&format!("{dir}/_rels/{file}.rels"), &mut |p| {
        if let Piece::Open("Relationship", t) = p {
            if attr(t, "TargetMode").as_deref() != Some("External") {
                if let (Some(id), Some(to)) = (attr(t, "Id"), attr(t, "Target")) {
                    out.insert(id, if to.starts_with('/') || dir.is_empty() { to } else { format!("{dir}/{to}") });
                }
            }
        }
        true
    });
    out
}
