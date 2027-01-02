//! Made-up faces to look at: madeup <out folder>
use commonty_photos_testing::madeup::{make, Look};
fn main() {
    let out = std::env::args().nth(1).unwrap();
    for tone in 1..=10 {
        let l = Look { tone, spots: 1.0, moles: 1.0, lines: if tone % 2 == 0 { 1.0 } else { 0.0 }, circles: 1.0, open: if tone % 3 == 0 { 0.9 } else { 0.0 }, yellow: 1.0, glasses: tone == 4, beard: tone == 7, turn: if tone == 8 { 25.0 } else { 0.0 }, ..Look::default() };
        let m = make(&l);
        image::RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap().save(format!("{out}/m{tone:02}.png")).unwrap();
    }
}
