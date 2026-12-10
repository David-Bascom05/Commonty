//! The converter service (os/services/movies): `commonty-movies-convert
//! serve --socket <path> [--uids <first>-<last>] [--ffmpeg <path>]
//! [--encoder software|vaapi|nvenc|qsv]`. With `--uids`, each conversion's
//! ffmpeg runs as a user id of the range no other running conversion has.
//! The piece server is the only one that connects (the socket's group).
#[cfg(unix)]
fn main() {
    use commonty_movies_convert::order::{self, Kind};
    use commonty_movies_convert::plan::Encoder;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    // conversions at once; the unit's memory and processor caps hold the rest
    const MOST: usize = 3;
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    if args.get(1).map(String::as_str) != Some("serve") {
        eprintln!("usage: commonty-movies-convert serve --socket <path> [--ffmpeg <path>] [--encoder software|vaapi|nvenc|qsv]");
        std::process::exit(2);
    }
    let Some(socket) = flag("--socket") else {
        eprintln!("say where the socket is: --socket <path>");
        std::process::exit(2);
    };
    let uids = match flag("--uids") {
        Some(r) => match commonty_movies_convert::sandbox::Uids::parse(&r) {
            Some(u) => Some(Arc::new(u)),
            None => {
                eprintln!("not a range of user ids: {r}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let ffmpeg = flag("--ffmpeg").unwrap_or_else(|| "ffmpeg".into());
    let enc = match flag("--encoder").as_deref().unwrap_or("software") {
        "software" => Encoder::Software,
        "vaapi" => Encoder::Vaapi,
        "nvenc" => Encoder::Nvenc,
        "qsv" => Encoder::Qsv,
        other => {
            eprintln!("not an encoder: {other}");
            std::process::exit(2);
        }
    };
    // a socket left by the last run
    let _ = std::fs::remove_file(&socket);
    let listener = match std::os::unix::net::UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("the socket {socket}: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o660)) {
        eprintln!("the socket {socket}: {e}");
        std::process::exit(1);
    }
    eprintln!("converting on {socket}");
    let running = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let Ok(mut conn) = conn else { continue };
        if running.fetch_add(1, Ordering::SeqCst) >= MOST {
            running.fetch_sub(1, Ordering::SeqCst);
            let _ = order::write_frame(&mut conn, Kind::Fail, b"this box is converting all it can");
            continue;
        }
        let held = match &uids {
            Some(u) => match u.take() {
                Some(g) => Some(g),
                None => {
                    running.fetch_sub(1, Ordering::SeqCst);
                    let _ = order::write_frame(&mut conn, Kind::Fail, b"this box is converting all it can");
                    continue;
                }
            },
            None => None,
        };
        let (running, ffmpeg) = (running.clone(), ffmpeg.clone());
        std::thread::spawn(move || {
            let uid = held.as_ref().map(|g| g.id);
            if let Err(e) = commonty_movies_convert::daemon::serve_one(conn, &ffmpeg, enc, uid) {
                eprintln!("a conversion ended: {e}");
            }
            running.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("the converter service runs on a box");
    std::process::exit(2);
}
