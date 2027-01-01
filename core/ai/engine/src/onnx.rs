//! Reading an ONNX file as what it is: data from anywhere. The protobuf is
//! walked by hand, every length held against the bytes that are there, and
//! only what a plain network needs is kept: its steps, its numbers, its
//! inputs and outputs. Nothing in a file is ever run: a step is a word
//! `net.rs` knows or refuses, and what points outside the file (weights in
//! another file, functions, graphs inside a step) is refused here.
use crate::graph::{count, Attribute, Graph, Node, Numbers, Tensor};

/// The largest file read, and the most steps, tensors and numbers in one
pub const MOST_BYTES: usize = 1 << 30;
const MOST_NODES: usize = 8192;
const MOST_TENSORS: usize = 8192;
const MOST_NAMES: usize = 64;
const MOST_WHOLE: usize = 4096;

enum Field<'a> {
    Number(u64),
    Four([u8; 4]),
    Bytes(&'a [u8]),
}

const SHORT: &str = "the model file ends in the middle";
const WRONG: &str = "not a model file Commonty can read";

/// The fields of one protobuf message, one after the other
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Result<u64, String> {
        let mut v = 0u64;
        for i in 0..10 {
            let (b, rest) = self.0.split_first().ok_or(SHORT)?;
            self.0 = rest;
            if i == 9 && *b > 1 {
                return Err(WRONG.into());
            }
            v |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(WRONG.into())
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (a, b) = self.0.split_at_checked(n).ok_or(SHORT)?;
        self.0 = b;
        Ok(a)
    }

    fn next(&mut self) -> Result<Option<(u64, Field<'a>)>, String> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Field::Number(self.varint()?),
            1 => Field::Bytes(self.take(8)?),
            2 => {
                let n = usize::try_from(self.varint()?).map_err(|_| SHORT)?;
                Field::Bytes(self.take(n)?)
            }
            5 => Field::Four(self.take(4)?.try_into().map_err(|_| SHORT)?),
            _ => return Err(WRONG.into()),
        };
        Ok(Some((key >> 3, value)))
    }
}

fn each<'a>(bytes: &'a [u8], mut f: impl FnMut(u64, Field<'a>) -> Result<(), String>) -> Result<(), String> {
    let mut fields = Fields(bytes);
    while let Some((n, v)) = fields.next()? {
        f(n, v)?;
    }
    Ok(())
}

fn text(b: &[u8]) -> Result<String, String> {
    if b.len() > 4096 {
        return Err(WRONG.into());
    }
    String::from_utf8(b.to_vec()).map_err(|_| WRONG.into())
}

/// A whole number, alone or many packed
fn wholes(v: &Field, into: &mut Vec<i64>) -> Result<(), String> {
    match v {
        Field::Number(n) => into.push(*n as i64),
        Field::Bytes(b) => {
            let mut f = Fields(b);
            while !f.0.is_empty() {
                into.push(f.varint()? as i64);
            }
        }
        Field::Four(_) => return Err(WRONG.into()),
    }
    Ok(())
}

fn reals(v: &Field, into: &mut Vec<f32>) -> Result<(), String> {
    match v {
        Field::Four(b) => into.push(f32::from_le_bytes(*b)),
        Field::Bytes(b) if b.len() % 4 == 0 => into.extend(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c))),
        _ => return Err(WRONG.into()),
    }
    Ok(())
}

pub(crate) fn half(h: u16) -> f32 {
    let (sign, exp, frac) = (u32::from(h >> 15) << 31, u32::from(h >> 10) & 31, u32::from(h) & 1023);
    match exp {
        0 => f32::from_bits(sign | 0x3f80_0000) * (frac as f32) * 2f32.powi(-24),
        31 => f32::from_bits(sign | 0x7f80_0000 | (frac << 13)),
        _ => f32::from_bits(sign | ((exp + 112) << 23) | (frac << 13)),
    }
}

