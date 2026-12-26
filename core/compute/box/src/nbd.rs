// A disk's plain content, read and written through the QEMU that has it
// open: the few messages of the NBD protocol that takes (fixed newstyle
// handshake, simple replies), over a pipe running as the computer's user.

use std::io::{Read, Write};

const OPT: &[u8; 8] = b"IHAVEOPT";
const REPLY: u64 = 0x0003_e889_0455_65a9;
const ASK: u32 = 0x2560_9513;
const ANSWER: u32 = 0x6744_6698;
/// zeroes asked for at once
const ZEROES: u64 = 1 << 30;

pub struct Disk<'a> {
    to: &'a mut dyn Write,
    from: &'a mut dyn Read,
    pub size: u64,
    handle: u64,
}

fn io(e: std::io::Error) -> String {
    format!("the disk's QEMU went away: {e}")
}

fn take<const N: usize>(from: &mut dyn Read) -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    from.read_exact(&mut b).map_err(io)?;
    Ok(b)
}

impl<'a> Disk<'a> {
    /// The export `name`, opened
    pub fn open(to: &'a mut dyn Write, from: &'a mut dyn Read, name: &str) -> Result<Disk<'a>, String> {
        let hello: [u8; 18] = take(from)?;
        if &hello[..8] != b"NBDMAGIC" || &hello[8..16] != OPT {
            return Err("not a disk's QEMU".into());
        }
        // fixed newstyle, no zeroes after an old export answer
        let mut ask = 3u32.to_be_bytes().to_vec();
        ask.extend_from_slice(OPT);
        ask.extend(7u32.to_be_bytes());
        ask.extend((name.len() as u32 + 6).to_be_bytes());
        ask.extend((name.len() as u32).to_be_bytes());
        ask.extend(name.as_bytes());
        ask.extend(0u16.to_be_bytes());
        to.write_all(&ask).and_then(|_| to.flush()).map_err(io)?;
        let mut size = None;
        for _ in 0..16 {
            let head: [u8; 20] = take(from)?;
            let kind = u32::from_be_bytes([head[12], head[13], head[14], head[15]]);
            let len = u32::from_be_bytes([head[16], head[17], head[18], head[19]]) as usize;
            if head[..8] != REPLY.to_be_bytes() || len > 4096 {
                return Err("an odd answer from the disk's QEMU".into());
            }
            let mut body = vec![0u8; len];
            from.read_exact(&mut body).map_err(io)?;
            match kind {
                1 => {
                    let size = size.ok_or("the disk's QEMU gave no size")?;
                    return Ok(Disk { to, from, size, handle: 0 });
                }
                3 if len >= 12 && body[..2] == [0, 0] => {
                    let mut n = [0u8; 8];
                    n.copy_from_slice(&body[2..10]);
                    size = Some(u64::from_be_bytes(n));
                }
                3 => {}
                _ => return Err(format!("the disk's QEMU has no {name}")),
            }
        }
        Err("the disk's QEMU sent too much".into())
    }

    fn ask(&mut self, what: u16, offset: u64, len: u32, data: &[u8]) -> Result<(), String> {
        if offset.checked_add(u64::from(len)).is_none_or(|end| end > self.size) {
            return Err("past the end of the disk".into());
        }
        self.handle += 1;
        let mut m = ASK.to_be_bytes().to_vec();
        m.extend(0u16.to_be_bytes());
        m.extend(what.to_be_bytes());
        m.extend(self.handle.to_be_bytes());
        m.extend(offset.to_be_bytes());
        m.extend(len.to_be_bytes());
        self.to.write_all(&m).and_then(|_| self.to.write_all(data)).and_then(|_| self.to.flush()).map_err(io)?;
        let a: [u8; 16] = take(self.from)?;
        if a[..4] != ANSWER.to_be_bytes() || a[8..] != self.handle.to_be_bytes() {
            return Err("an odd answer from the disk's QEMU".into());
        }
        match u32::from_be_bytes([a[4], a[5], a[6], a[7]]) {
            0 => Ok(()),
            n => Err(format!("the disk: {}", std::io::Error::from_raw_os_error(n as i32))),
        }
    }

    pub fn read(&mut self, offset: u64, len: u32) -> Result<Vec<u8>, String> {
        self.ask(0, offset, len, &[])?;
        let mut b = vec![0u8; len as usize];
        self.from.read_exact(&mut b).map_err(io)?;
        Ok(b)
    }

    pub fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), String> {
        let len = u32::try_from(data.len()).map_err(|_| "too much at once")?;
        self.ask(1, offset, len, data)
    }

    /// The whole disk zeroes, whatever its backing file holds
    pub fn clear(&mut self) -> Result<(), String> {
        let mut at = 0;
        while at < self.size {
            let n = ZEROES.min(self.size - at);
            self.ask(6, at, n as u32, &[])?;
            at += n;
        }
        Ok(())
    }

    /// What was written is on the box's disk
    pub fn flush(&mut self) -> Result<(), String> {
        self.ask(3, 0, 0, &[])
    }
}
