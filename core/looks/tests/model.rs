//! The model itself, held to the network it was made from. Its files are no part of the repository: each test is run by hand with
//! COMMONTY_LOOKS_MODEL naming the folder `convert.py` wrote, and is left out (`ignored`, said as such) otherwise.
use base64::Engine;
use commonty_looks::model::{Pictures, Words};
use std::path::PathBuf;

fn folder() -> PathBuf {
    std::env::var_os("COMMONTY_LOOKS_MODEL").expect("COMMONTY_LOOKS_MODEL: the folder of pictures.gguf and words.gguf").into()
}

#[test]
#[ignore = "needs the model's files"]
fn lines_in_many_languages_are_cut_as_the_original_cuts_them() {
    let words = Words::open(&folder().join("words.gguf"), 2).unwrap();
    let text = std::env::var_os("COMMONTY_LOOKS_LINES").map_or_else(|| include_str!("lines.jsonl").to_string(), |p| std::fs::read_to_string(p).unwrap());
    let mut wrong = 0;
    let all: Vec<(String, String, Vec<i32>)> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    for (lang, line, ids) in &all {
        let got = words.pieces(line);
        if &got != ids {
            wrong += 1;
            if wrong < 6 {
                eprintln!("{lang} {line:?}\n  {got:?}\n  {ids:?}");
            }
        }
    }
    assert_eq!(wrong, 0, "of {}", all.len());
}

// two bytes a number, as Python wrote them (ggml's own halves are not reachable from here)
fn halves(s: &str) -> Vec<f32> {
    let b = base64::engine::general_purpose::STANDARD.decode(s).unwrap();
    b.as_chunks::<2>().0.iter().map(|b| {
        let h = u16::from_le_bytes(*b);
        let (sign, high, low) = (if h >> 15 == 1 { -1.0 } else { 1.0 }, i32::from(h >> 10 & 31), f32::from(h & 1023) / 1024.0);
        sign * if high == 0 { low * 2f32.powi(-14) } else { (1.0 + low) * 2f32.powi(high - 15) }
    }).collect()
}

fn alike(a: &[i8], b: &[f32]) -> f32 {
    let a: Vec<f32> = a.iter().map(|x| f32::from(*x)).collect();
    let long = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>() / long(&a) / long(b)
}

#[derive(serde::Deserialize)]
struct Original {
    words: Vec<(String, String)>,
    pictures: Vec<String>,
}

// Weights of one byte and vectors of one byte beside the original's in full
#[test]
#[ignore = "needs the model's files"]
fn words_and_pictures_become_the_vectors_the_original_gives() {
    let original: Original = serde_json::from_str(include_str!("vectors.json")).unwrap();
    let mut words = Words::open(&folder().join("words.gguf"), 2).unwrap();
    for (line, v) in &original.words {
        let near = alike(&words.vector(line).unwrap().of, &halves(v));
        eprintln!("{near:.5} {line:?}");
        assert!(near > 0.995, "{line:?}: {near}");
    }
    let mut pictures = Pictures::open(&folder().join("pictures.gguf"), false, 2).unwrap();
    let rules: [fn(i32, i32) -> [i32; 3]; 3] = [
        |x, y| [x, y, (x + y) / 2],
        |x, y| [(x / 32 + y / 32) % 2 * 255, if (x - 128).pow(2) + (y - 128).pow(2) < 6400 { 230 } else { 20 }, 90],
        |x, y| [(x * x / 64 + y) % 256, x * y / 64 % 256, y * 3 % 256],
    ];
    assert_eq!(rules.len(), original.pictures.len());
    for (rule, v) in rules.iter().zip(&original.pictures) {
        let img = image::RgbImage::from_fn(256, 256, |x, y| image::Rgb(rule(x as i32, y as i32).map(|c| c as u8)));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let near = alike(&pictures.vector(png.get_ref()).unwrap().of, &halves(v));
        eprintln!("{near:.5} a picture");
        assert!(near > 0.995, "{near}");
    }
}
