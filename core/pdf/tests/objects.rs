use commonty_pdf::{Error, Name, ObjId, Object, Parser, Span, StreamData, TokenKind};

fn obj(s: &str) -> Object {
    Parser::new(s.as_bytes(), 0, 64).object().unwrap()
}

#[test]
fn the_simple_objects() {
    assert_eq!(obj("42"), Object::Int(42));
    assert_eq!(obj("-17"), Object::Int(-17));
    assert_eq!(obj("+0.5"), Object::Real(0.5));
    assert_eq!(obj(".25"), Object::Real(0.25));
    assert_eq!(obj("4."), Object::Real(4.0));
    assert_eq!(obj("true"), Object::Bool(true));
    assert_eq!(obj("null"), Object::Null);
    assert_eq!(obj("/Name#20With#2fEscapes"), Object::Name(Name(b"Name With/Escapes".to_vec())));
    assert_eq!(obj("12 0 R"), Object::Ref(ObjId::new(12, 0)));
    // two numbers that are no reference stay two numbers
    let mut p = Parser::new(b"12 7 x", 0, 64);
    assert_eq!(p.object().unwrap(), Object::Int(12));
    assert_eq!(p.object().unwrap(), Object::Int(7));
}

#[test]
fn strings_literal_and_hex() {
    let Object::String(s) = obj(r"(a\(b\)\n\101\
c (nested) \q)") else { panic!() };
    assert_eq!(s.bytes, b"a(b)\nAc (nested) q");
    assert!(!s.hex);
    let Object::String(h) = obj("<48 65 6C6c6F7>") else { panic!() };
    assert_eq!(h.bytes, b"Hellop");
    assert!(h.hex);
}

#[test]
fn arrays_and_dictionaries() {
    let o = obj("<< /Type /Page /Kids [1 0 R 2 0 R] /Rect [0 0 612.0 792] /D << /A (x) >> >>");
    let d = o.as_dict().unwrap();
    assert_eq!(d.get(&Name::new("Kids")).unwrap().as_array().unwrap().len(), 2);
    assert_eq!(d.get(&Name::new("Rect")).unwrap().as_array().unwrap()[2], Object::Real(612.0));
    assert!(d.get(&Name::new("D")).unwrap().as_dict().is_some());
}

#[test]
fn nesting_is_limited() {
    let deep = "[".repeat(200) + &"]".repeat(200);
    assert_eq!(Parser::new(deep.as_bytes(), 0, 64).object().err(), Some(Error::Limit("nesting")));
    let ok = "[".repeat(60) + &"]".repeat(60);
    assert!(Parser::new(ok.as_bytes(), 0, 64).object().is_ok());
}

#[test]
fn an_indirect_object_keeps_its_bytes() {
    let src = b"7 0 obj\n<< /A 1 >>\nendobj\n";
    let mut p = Parser::new(src, 0, 64);
    let i = p.indirect(&mut |_| None).unwrap();
    assert_eq!(i.id, ObjId::new(7, 0));
    assert_eq!(i.span.of(src).unwrap(), b"7 0 obj\n<< /A 1 >>\nendobj");
    assert!(p.warnings.is_empty());
}

#[test]
fn a_stream_by_its_length_and_when_the_length_is_wrong() {
    let good = b"4 0 obj\n<< /Length 5 >>\nstream\nhello\nendstream\nendobj\n";
    let i = Parser::new(good, 0, 64).indirect(&mut |_| None).unwrap();
    let Object::Stream(s) = i.object else { panic!() };
    let StreamData::InFile(span) = s.data else { panic!() };
    assert_eq!(span.of(good).unwrap(), b"hello");

    // a /Length that is wrong: the data is up to `endstream`, less its line end
    let bad = b"4 0 obj\n<< /Length 99 >>\nstream\r\nhello\r\nendstream\nendobj\n";
    let mut p = Parser::new(bad, 0, 64);
    let i = p.indirect(&mut |_| None).unwrap();
    let Object::Stream(s) = i.object else { panic!() };
    let StreamData::InFile(span) = s.data else { panic!() };
    assert_eq!(span.of(bad).unwrap(), b"hello");
    assert!(!p.warnings.is_empty());

    // an indirect /Length
    let ind = b"4 0 obj\n<< /Length 9 0 R >>\nstream\nhello\nendstream\nendobj\n";
    let i = Parser::new(ind, 0, 64).indirect(&mut |r| (r == ObjId::new(9, 0)).then_some(5)).unwrap();
    let Object::Stream(s) = i.object else { panic!() };
    assert_eq!(s.data, StreamData::InFile(Span::new(35, 40)));
}

#[test]
fn a_missing_endobj_is_read_round() {
    let src = b"3 0 obj << /A 1 >> \n4 0 obj null endobj";
    let mut p = Parser::new(src, 0, 64);
    let i = p.indirect(&mut |_| None).unwrap();
    assert_eq!(i.id.num, 3);
    assert!(!p.warnings.is_empty());
    let j = p.indirect(&mut |_| None).unwrap();
    assert_eq!(j.id.num, 4);
}

#[test]
fn the_lexer_gives_tokens_with_their_places() {
    let mut l = commonty_pdf::Lexer::new(b"  /A % comment\n 12 [", 0);
    let t = l.next_token().unwrap();
    assert_eq!((t.kind, t.span), (TokenKind::Name(b"A".to_vec()), Span::new(2, 4)));
    let t = l.next_token().unwrap();
    assert_eq!((t.kind, t.span), (TokenKind::Int(12), Span::new(16, 18)));
    assert_eq!(l.next_token().unwrap().kind, TokenKind::ArrayOpen);
    assert!(l.next_token().is_none());
}

// Whatever bytes come, the parser says an error or reads something: it does not panic, loop or run away
#[test]
fn random_bytes_never_panic() {
    let base: &[u8] = b"1 0 obj\n<< /Type /Page /Kids [1 0 R (a\\)b) <4142>] /Length 5 /N 3.5e >>\nstream\nhello\nendstream\nendobj\n[[[<<>>]]] (( \\777 ";
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut next = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for _ in 0..3000 {
        let mut b = base.to_vec();
        for _ in 0..(next() % 8) {
            let i = (next() as usize) % b.len();
            match next() % 3 { 0 => b[i] = next() as u8, 1 => { b.remove(i); } _ => b.insert(i, next() as u8) }
        }
        let mut p = Parser::new(&b, 0, 16);
        for _ in 0..20 {
            let _ = p.indirect(&mut |_| Some(3));
            let _ = p.object();
        }
    }
}
