//! Qwen3-ASR through llama.cpp's audio input: the words with their punctuation, the language it names, a long
//! recording in windows, silence, and how long the 11 s recording takes on the processor (a budget that fails
//! the test when it is passed, so that a slow engine cannot come back unseen).
use commonty_ai_engine::Ggml;
use commonty_ai_runtime::backend::{Backend, Event, Flow, Job, LoadSpec};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
mod common;
use common::{asr_model, asr_projector, jfk, words};

fn spec(threads: u32) -> LoadSpec {
    // the processor: no layer to a graphics card
    LoadSpec { sha256: "asr".into(), context: 0, slots: 1, gpu_layers: Some(0), cpu_moe: 0, threads }
}

/// The recogniser, for one test at a time: each uses every core, and two of them measure time
struct Loaded(Ggml, #[allow(dead_code)] MutexGuard<'static, ()>);
impl std::ops::Deref for Loaded {
    type Target = Ggml;
    fn deref(&self) -> &Ggml {
        &self.0
    }
}

fn alone(load: impl FnOnce(&Ggml)) -> Loaded {
    static ONE: Mutex<()> = Mutex::new(());
    // a test that failed has nothing half done here
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let g = Ggml::new();
    load(&g);
    Loaded(g, one)
}

fn loaded(threads: u32) -> Loaded {
    alone(|g| g.load(&spec(threads), &asr_model(), Some(&asr_projector())).expect("Qwen3-ASR loads"))
}

/// (start, end, text, language) of each piece
fn hear(g: &Ggml, pcm: &[f32], languages: &[&str], context: &[&str]) -> Vec<(f32, f32, String, Option<String>)> {
    ask(g, pcm, languages, context, false)
}

/// `so_far`: the person is still speaking
fn ask(g: &Ggml, pcm: &[f32], languages: &[&str], context: &[&str], so_far: bool) -> Vec<(f32, f32, String, Option<String>)> {
    let mut got = Vec::new();
    g.run(
        &Job::Transcribe { pcm: pcm.to_vec(), languages: languages.iter().map(|s| s.to_string()).collect(), context: context.iter().map(|s| s.to_string()).collect(), so_far, tell: false },
        &mut |e| {
            if let Event::Segment { start, end, text, lang } = e {
                got.push((start, end, text, lang));
            }
            Flow::Go
        },
    )
    .expect("recognised");
    got
}

#[test]
fn the_recording_is_heard_with_its_capitals_and_stops_and_the_language_is_named() {
    let g = loaded(0);
    let got = hear(&g, &jfk(), &[], &[]);
    assert_eq!(got.len(), 1, "{got:?}");
    let (_, _, text, lang) = &got[0];
    assert!(words(text).contains("ask not what your country can do for you"), "{text:?}");
    assert!(text.starts_with(|c: char| c.is_uppercase()) && text.trim_end().ends_with('.'), "punctuated: {text:?}");
    assert_eq!(lang.as_deref(), Some("en"));
    // told the language, it says the same
    let again = hear(&g, &jfk(), &["en"], &[]);
    assert_eq!(words(&again[0].2), words(text));
}

#[test]
fn a_recording_longer_than_a_window_is_cut_where_it_is_quiet_and_every_part_is_heard() {
    let g = loaded(0);
    let one = jfk();
    let mut long = Vec::new();
    for _ in 0..3 {
        long.extend_from_slice(&one);
        long.extend(std::iter::repeat_n(0.0f32, 16_000));
    }
    let got = hear(&g, &long, &[], &[]);
    assert!(got.len() >= 2, "{} s in more than one window: {got:?}", long.len() / 16_000);
    let all = words(&got.iter().map(|g| g.2.as_str()).collect::<Vec<_>>().join(" "));
    assert_eq!(all.matches("ask not what your country can do for you").count(), 3, "{all}");
    // in order, and none overlapping
    assert!(got.windows(2).all(|p| p[0].1 <= p[1].0 + 0.001));
}

/// What was worked out while the person spoke changes no word of the end, whatever was asked meanwhile, and saves most of
/// its work.
#[test]
fn a_sentence_heard_while_it_was_spoken_is_the_same_at_its_end_and_sooner() {
    let g = loaded(0);
    let pcm = jfk();
    let none = vec![0.0f32; 16_000 * 4];
    let (quiet, expecting) = (hear(&g, &none, &["en"], &[]), hear(&g, &pcm, &["en"], &["Commonty"]));
    let began = Instant::now();
    let alone = hear(&g, &pcm, &["en"], &[]);
    let whole = began.elapsed();
    let mut ends = Vec::new();
    for upto in [&[3.5f32, 6.0, 8.5, 10.3][..], &[1.5, 10.9], &[9.0]] {
        for told in [&["en"][..], &[]] {
            for s in upto {
                ask(&g, &pcm[..(s * 16_000.0) as usize], told, &[], true);
            }
            let began = Instant::now();
            assert_eq!(hear(&g, &pcm, &["en"], &[]), alone, "after {upto:?} {told:?}");
            ends.push(began.elapsed());
        }
    }
    // another sound or other words to expect: nothing of the one before is in it
    ask(&g, &pcm, &["en"], &[], true);
    assert_eq!(hear(&g, &none, &["en"], &[]), quiet);
    ask(&g, &pcm, &["en"], &[], true);
    assert_eq!(hear(&g, &pcm, &["en"], &["Commonty"]), expecting);
    ends.sort();
    eprintln!("alone {whole:?}, at the end of what was heard {ends:?}");
    assert!(ends[ends.len() / 2] < whole * 3 / 4, "alone {whole:?}, after {ends:?}");
}

#[test]
fn silence_is_no_words() {
    let g = loaded(0);
    let got = hear(&g, &vec![0.0f32; 16_000 * 4], &[], &[]);
    assert!(got.iter().all(|g| g.2.trim().is_empty()) || got.is_empty(), "{got:?}");
}

#[test]
fn a_model_that_is_not_a_gguf_with_a_projector_is_refused_and_a_missing_projector_is_a_clear_error() {
    let g = Ggml::new();
    let e = g.load(&spec(0), &asr_model(), Some(std::path::Path::new("/nonexistent/mmproj.gguf"))).unwrap_err().to_string();
    assert!(e.contains("audio part"), "{e}");
}

/// How much slower than an idle machine this one is right now: a fixed piece of arithmetic, timed, against the time it takes on
/// the machine the budget was set on (four cores of a 2.1 GHz Xeon, idle: 0.04 s). A busy builder or a laptop on battery gets
/// its budget stretched to match, up to four times; a build that is slower than the machine explains is still over it.
fn slowness() -> f32 {
    let t = Instant::now();
    let mut x = [1.0f32; 64];
    let mut acc = 0.0f32;
    for i in 0..60_000_000u32 {
        let k = (i & 63) as usize;
        x[k] = x[k] * 1.000_000_1 + 1e-9;
        acc += x[(k + 7) & 63];
    }
    std::hint::black_box(acc);
    (t.elapsed().as_secs_f32() / 0.04).clamp(1.0, 4.0)
}

/// The 11 s recording, on the processor, with the models loaded and warm. It takes 3.5 s on four cores of a 2.1 GHz Xeon; the budget
/// is 6 s (stretched by `slowness`), so a busy machine passes and a build that is slower than that (an engine that lost its fast
/// instruction sets, a window that grew) fails here. `COMMONTY_ASR_BUDGET_S` sets the budget on another machine.
#[test]
fn the_11_second_recording_is_recognised_on_the_processor_within_its_budget() {
    let stated: f32 = std::env::var("COMMONTY_ASR_BUDGET_S").ok().and_then(|v| v.parse().ok()).unwrap_or(6.0);
    let g = loaded(4);
    let pcm = jfk();
    hear(&g, &pcm, &[], &[]); // the first run pays for graphs and caches
    let slow = slowness();
    let budget = stated * slow;
    let mut best = f32::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        let got = hear(&g, &pcm, &[], &[]);
        best = best.min(t.elapsed().as_secs_f32());
        assert!(words(&got[0].2).contains("ask not what your country can do for you"));
    }
    println!("the 11 s recording: {best:.2} s on the processor (budget {stated} s, this machine {slow:.1} times slower than the one it was set on: {budget:.1} s)");
    assert!(best <= budget, "the recognition of the 11 s recording took {best:.2} s, over its budget of {budget:.1} s");
}

