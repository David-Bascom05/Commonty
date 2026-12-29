//! What another app on the phone gave to be sent as a mail (Phone.kt,
//! share): its words once, its files until the mail being written takes them.
//! In memory, a few minutes at most
use commonty_app_core::commands::{shared, Shared};
use commonty_shared_take::picked::Picked;
use serde_json::Value;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// files nobody took for so long are not somebody's wish any more
const MOST: Duration = Duration::from_secs(10 * 60);

static FILES: Mutex<Option<(Vec<Picked>, Instant)>> = Mutex::new(None);

fn waiting() -> MutexGuard<'static, Option<(Vec<Picked>, Instant)>> {
    FILES.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the phone said was shared, its files kept for `files`: none if nothing was
pub fn came(said: &Value, files: Vec<Picked>) -> Option<Shared> {
    let s = shared(said, files.len())?;
    *waiting() = (!files.is_empty()).then(|| (files, Instant::now()));
    Some(s)
}

/// The files shared last, once
pub fn files() -> Vec<Picked> {
    waiting().take().filter(|(_, at)| at.elapsed() < MOST).map(|(f, _)| f).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_files_are_taken_once() {
        let file = || vec![Picked::new("a.jpg".into(), Some(1), 0, || Err(std::io::ErrorKind::NotFound.into()))];
        assert_eq!(came(&json!({ "ok": true }), vec![]), None);
        assert_eq!(came(&json!({ "subject": "Garden" }), file()).unwrap().files, 1);
        assert_eq!((files().len(), files().len()), (1, 0));
        // another share takes the place of one nobody took
        came(&json!({}), file()).unwrap();
        came(&json!({ "text": "words" }), vec![]).unwrap();
        assert_eq!(files().len(), 0);
    }
}
