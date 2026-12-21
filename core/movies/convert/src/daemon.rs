//! The converter service on a box (movies.md, Playing): one conversion per
//! connection on its unix socket. The piece server sends Start; ffmpeg reads
//! the video from a session on 127.0.0.1 that answers only its own sockets
//! (serve.rs), each range asked of the piece server (Range, then Bytes or
//! RangeFailed); what ffmpeg makes goes back as Piece frames, then End or
//! Fail. The service holds no key and reads no storage; systemd keeps it to
//! its own user, no home, a read-only system, loopback only and a memory
//! and processor cap (os/services/movies). The connection closing stops
//! ffmpeg.
use crate::order::{self, Kind, Start};
use crate::plan::{self, Encoder, Target};
use crate::segments::{Piece, Segments};
use crate::{sandbox, serve};
use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// A range waits this long for its bytes.
pub const RANGE_WAIT: Duration = Duration::from_secs(60);

type Waiting = Arc<Mutex<Option<HashMap<u32, mpsc::Sender<Result<Vec<u8>, String>>>>>>;

/// One conversion on `stream`, until it ends or the stream closes. `uid`:
/// the user id (and group) its ffmpeg runs as, its own while it runs, and
/// the only one its session answers; None: this process's own children
/// (tests, and where ids cannot be changed).
pub fn serve_one(stream: UnixStream, ffmpeg: &str, enc: Encoder, uid: Option<u32>) -> Result<(), String> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let start = match order::read_frame(&mut r).map_err(|e| e.to_string())? {
        Some((Kind::Start, b)) => Start::decode(&b)?,
        _ => return Err("no start".into()),
    };
    stream.set_read_timeout(None).map_err(|e| e.to_string())?;
    let w = Arc::new(Mutex::new(BufWriter::new(stream.try_clone().map_err(|e| e.to_string())?)));
    let fail = |w: &Mutex<BufWriter<UnixStream>>, why: &str| {
        let _ = order::write_frame(&mut *w.lock().unwrap_or_else(|e| e.into_inner()), Kind::Fail, why.as_bytes());
    };
    if start.total == 0 {
        fail(&w, "an empty video");
        return Err("an empty video".into());
    }
    let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
    // the piece server closed the connection: the app stopped waiting for
    // this conversion (it plays from elsewhere, or the window closed), so
    // ffmpeg's cut-short output is no failure of this box's
    let left = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let child: Arc<Mutex<Option<std::process::Child>>> = Arc::default();
    // the piece server's answers, until it goes: then ffmpeg goes too
    {
        let (waiting, child, left) = (waiting.clone(), child.clone(), left.clone());
        std::thread::spawn(move || {
            loop {
                match order::read_frame(&mut r) {
                    Ok(Some((Kind::Bytes, b))) => answer(&waiting, &b, true),
                    Ok(Some((Kind::RangeFailed, b))) => answer(&waiting, &b, false),
                    _ => break,
                }
            }
            waiting.lock().unwrap_or_else(|e| e.into_inner()).take();
            left.store(true, Ordering::SeqCst);
            if let Some(c) = child.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                let _ = c.kill();
            }
        });
    }
    let next = Arc::new(AtomicU32::new(0));
    let (w2, waiting2, total) = (w.clone(), waiting.clone(), start.total);
    let read: serve::Ranges = Arc::new(move |at, len| {
        let len = len.min(order::MOST_RANGE).min(total.saturating_sub(at));
        if len == 0 {
            return Ok(Vec::new());
        }
        let id = next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        waiting2.lock().unwrap_or_else(|e| e.into_inner()).as_mut().ok_or("the piece server went")?.insert(id, tx);
        order::write_frame(&mut *w2.lock().unwrap_or_else(|e| e.into_inner()), Kind::Range, &order::range_body(id, at, len)).map_err(|e| e.to_string())?;
        let got = rx.recv_timeout(RANGE_WAIT).map_err(|_| "no bytes from the piece server".to_string())?;
        if let Some(m) = waiting2.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            m.remove(&id);
        }
        let b = got?;
        if b.len() as u64 > len {
            return Err("more bytes than asked".into());
        }
        Ok(b)
    });
    let pid = Arc::new(OnceLock::new());
    let peer = match uid { Some(u) => serve::Peer::Uid(u), None => serve::Peer::Process(pid.clone()) };
    let session = serve::start([127, 0, 0, 1].into(), start.total, "application/octet-stream", read, peer).map_err(|e| e.to_string())?;
    let target = Target { height: start.height.clamp(240, 1080), kbps: start.kbps.clamp(300, 20_000) };
    let copy = plan::Copy::from_byte(start.copy);
    let args = match plan::args_copying(&session.url, &start.container, enc, target, start.from_ms as f64 / 1000.0, None, order::burn_of(start.burn), copy) {
        Ok(a) => a,
        Err(e) => {
            fail(&w, &e);
            return Err(e);
        }
    };
    let mut cmd = match uid {
        #[cfg(target_os = "linux")]
        Some(u) => sandbox::as_user(ffmpeg, &args, u, u),
        // capabilities and prctl are Linux's: a box's own users are there
        #[cfg(not(target_os = "linux"))]
        Some(_) => {
            let e = "a conversion as its own user runs on a Linux box".to_string();
            fail(&w, &e);
            return Err(e);
        }
        None => sandbox::limited(ffmpeg, &args),
    };
    let mut c = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let _ = pid.set(c.id());
    let out = c.stdout.take().ok_or("no output")?;
    *child.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
    let mut s = if plan::retimes(start.from_ms as f64 / 1000.0, order::burn_of(start.burn), copy) { Segments::retimed(out) } else { Segments::new(out) };
    let began = std::time::Instant::now();
    let mut sent = 0usize;
    let ended = loop {
        match s.next_piece() {
            Ok(Some(Piece::Init(b) | Piece::Media(b))) => {
                sent += 1;
                // how long the first picture took here, in the box's log
                if sent == 2 { eprintln!("a conversion's first picture after {} ms", began.elapsed().as_millis()); }
                if order::write_frame(&mut *w.lock().unwrap_or_else(|e| e.into_inner()), Kind::Piece, &b).is_err() {
                    break Err("the piece server went".to_string());
                }
            }
            Ok(None) => break Ok(()),
            Err(e) => break Err(e.to_string()),
        }
    };
    let taken = child.lock().unwrap_or_else(|e| e.into_inner()).take();
    let ended = match taken {
        // ffmpeg's own end says whether the end was the film's
        Some(mut c) if ended.is_ok() => match c.wait() {
            Ok(st) if st.success() => Ok(()),
            _ => Err("ffmpeg could not convert this".to_string()),
        },
        Some(mut c) => {
            let _ = c.kill();
            let _ = c.wait();
            ended
        }
        None => ended,
    };
    drop(session);
    let ended = match ended {
        Err(_) if left.load(Ordering::SeqCst) => Err(format!("the app stopped waiting after {} ms, {sent} pieces sent", began.elapsed().as_millis())),
        e => e,
    };
    let mut g = w.lock().unwrap_or_else(|e| e.into_inner());
    let _ = match &ended {
        Ok(()) => order::write_frame(&mut *g, Kind::End, b""),
        Err(e) => order::write_frame(&mut *g, Kind::Fail, e.as_bytes()),
    };
    let _ = g.flush();
    let _ = g.get_ref().shutdown(std::net::Shutdown::Both);
    ended
}

fn answer(waiting: &Waiting, b: &[u8], ok: bool) {
    let Ok((id, rest)) = order::split_id(b) else { return };
    let tx = waiting.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&id));
    if let Some(tx) = tx {
        let _ = tx.send(if ok { Ok(rest.to_vec()) } else { Err(String::from_utf8_lossy(rest).into_owned()) });
    }
}
