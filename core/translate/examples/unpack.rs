//! `unpack <the makers' file> <out>`: the smaller translator's file as the engine reads it
fn main() -> Result<(), commonty_translate::Error> {
    let of = |n| std::env::args().nth(n).unwrap_or_default();
    commonty_translate::unpack::unpack(of(1).as_ref(), of(2).as_ref())
}
