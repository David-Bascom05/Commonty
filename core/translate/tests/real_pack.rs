//! `load`, `start`, `feed`, `stop` and `unload` through the engine's own
//! interface to the native libraries, with the shipped pack's list of files.
//! The libraries here are small C stand-ins with the same functions
//! (native/translate.cpp, native/listen.cpp): the models themselves need a
//! phone
#![cfg(target_os = "linux")]

use commonty_translate::{pack, Engine, Error, Event, Lang, Talk};
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;
use std::process::Command;

// each open asks for the files it was named, so a wrong name fails here
const TRANSLATE: &str = r#"
#include <stdio.h>
#include <string.h>
void *commonty_translate_open(const char *model, const char *cache, char *why, size_t room) {
    FILE *f = fopen(model, "rb");
    if (!f) { snprintf(why, room, "no model"); return 0; }
    fclose(f);
    return (void *)1;
}
int commonty_translate_line(void *m, const char *said, size_t n, const char *ask, size_t a, const char *held, size_t h, int last, int (*made)(void *, const char *, size_t), void *whom, char *out, size_t room) {
    made(whom, "Hello", 5);
    return snprintf(out, room, "Hello.");
}
void commonty_translate_close(void *m) {}
"#;
const LISTEN: &str = r#"
#include <stdio.h>
#include <stdint.h>
static int said;
void *commonty_listen_open(const char *a, const char *b, const char *c, const char *d, char *why, size_t room) {
    const char *files[] = { a, b, c, d };
    for (int i = 0; i < 4; i++) {
        FILE *f = fopen(files[i], "rb");
        if (!f) { snprintf(why, room, "no file"); return 0; }
        fclose(f);
    }
    return (void *)1;
}
int commonty_listen_hear(void *m, const int16_t *pcm, size_t n, int end, char *out, size_t room) {
    if (end) { said = 0; return 0; }
    return said++ ? 0 : snprintf(out, room, "\xe4\xbd\xa0\xe5\xa5\xbd\xe3\x80\x82");
}
void commonty_listen_close(void *m) {}
"#;

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
}

// built and opened by its path: the engine's `dlopen` by name then finds it
fn library(dir: &Path, name: &str, source: &str) {
    let (c, so) = (dir.join(format!("{name}.c")), dir.join(name));
    std::fs::write(&c, format!("#include <stddef.h>\n{source}")).unwrap();
    let built = Command::new("cc").args(["-shared", "-fPIC", &format!("-Wl,-soname,{name}"), "-o"]).arg(&so).arg(&c).status().unwrap();
    assert!(built.success());
    let path = CString::new(so.to_str().unwrap()).unwrap();
    // SAFETY: a C string, and a library built here
    assert!(!unsafe { dlopen(path.as_ptr(), 2) }.is_null());
}

fn thread(work: Box<dyn FnOnce() + Send>) -> bool {
    std::thread::spawn(work);
    true
}

#[test]
fn the_real_packs_load_runs_a_talk_and_gives_the_memory_back() {
    let dir = tempfile::tempdir().unwrap();
    library(dir.path(), "libcommonty_translate.so", TRANSLATE);
    library(dir.path(), "libcommonty_listen.so", LISTEN);
    // files of the names and sizes the pack lists, holding nothing
    for f in &pack::pack().files {
        std::fs::File::create(dir.path().join(&f.name)).unwrap().set_len(f.size).unwrap();
    }
    let engine = match Engine::load(dir.path()) {
        Ok(engine) => engine,
        // a machine with less free memory than the real models need
        Err(e @ Error::Memory { .. }) => return eprintln!("not run: {e}"),
        Err(e) => panic!("{e:?}"),
    };
    let talk = Talk { theirs: Lang::Zh, mine: Lang::En, listen_only: false };
    let events = engine.start(talk, &thread).unwrap();
    for _ in 0..4 {
        engine.feed(&[1000; 16_000]);
    }
    engine.stop();
    let events: Vec<Event> = events.iter().collect();
    assert!(events.iter().any(|e| matches!(e, Event::Heard { solid, .. } if solid == "你好。")), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::Translated { solid, .. } if solid == "Hello.")), "{events:?}");
    engine.unload();
    assert_eq!(engine.start(talk, &thread).err(), Some(Error::NotLoaded));
}