/// Reads every `.wav` (16 kHz, 16-bit mono) in `COMMONTY_WAV_DIR` and prints `name<TAB>seconds<TAB>words` for each: for measuring word
/// errors against a reference elsewhere. `COMMONTY_WHISPER_MODEL` (a file) measures Whisper instead of Qwen3-ASR.
#[test]
#[ignore = "a measuring tool: COMMONTY_WAV_DIR"]
fn transcribe_a_folder_of_recordings() {
    let dir = std::path::PathBuf::from(std::env::var("COMMONTY_WAV_DIR").expect("COMMONTY_WAV_DIR"));
    let g = match std::env::var("COMMONTY_WHISPER_MODEL") {
        Ok(w) => {
            alone(|g| g.load(&spec(4), std::path::Path::new(&w), None).unwrap())
        }
        Err(_) => loaded(4),
    };
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "wav")).collect();
    names.sort();
    let (mut audio, mut spent) = (0.0f32, 0.0f32);
    for p in names {
        let bytes = std::fs::read(&p).unwrap();
        let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let pcm: Vec<f32> = bytes[at..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect();
        // as Dictation asks: about what was said so far, while it is spoken, the last time this long before the end
        if let Some(before) = std::env::var("COMMONTY_ASR_SPOKEN").ok().and_then(|s| s.parse::<f32>().ok()) {
            let gap = (before * 16_000.0) as usize;
            for back in (0..3).rev() {
                if let Some(upto) = pcm.len().checked_sub(gap + back * 32_000).filter(|n| *n >= 24_000) {
                    ask(&g, &pcm[..upto], &[], &[], true);
                }
            }
        }
        let t = Instant::now();
        let got = hear(&g, &pcm, &[], &[]);
        let took = t.elapsed().as_secs_f32();
        audio += pcm.len() as f32 / 16_000.0;
        spent += took;
        let lang = got.iter().find_map(|g| g.3.as_deref()).unwrap_or("-");
        println!("RESULT\t{}\t{:.2}\t{}\t{lang}", p.file_stem().unwrap().to_string_lossy(), took, got.iter().map(|g| g.2.as_str()).collect::<Vec<_>>().join(" "));
    }
    println!("TOTAL\t{audio:.1}\t{spent:.1}\t{:.3}", spent / audio);
}

