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
    let mut at = 48 + 8 + 4 * (number(48) * number(52)) as usize;
    let words = number(at);
    at += 4;
    for _ in 0..words {
        at += 4 + number(at) as usize;
    }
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
