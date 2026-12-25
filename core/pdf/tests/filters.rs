use commonty_pdf::filters::{chain, decode};
use commonty_pdf::{Cancel, Dict, Error, Limits, Name, Object};
use std::io::Write;

fn run(raw: &[u8], filter: &str, parms: Dict) -> commonty_pdf::filters::Decoded {
    decode(raw, &[(Name::new(filter), parms)], &Limits::default(), &Cancel::new()).unwrap()
}

fn parms(pairs: &[(&str, i64)]) -> Dict {
    pairs.iter().map(|(k, v)| (Name::new(k), Object::Int(*v))).collect()
}

#[test]
fn flate_and_a_damaged_flate_gives_what_came_before() {
    let text: Vec<u8> = (0..5000u32).flat_map(|i| i.to_string().into_bytes()).collect();
    let mut e = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    e.write_all(&text).unwrap();
    let z = e.finish().unwrap();
    assert_eq!(run(&z, "FlateDecode", Dict::new()).data, text);
    // cut off: what was decoded so far
    let cut = run(&z[..z.len() / 2], "FlateDecode", Dict::new());
    assert!(!cut.data.is_empty() && cut.data.len() < text.len() && text.starts_with(&cut.data));
}

#[test]
fn a_decompression_bomb_is_refused_before_it_is_made() {
    let zeros = vec![0u8; 50_000_000];
    let mut e = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::best());
    e.write_all(&zeros).unwrap();
    let z = e.finish().unwrap();
    assert!(z.len() < 100_000);
    let r = decode(&z, &[(Name::new("FlateDecode"), Dict::new())], &Limits::default(), &Cancel::new());
    assert!(matches!(r, Err(Error::Limit(_))), "{:?}", r.map(|d| d.data.len()));
}

#[test]
fn lzw_ascii_and_run_length() {
    let text = b"-----A---B ababababab hello hello hello hello";
    let enc = weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8).encode(text).unwrap();
    assert_eq!(run(&enc, "LZWDecode", Dict::new()).data, text);
    assert_eq!(run(b"48 65 6C6c 6F7>", "ASCIIHexDecode", Dict::new()).data, b"Hellop");
    assert_eq!(run(b"<~9jqo^BlbD-BleB1DJ+*+F(f,q~>", "ASCII85Decode", Dict::new()).data, b"Man is distinguished");
    assert_eq!(run(b"9jqo^~>", "ASCII85Decode", Dict::new()).data, b"Man ");
    assert_eq!(run(&[2, b'a', b'b', b'c', 254, b'x', 128, 9], "RunLengthDecode", Dict::new()).data, b"abcxxx");
}

#[test]
fn the_png_and_tiff_predictors() {
    // two rows of three bytes: Sub, then Up
    let raw = [1, 1, 1, 1, /* row 2 */ 2, 10, 10, 10];
    let mut e = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    e.write_all(&raw).unwrap();
    let z = e.finish().unwrap();
    let out = run(&z, "FlateDecode", parms(&[("Predictor", 15), ("Columns", 3)])).data;
    assert_eq!(out, [1, 2, 3, 11, 12, 13]);
    let mut e = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    e.write_all(&[1, 1, 1, 5, 1, 1]).unwrap();
    let z = e.finish().unwrap();
    assert_eq!(run(&z, "FlateDecode", parms(&[("Predictor", 2), ("Columns", 3)])).data, [1, 2, 3, 5, 6, 7]);
}

#[test]
fn a_picture_filter_stops_the_chain_and_is_named() {
    let c = vec![(Name::new("ASCIIHexDecode"), Dict::new()), (Name::new("DCTDecode"), Dict::new())];
    let d = decode(b"ffd8>", &c, &Limits::default(), &Cancel::new()).unwrap();
    assert_eq!(d.data, [0xff, 0xd8]);
    assert_eq!(d.image.unwrap().0, Name::new("DCTDecode"));
}

#[test]
fn the_chain_of_a_dictionary() {
    let mut d = Dict::new();
    d.insert(Name::new("Filter"), Object::Array(vec![Object::Name(Name::new("ASCII85Decode")), Object::Name(Name::new("FlateDecode"))]));
    d.insert(Name::new("DecodeParms"), Object::Array(vec![Object::Null, Object::Dict(parms(&[("Predictor", 12)]))]));
    let c = chain(&d);
    assert_eq!(c.len(), 2);
    assert!(c[0].1.is_empty());
    assert_eq!(c[1].1.len(), 1);
}

#[test]
fn an_unknown_filter_is_refused_not_guessed() {
    let r = decode(b"x", &[(Name::new("Nope"), Dict::new())], &Limits::default(), &Cancel::new());
    assert!(matches!(r, Err(Error::Unsupported(_))));
}
