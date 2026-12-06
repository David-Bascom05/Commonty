//! Frames on the socket or pipe: one byte for the kind, four for the length,
//! then the bytes. JSON requests and answers; data in pieces of at most 1 MB,
//! ended by an end frame
use crate::proto::{Answer, MOST_DATA_FRAME, MOST_JSON};
use serde::Serialize;
use std::io::{self, Read, Write};

const JSON: u8 = b'J';
const DATA: u8 = b'D';
const END: u8 = b'E';

#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    Json(Vec<u8>),
    Data(Vec<u8>),
    End,
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

fn put(w: &mut dyn Write, kind: u8, bytes: &[u8]) -> io::Result<()> {
    let mut head = [0u8; 5];
    head[0] = kind;
    head[1..].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
    w.write_all(&head)?;
    w.write_all(bytes)
}

pub fn write_json(w: &mut dyn Write, v: &impl Serialize) -> io::Result<()> {
    let b = serde_json::to_vec(v).map_err(|e| bad(&e.to_string()))?;
    if b.len() > MOST_JSON * 64 {
        return Err(bad("an answer too large"));
    }
    put(w, JSON, &b)?;
    w.flush()
}

pub fn answer(w: &mut dyn Write, a: &Answer) -> io::Result<()> {
    write_json(w, a)
}

/// Read one frame. `most_json` bounds a JSON frame (the app holds requests
/// to 256 KB; the command takes larger answers)
pub fn read(r: &mut dyn Read, most_json: usize) -> io::Result<Frame> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    let most = match head[0] {
        JSON => most_json,
        DATA => MOST_DATA_FRAME,
        END => 0,
        _ => return Err(bad("not a frame")),
    };
    if len > most {
        return Err(bad("a frame too large"));
    }
    let mut b = vec![0u8; len];
    r.read_exact(&mut b)?;
    Ok(match head[0] {
        JSON => Frame::Json(b),
        DATA => Frame::Data(b),
        _ => Frame::End,
    })
}

pub fn read_answer(r: &mut dyn Read) -> io::Result<Answer> {
    match read(r, MOST_JSON * 64)? {
        Frame::Json(b) => serde_json::from_slice(&b).map_err(|_| bad("not an answer")),
        _ => Err(bad("data where an answer was due")),
    }
}

/// Everything `from` holds, as data frames, then the end
pub fn send_data(w: &mut dyn Write, from: &mut dyn Read) -> io::Result<u64> {
    let mut buf = vec![0u8; MOST_DATA_FRAME];
    let mut total = 0u64;
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        put(w, DATA, &buf[..n])?;
        total += n as u64;
    }
    put(w, END, &[])?;
    w.flush()?;
    Ok(total)
}

/// Data frames into `to` until the end, refused past `most` bytes
pub fn take_data(r: &mut dyn Read, to: &mut dyn Write, most: u64) -> io::Result<u64> {
    let mut total = 0u64;
    loop {
        match read(r, 0)? {
            Frame::Data(b) => {
                total += b.len() as u64;
                if total > most {
                    return Err(bad("more bytes than were said"));
                }
                to.write_all(&b)?;
            }
            Frame::End => return Ok(total),
            Frame::Json(_) => return Err(bad("a request where data was due")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_limits_hold() {
        let mut buf = Vec::new();
        write_json(&mut buf, &serde_json::json!({ "do": "git.repos" })).unwrap();
        send_data(&mut buf, &mut &b"hello world"[..]).unwrap();
        let mut r = &buf[..];
        assert!(matches!(read(&mut r, 100).unwrap(), Frame::Json(_)));
        let mut out = Vec::new();
        assert_eq!(take_data(&mut r, &mut out, 11).unwrap(), 11);
        assert_eq!(out, b"hello world");

        let mut r = &buf[..];
        let _ = read(&mut r, 100).unwrap();
        assert!(take_data(&mut r, &mut Vec::new(), 10).is_err(), "past what was said");
        let mut r = &buf[..];
        assert!(read(&mut r, 4).is_err(), "a JSON frame past the bound");
        assert!(read(&mut &b"X\0\0\0\0"[..], 10).is_err());
        assert!(read(&mut &b"D\xff\xff\xff\xff"[..], 10).is_err());
    }
}
