//! How good and how quick the model is on this computer (docs/design/photos.md, Search by what is in a photo):
//!   cargo run --release -p commonty-looks --example measure -- <folder of the two .gguf> <pictures> <list.jsonl> [threads] [crop | words.jsonl]
//! Each line of the list: {"file": "a.jpg", "lines": {"en": ["a dog on a beach"]}}: a picture, and what says it. Said are the
//! times, and how often the right picture is the first, and among the first five, for each language. `crop`: each picture's
//! middle square alone is looked at, as Photos' tiles are. Or a second list, of single words: {"word": {"en": "dog"}, "yes":
//! [files], "no": [files]}, pictures a person said show it or don't; only these are judged. Said is, for many least
//! likenesses, how many of the right ones stay and how many of what stays is right.
use commonty_looks::model::{Pictures, Words};
use commonty_looks::vectors::Many;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, Instant};

fn middle(mut all: Vec<Duration>) -> f64 {
    all.sort();
    all[all.len() / 2].as_secs_f64() * 1000.0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (models, pictures, list) = (Path::new(&args[0]), Path::new(&args[1]), &args[2]);
    let threads = args.get(3).map_or(4, |t| t.parse().expect("threads"));
    let crop = args.get(4).is_some_and(|c| c == "crop");
    let rows: Vec<serde_json::Value> = std::fs::read_to_string(list).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let files: Vec<Vec<u8>> = rows.iter().map(|r| {
        let b = std::fs::read(pictures.join(r["file"].as_str().unwrap())).unwrap();
        if !crop {
            return b;
        }
        let img = image::load_from_memory(&b).unwrap().into_rgb8();
        let side = img.width().min(img.height());
        let img = image::imageops::crop_imm(&img, (img.width() - side) / 2, (img.height() - side) / 2, side, side).to_image();
        let mut out = Vec::new();
        image::imageops::resize(&img, 256, 256, image::imageops::FilterType::Triangle).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }).collect();
    let began = Instant::now();
    let mut eye = Pictures::open(&models.join("pictures.gguf"), false, threads).unwrap();
    println!("pictures' network opened in {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
    let (mut all, mut took) = (None, Vec::new());
    for f in &files {
        let t = Instant::now();
        let v = eye.vector(f).unwrap();
        took.push(t.elapsed());
        assert!(all.get_or_insert_with(|| Many::new(v.of.len())).push(&v));
    }
    println!("{} pictures, {threads} threads: {:.1} ms each (the middle one), the file decoded and made small included", files.len(), middle(took));
    let all = all.unwrap();
    let words_list = args.get(4).filter(|a| a.ends_with(".jsonl")).map(|a| std::fs::read_to_string(a).unwrap());
    let began = Instant::now();
    let mut words = Words::open(&models.join("words.gguf"), threads).unwrap();
    println!("words' network opened in {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
    if let Some(list) = words_list {
        return judged(&list, &rows, &all, &mut words);
    }
    let mut said: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for (n, r) in rows.iter().enumerate() {
        for (lang, lines) in r["lines"].as_object().unwrap() {
            said.entry(lang.clone()).or_default().extend(lines.as_array().unwrap().iter().map(|l| (n, l.as_str().unwrap().to_string())));
        }
    }
    for (lang, lines) in said {
        let (mut took, mut first, mut five) = (Vec::new(), 0, 0);
        for (right, line) in &lines {
            let t = Instant::now();
            let v = words.vector(line).unwrap();
            took.push(t.elapsed());
            let near = all.near(&v, 1);
            let better = near.iter().filter(|x| **x > near[*right]).count();
            first += usize::from(better < 1);
            five += usize::from(better < 5);
        }
        let share = |n: usize| 100.0 * n as f64 / lines.len() as f64;
        println!("{lang}: {} lines, first {:.1} %, among five {:.1} %; {:.1} ms a line", lines.len(), share(first), share(five), middle(took));
    }
}

fn judged(list: &str, rows: &[serde_json::Value], all: &Many, words: &mut Words) {
    let at: BTreeMap<&str, usize> = rows.iter().enumerate().map(|(n, r)| (r["file"].as_str().unwrap(), n)).collect();
    // for each language: each word's judged pictures, the nearest first
    let mut by: BTreeMap<String, Vec<Vec<(f32, bool)>>> = BTreeMap::new();
    for l in list.lines() {
        let w: serde_json::Value = serde_json::from_str(l).unwrap();
        for (lang, word) in w["word"].as_object().unwrap() {
            let near = all.near(&words.vector(word.as_str().unwrap()).unwrap(), 1);
            let of = |key: &str, yes| w[key].as_array().unwrap().iter().filter_map(|f| at.get(f.as_str().unwrap())).map(|n| (near[*n], yes)).collect::<Vec<_>>();
            let mut judged = [of("yes", true), of("no", false)].concat();
            judged.sort_by(|a, b| b.0.total_cmp(&a.0));
            by.entry(lang.clone()).or_default().push(judged);
        }
    }
    for (lang, lists) in by {
        let mean = lists.iter().map(|l| {
            let (mut right, mut sum) = (0.0, 0.0);
            for (n, (_, yes)) in l.iter().enumerate() {
                if *yes {
                    right += 1.0;
                    sum += right / (n + 1) as f64;
                }
            }
            sum / right
        }).sum::<f64>() / lists.len() as f64;
        println!("{lang}: {} words, mean average precision {:.1} %", lists.len(), 100.0 * mean);
        for least in [0.0, 0.02, 0.03, 0.04, 0.05, 0.06, 0.07, 0.08, 0.1] {
            let (kept, right) = lists.iter().flatten().filter(|x| x.0 >= least).fold((0, 0), |(k, r), x| (k + 1, r + usize::from(x.1)));
            let yes = lists.iter().flatten().filter(|x| x.1).count();
            println!("  from {least:.2}: {:.1} % of the right ones stay, {:.1} % of what stays is right", 100.0 * right as f64 / yes as f64, 100.0 * right as f64 / kept.max(1) as f64);
        }
    }
}
