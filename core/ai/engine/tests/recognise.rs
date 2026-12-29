//! Recognition on the CPU with the pinned small model (docs/design/dictation.md, Models).
use commonty_ai_engine::{Error, SAMPLE_RATE, Whisper};
mod common;
use common::{jfk, whisper_model as model, words};

#[test]
fn recognises_a_known_sentence_with_ordered_timestamps() {
    let mut w = Whisper::open(&model(), false).unwrap();
    let pcm = jfk();
    let r = w.transcribe(&pcm, Some("en"), 4).unwrap();
    let text = words(&r.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "));
    assert!(text.contains("ask not what your country can do for you"), "got: {text}");
    assert_eq!(r.language, "en");
    let secs = pcm.len() as u64 * 1000 / SAMPLE_RATE as u64;
    let mut last = 0;
    for s in &r.segments {
        assert!(s.start_ms >= last && s.end_ms >= s.start_ms && s.end_ms <= secs + 1000, "{s:?}");
        last = s.start_ms;
    }
}

#[test]
fn silence_has_no_words_and_bad_input_is_refused() {
    let mut w = Whisper::open(&model(), false).unwrap();
    let r = w.transcribe(&vec![0.0f32; SAMPLE_RATE * 2], Some("en"), 4).unwrap();
    let text = words(&r.segments.iter().map(|s| s.text.as_str()).collect::<String>());
    assert!(text.trim().len() < 12, "silence produced: {text}");
    assert_eq!(w.transcribe(&[], Some("en"), 4).err(), Some(Error::Audio));
    assert_eq!(w.transcribe(&[0.0; 100], Some("en\0x"), 4).err(), Some(Error::Language));
    assert_eq!(w.transcribe(&[0.0; 100], Some("../../x"), 4).err(), Some(Error::Language));
}

/// The test's model, whose weights have sixteen bits, written again with five (ggml's Q5_1), as the models that are offered have them.
fn with_five_bits(file: &[u8]) -> Vec<u8> {
    let number = |at: usize| i32::from_le_bytes(file[at..at + 4].try_into().unwrap());
    let mut out = file[..44].to_vec();
    out.extend((2000 + 9i32).to_le_bytes());
    // the filters, and the words
    let mut at = weights(file);
    out.extend(&file[48..at]);
    let half = |b: &[u8]| {
        let h = u16::from_le_bytes([b[0], b[1]]) as u32;
        let (sign, exp, frac) = ((h >> 15) << 31, (h >> 10) & 31, h & 1023);
        if exp == 0 { frac as f32 * 2f32.powi(-24) * if sign == 0 { 1.0 } else { -1.0 } } else { f32::from_bits(sign | ((exp + 112) << 23) | (frac << 13)) }
    };
    // cut off, not rounded: near enough for this
    let to_half = |f: f32| -> [u8; 2] {
        let b = f.to_bits();
        let exp = ((b >> 23) & 255) as i32 - 112;
        (((b >> 16) & 0x8000) as u16 | if exp <= 0 { 0 } else { ((exp as u16) << 10) | ((b >> 13) & 1023) as u16 }).to_le_bytes()
    };
    while at < file.len() {
        let (dims, name, kind) = (number(at) as usize, number(at + 4) as usize, number(at + 8));
        let ne: Vec<usize> = (0..dims).map(|i| number(at + 12 + 4 * i) as usize).collect();
        let (all, head) = (ne.iter().product::<usize>(), 12 + 4 * dims + name);
        let called = std::str::from_utf8(&file[at + 12 + 4 * dims..at + head]).unwrap();
        let bytes = all * if kind == 0 { 4 } else { 2 };
        let weights = &file[at + head..at + head + bytes];
        // whisper.cpp's own choice of what has fewer bits
        if kind == 1 && dims == 2 && !called.contains("positional_embedding") {
            out.extend(&file[at..at + 8]);
            out.extend(7i32.to_le_bytes());
            out.extend(&file[at + 12..at + head]);
            for block in weights.chunks(64) {
                let x: Vec<f32> = block.chunks(2).map(half).collect();
                let (low, high) = x.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
                let step = (high - low) / 31.0;
                let five: Vec<u32> = x.iter().map(|v| if step > 0.0 { (((v - low) / step).round() as u32).min(31) } else { 0 }).collect();
                out.extend(to_half(step));
                out.extend(to_half(low));
                out.extend(five.iter().enumerate().fold(0u32, |top, (i, v)| top | ((v >> 4) << i)).to_le_bytes());
                out.extend((0..16).map(|i| (five[i] & 15) as u8 | ((five[i + 16] & 15) as u8) << 4));
            }
        } else {
            out.extend(&file[at..at + head + bytes]);
        }
        at += head + bytes;
    }
    out
}

#[test]
fn a_file_with_five_bits_a_weight_hears_the_same_and_a_damaged_one_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let five = with_five_bits(&std::fs::read(model()).unwrap());
    let at = tmp.path().join("f\u{fc}nf.bin");
    std::fs::write(&at, &five).unwrap();
    let r = Whisper::open(&at, false).unwrap().transcribe(&jfk(), Some("en"), 4).unwrap();
    let text = words(&r.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "));
    assert!(text.contains("ask not what your country can do for you"), "got: {text}");
    // it ends too soon, in the middle of the weights
    for end in [five.len() / 3, five.len() / 2, five.len() - 1] {
        std::fs::write(&at, &five[..end]).unwrap();
        assert!(Whisper::open(&at, false).is_err(), "cut at {end}");
    }
    // whisper.cpp takes a file without weights for an empty model, which hears nothing and says nothing of it: neither a file that
    // ends there nor one whose first weights are damaged may be taken for one
    let first = weights(&five);
    let refused = |file: &[u8], what: &str| {
        std::fs::write(&at, file).unwrap();
        assert!(Whisper::open(&at, false).is_err(), "{what}");
    };
    refused(&five[..first], "no weights");
    refused(&five[..first + 6], "the first weights' sizes cut short");
    for (what, field, value) in [("dimensions", 0, 9i32), ("name", 4, -1), ("kind", 8, 99), ("size", 12, 1 << 30)] {
        let mut file = five.clone();
        file[first + field..][..4].copy_from_slice(&value.to_le_bytes());
        refused(&file, what);
    }
    // and something after the last
    refused(&[five.as_slice(), &[1; 40]].concat(), "more than the weights");
}

/// Where a file's weights begin
fn weights(file: &[u8]) -> usize {
    let number = |at: usize| i32::from_le_bytes(file[at..at + 4].try_into().unwrap());
    let mut at = 48 + 8 + 4 * (number(48) * number(52)) as usize;
    let words = number(at);
    at += 4;
    for _ in 0..words {
        at += 4 + number(at) as usize;
    }
    at
}

// a process of its own: what it takes at the most is counted for the whole of one
#[cfg(target_os = "linux")]
#[test]
fn a_wrong_size_in_a_file_makes_no_room_for_it() {
    const FILE: &str = "COMMONTY_TEST_WRONG_SIZE";
    if let Some(file) = std::env::var_os(FILE) {
        assert!(Whisper::open(file.as_ref(), false).is_err());
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let most: u64 = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap().trim().trim_end_matches(" kB").parse().unwrap();
        println!("most {}", most / 1024);
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let mut file = with_five_bits(&std::fs::read(model()).unwrap());
    // the first that has two dimensions and five bits: as wide as a size may be
    let (mut at, number) = (weights(&file), |file: &[u8], at: usize| i32::from_le_bytes(file[at..at + 4].try_into().unwrap()));
    while number(&file, at + 8) != 7 {
        let (dims, name, kind) = (number(&file, at) as usize, number(&file, at + 4) as usize, number(&file, at + 8));
        let all: usize = (0..dims).map(|i| number(&file, at + 12 + 4 * i) as usize).product();
        at += 12 + 4 * dims + name + all * if kind == 0 { 4 } else { 2 };
    }
    file[at + 12..at + 16].copy_from_slice(&(1i32 << 20).to_le_bytes());
    file[at + 16..at + 20].copy_from_slice(&(1i32 << 11).to_le_bytes());
    let path = tmp.path().join("wrong.bin");
    std::fs::write(&path, &file).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "--nocapture", "a_wrong_size_in_a_file_makes_no_room_for_it"]).env(FILE, &path).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let most: u64 = said.lines().find_map(|l| l.split("most ").nth(1)).unwrap_or_else(|| panic!("{said}")).trim().parse().unwrap();
    assert!(out.status.success() && most < 700, "{most} MB for a file of {} MB", file.len() >> 20);
}

#[test]
fn what_is_given_up_ends_in_the_middle_of_the_computation() {
    use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
    let mut w = Whisper::open(&model(), false).unwrap();
    // nearly all the time goes into one step, the encoder's
    let quiet = vec![0.0f32; SAMPLE_RATE * 29];
    let time = |f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed()
    };
    w.transcribe(&quiet, Some("en"), 1).unwrap();
    let whole = time(&mut || drop(w.transcribe(&quiet, Some("en"), 1).unwrap()));
    let hurry = AtomicI32::new(0);
    let ended = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(whole / 5);
            hurry.store(1, Relaxed);
        });
        time(&mut || assert_eq!(w.transcribe_while(&quiet, Some("en"), 1, &hurry).unwrap(), None))
    });
    assert!(ended < whole / 2, "given up after {ended:?} of {whole:?}");
    // and the next is heard as before
    let r = w.transcribe(&jfk(), Some("en"), 4).unwrap();
    assert!(words(&r.segments.iter().map(|s| s.text.as_str()).collect::<String>()).contains("your country"));
}
