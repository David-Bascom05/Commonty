//! Objects as a file writes them (ISO 32000-1, 7.3)
use commonty_pdf::lexer::{is_delim, is_space};
use commonty_pdf::{Dict, Name, Object, PdfString};

pub fn dict(out: &mut Vec<u8>, d: &Dict) {
    out.extend_from_slice(b"<<");
    for (k, v) in d {
        out.push(b' ');
        name(out, k);
        out.push(b' ');
        object(out, v);
    }
    out.extend_from_slice(b" >>");
}

/// A direct object. A stream is never one: its dictionary alone is written
pub fn object(out: &mut Vec<u8>, o: &Object) {
    match o {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Object::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
        // Rust writes a real without an exponent, as a PDF must
        Object::Real(r) if r.is_finite() => {
            let s = r.to_string();
            out.extend_from_slice(s.as_bytes());
            if !s.contains('.') {
                out.extend_from_slice(b".0");
            }
        }
        Object::Real(_) => out.push(b'0'),
        Object::String(s) => string(out, s),
        Object::Name(n) => name(out, n),
        Object::Array(a) => {
            out.push(b'[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                object(out, x);
            }
            out.push(b']');
        }
        Object::Dict(d) => dict(out, d),
        Object::Stream(s) => dict(out, &s.dict),
        Object::Ref(r) => out.extend_from_slice(format!("{} {} R", r.num, r.gen).as_bytes()),
    }
}

fn hex(out: &mut Vec<u8>, b: u8) {
    out.extend_from_slice(format!("{b:02X}").as_bytes());
}

fn name(out: &mut Vec<u8>, n: &Name) {
    out.push(b'/');
    for &b in &n.0 {
        if b == b'#' || is_space(b) || is_delim(b) || !(b'!'..=b'~').contains(&b) {
            out.push(b'#');
            hex(out, b);
        } else {
            out.push(b);
        }
    }
}

fn string(out: &mut Vec<u8>, s: &PdfString) {
    if s.hex {
        out.push(b'<');
        for b in &s.bytes {
            hex(out, *b);
        }
        out.push(b'>');
        return;
    }
    out.push(b'(');
    for &b in &s.bytes {
        match b {
            b'(' | b')' | b'\\' => out.extend_from_slice(&[b'\\', b]),
            // a bare CR would read back as LF
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(b),
        }
    }
    out.push(b')');
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_pdf::{ObjId, Parser};

    #[test]
    fn every_object_reads_back_as_it_was() {
        let all: Vec<u8> = (0..=255).collect();
        let s = |hex| Object::String(PdfString { bytes: all.clone(), hex });
        let mut d = Dict::new();
        d.insert(Name(all.clone()), Object::Name(Name(all.clone())));
        d.insert(Name::new(""), Object::Null);
        d.insert(Name::new("Deep"), Object::Array(vec![Object::Dict(Dict::new()), Object::Array(vec![]), Object::Ref(ObjId::new(7, 65535))]));
        let o = Object::Array(vec![
            s(false), s(true), Object::Dict(d), Object::Bool(true), Object::Bool(false), Object::Null,
            Object::Int(i64::MIN + 1), Object::Int(0), Object::Int(3), Object::Int(4), Object::Name(Name::new("R")),
            Object::Real(0.1), Object::Real(-1.0), Object::Real(1e-9), Object::Real(1e300), Object::Real(612.0),
        ]);
        let mut out = vec![];
        object(&mut out, &o);
        assert_eq!(Parser::new(&out, 0, 64).object().unwrap(), o);
    }
}
