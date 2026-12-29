//! An answer read aloud by speech-dispatcher (docs/design/ai.md, Voice), at a
//! stand-in for it: in a file of its own, as the socket's folder is the whole process's.
#![cfg(target_os = "linux")]
use commonty_app_ai::handle;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// answers as speech-dispatcher 0.12 does; what it is told to say it says until "short" is all there is of it
fn service(l: UnixListener, modules: Arc<Mutex<Vec<&'static str>>>, heard: Sender<String>) {
    for s in l.incoming().flatten() {
        let (modules, heard) = (modules.clone(), heard.clone());
        std::thread::spawn(move || {
            let (mut out, mut speaks) = (s.try_clone().unwrap(), None::<String>);
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                let line = line.trim_end_matches('\r').to_string();
                if let Some(text) = &mut speaks {
                    if line != "." {
                        text.push_str(&line);
                        continue;
                    }
                    let text = speaks.take().unwrap();
                    let _ = write!(out, "225-7\r\n225 OK MESSAGE QUEUED\r\n");
                    if text != "Never begins" {
                        let _ = write!(out, "701-7\r\n701-1\r\n701 BEGIN\r\n");
                    }
                    if text.contains("short") {
                        let _ = write!(out, "702-7\r\n702-1\r\n702 END\r\n");
                    }
                    let _ = heard.send(text);
                    continue;
                }
                let _ = match line.as_str() {
                    "LIST OUTPUT_MODULES" => write!(out, "{}250 OK MODULE LIST SENT\r\n", modules.lock().unwrap().iter().map(|m| format!("250-{m}\r\n")).collect::<String>()),
                    "LIST SYNTHESIS_VOICES" => write!(out, "249-Afrikaans\taf\tnone\r\n249-Afrikaans+Adam\taf\tAdam\r\n249-English (Caribbean)\ten-029\tnone\r\n249-English (America)\ten-US\tnone\r\n249 OK VOICE LIST SENT\r\n"),
                    "SPEAK" => { speaks = Some(String::new()); write!(out, "230 OK RECEIVING DATA\r\n") }
                    "CANCEL SELF" => { let _ = heard.send(line.clone()); write!(out, "213 OK CANCELED\r\n") }
                    "QUIT" => break,
                    l if l.starts_with("SET SELF SYNTHESIS_VOICE") => { let _ = heard.send(line.clone()); write!(out, "209 OK VOICE SET\r\n") }
                    _ => write!(out, "216 OK SET\r\n"),
                };
            }
        });
    }
}