/// A tensor's name and what it holds
fn tensor(bytes: &[u8]) -> Result<(String, Tensor), String> {
    let (mut dims, mut kind, mut name) = (Vec::new(), 0, String::new());
    let (mut real, mut whole, mut raw) = (Vec::new(), Vec::new(), None);
    each(bytes, |n, v| {
        match (n, &v) {
            (1, _) => wholes(&v, &mut dims)?,
            (2, Field::Number(k)) => kind = *k,
            (4, _) => reals(&v, &mut real)?,
            (5 | 7, _) => wholes(&v, &mut whole)?,
            (8, Field::Bytes(b)) => name = text(b)?,
            (9, Field::Bytes(b)) => raw = Some(*b),
            (13, _) | (14, Field::Number(1..)) => return Err("the model's numbers are in another file: give one file with everything in it".into()),
            _ => {}
        }
        Ok(())
    })?;
    if dims.len() > 5 {
        return Err(WRONG.into());
    }
    let shape = dims.iter().map(|d| usize::try_from(*d).map_err(|_| WRONG.to_string())).collect::<Result<Vec<_>, _>>()?;
    let want = count(&shape).ok_or(WRONG)?;
    let numbers = match (kind, raw) {
        (1, Some(b)) if b.len() == want * 4 => Numbers::Real(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()),
        (1, None) => Numbers::Real(real),
        (10, Some(b)) if b.len() == want * 2 => Numbers::Real(b.as_chunks::<2>().0.iter().map(|c| half(u16::from_le_bytes(*c))).collect()),
        (7, Some(b)) if b.len() == want * 8 => Numbers::Whole(b.as_chunks::<8>().0.iter().map(|c| i64::from_le_bytes(*c)).collect()),
        (6, Some(b)) if b.len() == want * 4 => Numbers::Whole(b.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c).into()).collect()),
        (6 | 7, None) => Numbers::Whole(whole),
        (1 | 6 | 7 | 10, _) => return Err(SHORT.into()),
        _ => return Err("the model's numbers are of a kind Commonty can't read (give one with ordinary or half floats)".into()),
    };
    let have = match &numbers {
        Numbers::Real(n) => n.len(),
        Numbers::Whole(n) if n.len() > MOST_WHOLE => return Err(WRONG.into()),
        Numbers::Whole(n) => n.len(),
    };
    if have != want {
        return Err(SHORT.into());
    }
    Ok((name, Tensor { shape, numbers }))
}

fn attribute(bytes: &[u8]) -> Result<(String, Attribute), String> {
    let (mut name, mut one, mut r, mut w) = (String::new(), None, Vec::new(), Vec::new());
    let mut kind = 0;
    each(bytes, |n, v| {
        match (n, &v) {
            (1, Field::Bytes(b)) => name = text(b)?,
            (2, Field::Four(b)) => one = Some(Attribute::Real(f32::from_le_bytes(*b))),
            (3, Field::Number(i)) => one = Some(Attribute::Whole(*i as i64)),
            (4, Field::Bytes(b)) => one = Some(Attribute::Text(text(b)?)),
            (5, Field::Bytes(b)) => one = Some(Attribute::Tensor(tensor(b)?.1)),
            (7, _) => reals(&v, &mut r)?,
            (8, _) => wholes(&v, &mut w)?,
            (20, Field::Number(k)) => kind = *k,
            (6 | 11, _) => return Err("the model has a program of its own in it, which Commonty does not run".into()),
            _ => {}
        }
        Ok(())
    })?;
    if r.len().max(w.len()) > MOST_WHOLE {
        return Err(WRONG.into());
    }
    let value = match (one, kind) {
        // proto3 leaves a nought out
        (None, 1) => Attribute::Real(0.0),
        (None, 2) => Attribute::Whole(0),
        (Some(a), _) => a,
        (None, _) if !r.is_empty() => Attribute::Reals(r),
        (None, _) => Attribute::Wholes(w),
    };
    Ok((name, value))
}

fn node(bytes: &[u8]) -> Result<Node, String> {
    let mut node = Node::default();
    each(bytes, |n, v| {
        match (n, v) {
            (1, Field::Bytes(b)) => node.from.push(text(b)?),
            (2, Field::Bytes(b)) => node.to.push(text(b)?),
            (4, Field::Bytes(b)) => node.op = text(b)?,
            (5, Field::Bytes(b)) => {
                let (name, a) = attribute(b)?;
                node.attributes.insert(name, a);
            }
            (7, Field::Bytes(b)) if !b.is_empty() && b != b"ai.onnx" => return Err("the model needs steps only its maker's program has".into()),
            _ => {}
        }
        if node.from.len().max(node.to.len()).max(node.attributes.len()) > MOST_NAMES {
            return Err(WRONG.into());
        }
        Ok(())
    })?;
    Ok(node)
}