/// What the engine found to compute on and which it takes: the report to ask for where a graphics card seems not to be used.
/// `cargo test -p commonty-ai-engine --test asr -- --ignored --nocapture gpu_report`
#[test]
#[ignore = "a measuring tool"]
fn gpu_report() {
    println!("{}", commonty_ai_engine::gpu_report());
}

/// The speech model on the graphics device the engine picks, if there is one: the same words as on the processor, and the first
/// answer after loading is fast because the cards' programs were made at load. Run where there is a card (or Mesa's software one
/// with `GGML_VK_VISIBLE_DEVICES=0` and `VK_ICD_FILENAMES` of lavapipe, which proves the path and says nothing of speed):
/// `COMMONTY_TEST_GPU=1 cargo test -p commonty-ai-engine --test asr -- --ignored --nocapture on_the_graphics_device`
#[test]
#[ignore = "needs a graphics device: COMMONTY_TEST_GPU=1"]
fn on_the_graphics_device_the_words_are_the_same_and_the_first_answer_is_not_the_slow_one() {
    if std::env::var_os("COMMONTY_TEST_GPU").is_none() {
        return;
    }
    println!("{}", commonty_ai_engine::gpu_report());
    let g = Ggml::new();
    let t = Instant::now();
    // no limit on layers: the strongest device takes them all, or the processor does if there is none
    g.load(&LoadSpec { sha256: "asr".into(), context: 0, slots: 1, gpu_layers: None, cpu_moe: 0, threads: 4 }, &asr_model(), Some(&asr_projector())).expect("loads");
    println!("loaded (graphs and programs made) in {:.1?}", t.elapsed());
    let pcm = jfk();
    let t = Instant::now();
    let first = hear(&g, &pcm, &[], &[]);
    let first_s = t.elapsed().as_secs_f32();
    let t = Instant::now();
    let second = hear(&g, &pcm, &[], &[]);
    let second_s = t.elapsed().as_secs_f32();
    println!("the 11 s recording: first answer {first_s:.2} s, second {second_s:.2} s: {:?}", second[0].2);
    assert!(words(&first[0].2).contains("ask not what your country can do for you"), "{first:?}");
    assert_eq!(words(&first[0].2), words(&second[0].2));
    // the first answer is not the one that pays for the programs: it is not several times the second
    assert!(first_s < second_s * 3.0 + 1.0, "the first answer took {first_s:.2} s, the second {second_s:.2} s");
}
