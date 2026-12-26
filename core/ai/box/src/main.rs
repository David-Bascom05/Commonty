//! `commonty-ai-box answer|files --socket <path> --models <folder> --on <mark>`
//! (os/services/ai). Started with the engine's flag it is the engine.
//! It ends when the mark is gone: the owner turned AI off.
fn main() {
    std::process::exit(run());
}

#[cfg(not(unix))]
fn run() -> i32 {
    eprintln!("boxes run Linux");
    2
}

#[cfg(unix)]
fn run() -> i32 {
    use commonty_ai_box::{answer, files, model, socket};
    use commonty_ai_device::{models, worker};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == worker::FLAG) {
        return worker::serve();
    }
    let path = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let (Some(what), Some(at), Some(dir), Some(on)) = (args.first(), path("--socket"), path("--models"), path("--on")) else {
        eprintln!("commonty-ai-box answer|files --socket <path> --models <folder> --on <mark>");
        return 2;
    };
    std::thread::spawn(move || {
        while on.exists() {
            std::thread::sleep(Duration::from_millis(500));
        }
        std::process::exit(0);
    });
    let started = (|| -> std::io::Result<()> {
        let listen = || {
            let _ = std::fs::remove_file(&at);
            std::os::unix::net::UnixListener::bind(&at)
        };
        match what.as_str() {
            "answer" => {
                let a = answer::Answers::new(worker::Worker::new(worker::this_program()), &dir, answer::available, answer::IDLE)?;
                socket::serve(listen()?, move |ask, asker| a.answer(ask, asker));
            }
            "files" => {
                let https = Arc::new(commonty_ai_runtime::fetch::Https::default());
                let f = files::Files::new(&dir, model::suits(models::ram()), https, Duration::from_secs(60), files::LEFT)?;
                socket::serve(listen()?, move |ask, asker| f.answer(ask, asker));
            }
            _ => return Err(std::io::Error::other("answer or files")),
        }
        Ok(())
    })();
    match started {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}: {e}", at.display());
            1
        }
    }
}
