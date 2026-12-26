//! One ask a connection: read to its end, answered with lines of JSON.
use crate::ask::MOST;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Connections at once: the storage service holds a device to fewer
const AT_ONCE: usize = 16;

/// The asker's side, written to a line at a time; an error: it went away
pub struct Asker(Mutex<UnixStream>);

impl Asker {
    pub fn say(&self, line: &Value) -> std::io::Result<()> {
        let mut text = line.to_string();
        text.push('\n');
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write_all(text.as_bytes())
    }

    pub fn failed(&self, why: &str) {
        let _ = self.say(&json!({ "type": "error", "error": why }));
    }
}

/// Answers each connection on a thread of its own, for ever
pub fn serve(listener: UnixListener, answer: impl Fn(&[u8], &Asker) + Send + Sync + 'static) {
    let (answer, now) = (Arc::new(answer), Arc::new(AtomicUsize::new(0)));
    for conn in listener.incoming() {
        let Ok(mut conn) = conn else { continue };
        if now.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
            now.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (answer, now) = (answer.clone(), now.clone());
        std::thread::spawn(move || {
            let mut ask = Vec::new();
            // a device that sends no more, or reads no more, holds nothing up
            let read = conn
                .set_read_timeout(Some(Duration::from_secs(30)))
                .and_then(|()| conn.set_write_timeout(Some(Duration::from_secs(30))))
                .and_then(|()| (&mut conn).take(MOST + 1).read_to_end(&mut ask));
            if read.is_ok() {
                answer(&ask, &Asker(Mutex::new(conn)));
            }
            now.fetch_sub(1, Ordering::SeqCst);
        });
    }
}
