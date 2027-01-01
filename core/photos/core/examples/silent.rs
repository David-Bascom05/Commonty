fn main() { let a: Vec<String> = std::env::args().collect(); std::fs::write(&a[2], commonty_photos_core::live_out::silent(&std::fs::read(&a[1]).unwrap()).expect("none")).unwrap(); }