/// An input's or output's name, and its shape
fn value(bytes: &[u8]) -> Result<(String, Vec<Option<usize>>), String> {
    let (mut name, mut shape) = (String::new(), Vec::new());
    each(bytes, |n, v| {
        match (n, v) {
            (1, Field::Bytes(b)) => name = text(b)?,
            // type, its tensor, its shape, each dimension, the dimension's number
            (2, Field::Bytes(b)) => each(b, |n, v| match (n, v) {
                (1, Field::Bytes(b)) => each(b, |n, v| match (n, v) {
                    (2, Field::Bytes(b)) => each(b, |n, v| match (n, v) {
                        (1, Field::Bytes(b)) => {
                            let mut size = None;
                            each(b, |n, v| {
                                if let (1, Field::Number(d)) = (n, v) {
                                    size = usize::try_from(d).ok().filter(|d| *d > 0 && *d <= 1 << 20);
                                }
                                Ok(())
                            })?;
                            shape.push(size);
                            if shape.len() > 5 { Err(WRONG.into()) } else { Ok(()) }
                        }
                        _ => Ok(()),
                    }),
                    _ => Ok(()),
                }),
                _ => Ok(()),
            })?,
            _ => {}
        }
        Ok(())
    })?;
    Ok((name, shape))
}

pub fn read(bytes: &[u8]) -> Result<Graph, String> {
    if bytes.len() > MOST_BYTES {
        return Err("the model file is too large".into());
    }
    let mut file = Graph::default();
    let mut graphs = 0;
    each(bytes, |n, v| {
        match (n, v) {
            (7, Field::Bytes(b)) => {
                graphs += 1;
                graph(b, &mut file)?;
            }
            (14, Field::Bytes(b)) if file.said.len() < MOST_NAMES => {
                let (mut k, mut s) = (String::new(), String::new());
                each(b, |n, v| {
                    match (n, v) {
                        (1, Field::Bytes(b)) => k = text(b)?,
                        (2, Field::Bytes(b)) if b.len() <= 4096 => s = text(b)?,
                        _ => {}
                    }
                    Ok(())
                })?;
                file.said.insert(k, s);
            }
            (25, _) => return Err("the model has functions of its own in it, which Commonty does not run".into()),
            _ => {}
        }
        Ok(())
    })?;
    if graphs != 1 || file.nodes.is_empty() || file.outputs.is_empty() {
        return Err(WRONG.into());
    }
    // an older file lists its numbers among its inputs too
    let given = &file.given;
    file.inputs.retain(|(n, _)| !given.contains_key(n));
    Ok(file)
}

fn graph(bytes: &[u8], file: &mut Graph) -> Result<(), String> {
    each(bytes, |n, v| {
        match (n, v) {
            (1, Field::Bytes(b)) => file.nodes.push(node(b)?),
            (5, Field::Bytes(b)) => {
                let (name, t) = tensor(b)?;
                file.given.insert(name, t);
            }
            (11, Field::Bytes(b)) => file.inputs.push(value(b)?),
            (12, Field::Bytes(b)) => file.outputs.push(value(b)?.0),
            (15, _) => return Err("the model's numbers are packed in a way Commonty can't read".into()),
            _ => {}
        }
        if file.nodes.len() > MOST_NODES || file.given.len() > MOST_TENSORS || file.inputs.len() > MOST_TENSORS || file.outputs.len() > MOST_NAMES {
            return Err("the model has too many parts".into());
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_are_read_as_they_are() {
        for (h, f) in [(0x3c00, 1.0), (0xc000, -2.0), (0x3555, 0.333_251_95), (0x0001, 5.960_464_5e-8), (0x8000, -0.0), (0x7bff, 65504.0)] {
            assert_eq!(half(h).to_bits(), f32::to_bits(f));
        }
        assert!(half(0x7c00).is_infinite() && half(0x7e00).is_nan());
    }
}