#[test]
fn it_reads_here_only_and_is_silent_when_stopped_or_locked() {
    let tmp = tempfile::tempdir().unwrap();
    std::env::set_var("XDG_RUNTIME_DIR", tmp.path());
    // none is started here either: the machine's own is not asked
    std::env::set_var("PATH", tmp.path());
    let (tell, told) = channel::<Value>();
    let tell = Mutex::new(tell);
    commonty_app_ai::tell_through(Box::new(move |v| { let _ = tell.lock().unwrap().send(v.clone()); }));
    commonty_app_ai::register();
    let d = alone(&tmp.path().join("app"));
    d.unlock(Some(PIN)).unwrap();
    let ask = |action: Value| handle(&d, &action);
    let none = json!({ "voices": [] });
    assert_eq!(ask(json!({ "do": "voices" })).unwrap(), none, "not installed");

    std::fs::create_dir(tmp.path().join("speech-dispatcher")).unwrap();
    let modules = Arc::new(Mutex::new(vec!["espeak-ng", "pico-generic"]));
    let (tx, heard) = channel();
    let l = UnixListener::bind(tmp.path().join("speech-dispatcher/speechd.sock")).unwrap();
    let has = modules.clone();
    std::thread::spawn(move || service(l, has, tx));
    let say = |run: u64, text: &str| ask(json!({ "do": "say", "run": run, "module": "espeak-ng", "voice": "English (America)", "text": text }));
    let next = |of: &Receiver<String>| of.recv_timeout(Duration::from_secs(20)).unwrap();
    let aloud = || loop {
        let v = told.recv_timeout(Duration::from_secs(20)).unwrap();
        if v.get("aloud").is_some() { return v }
    };

    // with a module that may ask a server, or puts the words on a command line, nothing is said, whichever voice is asked for
    assert_eq!(ask(json!({ "do": "voices" })).unwrap(), none);
    say(1, "short").unwrap();
    assert_eq!(aloud()["error"], "no such voice");
    assert!(heard.try_recv().is_err());

    *modules.lock().unwrap() = vec!["espeak-ng"];
    let all = ask(json!({ "do": "voices" })).unwrap();
    assert_eq!(all["voices"].as_array().unwrap().iter().map(|v| (v["lang"].as_str().unwrap(), v["default"].as_bool().unwrap())).collect::<Vec<_>>(), [("en-US", true), ("af", true), ("en-029", false)]);

    // no text can end its own message and be a command
    say(2, ".short\r\n.\r\nCANCEL SELF").unwrap();
    assert_eq!(next(&heard), "SET SELF SYNTHESIS_VOICE English (America)");
    assert_eq!(next(&heard), "..short  .  CANCEL SELF");
    assert_eq!(aloud(), json!({ "aloud": 2, "error": null }));
    assert!(ask(json!({ "do": "say", "run": 2, "module": "espeak-ng", "voice": "x\r\nSPEAK", "text": "short" })).is_err());

    // stopped: silent, and a piece that comes late for that reading is not said
    say(3, "Long").unwrap();
    assert_eq!([next(&heard), next(&heard)][1], "Long");
    ask(json!({ "do": "hush", "run": 3 })).unwrap();
    assert_eq!(next(&heard), "CANCEL SELF");
    say(3, "Late").unwrap();

    // its module crashed, of which the service says nothing: the reading ends, and says so
    for (run, text) in [(4, "Never begins"), (5, "Never ends")] {
        say(run, text).unwrap();
        assert_eq!([next(&heard), next(&heard)][1], text);
        assert_eq!(aloud(), json!({ "aloud": run, "error": "the voice stopped" }));
        assert_eq!(next(&heard), "CANCEL SELF");
    }

    // locked: silent, though nobody said so to the page
    say(6, "Long too").unwrap();
    assert_eq!([next(&heard), next(&heard)][1], "Long too");
    d.lock(Why::Asked);
    assert_eq!(next(&heard), "CANCEL SELF");
    assert_eq!(say(7, "Locked").unwrap_err(), "locked");
    std::thread::sleep(Duration::from_millis(300));
    assert!(heard.try_iter().all(|l| l.starts_with("SET ")) && told.try_iter().all(|v| v.get("aloud").is_none()));
}

/// At the speech service of this computer, heard: `cargo test -p commonty-app-ai --test aloud -- --ignored`
#[test]
#[ignore = "needs speech-dispatcher, and is heard"]
fn it_reads_at_the_real_service() {
    let tmp = tempfile::tempdir().unwrap();
    let (tell, told) = channel::<Value>();
    let tell = Mutex::new(tell);
    commonty_app_ai::tell_through(Box::new(move |v| { let _ = tell.lock().unwrap().send(v.clone()); }));
    commonty_app_ai::register();
    let d = alone(&tmp.path().join("app"));
    d.unlock(Some(PIN)).unwrap();
    let all = handle(&d, &json!({ "do": "voices" })).unwrap();
    let v = &all["voices"][0];
    eprintln!("{} voices, first {v}", all["voices"].as_array().unwrap().len());
    let say = |run: u64, text: &str| handle(&d, &json!({ "do": "say", "run": run, "module": v["module"], "voice": v["name"], "text": text })).unwrap();
    say(1, "Measure the shelf twice.");
    assert_eq!(told.recv_timeout(Duration::from_secs(20)).unwrap(), json!({ "aloud": 1, "error": null }));
    say(2, &"This goes on for long. ".repeat(40));
    std::thread::sleep(Duration::from_secs(1));
    d.lock(Why::Asked);
    assert!(told.recv_timeout(Duration::from_secs(2)).is_err(), "silent, and nothing more is told");
}
