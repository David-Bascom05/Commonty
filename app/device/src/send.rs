//! Sending what was saved (docs/design/storage.md, Sending a save): every
//! app's save is noted by the storage client (writes.rs), and this one loop
//! seals it, puts it on the boxes and then tells the other devices, a moment
//! after the writes pause. Nothing saved: nothing sent. The window's state
//! does not matter; while locked nothing goes, and what waits is kept and
//! sent after the next unlock.

use crate::device::Device;
use commonty_app_core::commands::Uploads;
use commonty_storage::writes::Writes;
use commonty_storage::Client;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// a burst is taken as one: sent once the writes pause this long
const GATHER: Duration = Duration::from_millis(1200);
/// and at the latest this long after its first write
const MOST: Duration = Duration::from_secs(4);
/// nothing stored yet is said only after this long: a new account's first
/// send takes a few seconds
const QUIET: Duration = Duration::from_secs(15);
/// during a long upload the others are told this often what has arrived, so
/// a small save is not held behind a large one
const TELL_EVERY: Duration = Duration::from_secs(10);
/// how long closing the window or quitting waits for what is left to send
// while nothing at all of theirs is stored yet (a new account the boxes may
// not have heard of), the longest pause between tries, and for how long
const NEW_PAUSE: Duration = Duration::from_secs(10);
const NEW_FOR: Duration = Duration::from_secs(10 * 60);
pub const BEFORE_CLOSE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Sender {
    running: AtomicBool,
    status: Mutex<Uploads>,
    /// calls of `send_now` waiting: no gathering pause while there are any
    hurry: AtomicUsize,
    /// calls made, to cut short the pause after a failed send
    asked: AtomicU64,
    /// sends that failed
    failures: AtomicU64,
    /// the first wait after a send that failed, in ms (0: core's, doubling
    /// from there as a box away is asked again); tests shorten it
    pub retry_ms: AtomicU64,
    /// what the last send waited for of its own accord, and what the one
    /// before it took: tests look at this, not at how fast a disk is
    #[cfg(test)]
    pub(crate) paused: Mutex<Paused>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Paused {
    /// from the burst's first write, for more of it
    pub burst: Duration,
    /// and beyond that, for a slow send before it, from its end
    pub slow: Duration,
    /// that send's time
    pub after: Duration,
    last: Option<(Instant, Duration)>,
}

impl Sender {
    pub fn status(&self) -> Uploads {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[cfg(test)]
    pub(crate) fn paused(&self) -> Paused {
        *self.paused.lock().unwrap()
    }

    #[cfg(test)]
    pub(crate) fn failures(&self) -> u64 {
        self.failures.load(Ordering::SeqCst)
    }

    /// What the storage just opened said of its newest saves
    pub(crate) fn opened(&self, damaged_at: Option<u64>, now: u64) {
        self.set(|s| s.damaged = damaged_at.is_some_and(|at| now.saturating_sub(at) < 7 * 86_400));
    }

    /// How many files are not on the boxes and cannot be sent from here
    pub(crate) fn missing(&self, files: usize) {
        self.set(|s| s.missing = files);
    }

    fn set(&self, f: impl FnOnce(&mut Uploads)) {
        f(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

struct Look {
    at: Option<commonty_storage::client::Look>,
    not_before: Instant,
}

struct Off<'a>(&'a AtomicBool);

impl Drop for Off<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

// `why`: the boxes that do not answer or refuse, with what each said
fn waits_for(what: &str, why: Option<String>) -> String {
    match why {
        Some(why) => format!("saved here, waiting for {what} ({why})"),
        None => format!("saved here, waiting for {what}"),
    }
}

impl Device {
    /// Whether the uploader runs
    pub fn uploading(&self) -> bool {
        self.sender.running.load(Ordering::SeqCst)
    }

    /// The uploader: one runs at a time, while unlocked. Sealed bundles go up
    /// one at a time, the client held only between the steps (storage's
    /// upload.rs), so reads and saves never wait on an upload; a sync leaves
    /// them to this. A box away is tried again later, longer each time
    pub fn upload_loop(&self) {
        if self.sender.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let _off = Off(&self.sender.running);
        let mut wait = 0u64;
        // the bundle that last failed: the next try is the one after it
        let mut failed: Option<[u8; 32]> = None;
        // cached bundles found not whole on the boxes, and when: asked again later
        let mut unsure: std::collections::HashMap<[u8; 32], Instant> = Default::default();
        // cached bundles that do not read here: they stay
        let mut kept: std::collections::HashSet<[u8; 32]> = Default::default();
        let mut not_before = Instant::now();
        // the look for pieces missing on the boxes, under way
        let mut look = Look { at: None, not_before: Instant::now() };
        // since when something waits with nothing at all on the boxes
        let mut unstored: Option<Instant> = None;
        loop {
            if crate::hooks::stopping() {
                return;
            }
            // the apps' saves that are due go into storage first (saves.rs)
            let saves_wait = self.give_saves();
            let Ok((writes, count, unsent, waiting, stored)) = self.with_client_mut_bg(|c| {
                c.upload_elsewhere = true;
                let writes = c.writes();
                let count = writes.now().count;
                Ok((writes, count, c.unsent(), c.waiting_uploads(), c.stored_any()))
            }) else {
                return;
            };
            unstored = (unsent && !stored).then(|| unstored.unwrap_or_else(Instant::now));
            self.sender.set(|s| {
                s.waiting = waiting.max(unsent as usize);
                s.unstored = unstored.is_some_and(|at| at.elapsed() >= QUIET);
            });
            // a Worker that has not taken the account yet: asked again
            self.tell_due();
            if !unsent {
                wait = 0;
                self.reclaim_cache(&mut unsure, &mut kept);
                self.look_a_while(&mut look, !unsure.is_empty(), || writes.now().count != count);
                writes.wait(count, Duration::from_secs(if saves_wait { 1 } else { 5 }));
                continue;
            }
            self.gather(&writes, not_before);
            let asked = self.sender.asked.load(Ordering::SeqCst);
            let began = Instant::now();
            match self.send_round(&writes, &mut failed) {
                Ok(true) => {
                    wait = 0;
                    failed = None;
                    // a slow send (a large catalog, a slow link) is not
                    // followed at once by another
                    let took = began.elapsed();
                    not_before = Instant::now() + (took * 3).min(Duration::from_secs(60));
                    #[cfg(test)]
                    {
                        self.sender.paused.lock().unwrap().last = Some((Instant::now(), took));
                    }
                    self.sender.set(|s| {
                        s.error = None;
                    });
                    self.reclaim_cache(&mut unsure, &mut kept);
                }
                // a sync has the client: its turn first
                Ok(false) => std::thread::sleep(Duration::from_millis(200)),
                Err(e) => {
                    eprintln!("upload: {e}");
                    self.upload_log(&e);
                    self.sender.set(|s| s.error = Some(e.clone()));
                    self.sender.failures.fetch_add(1, Ordering::SeqCst);
                    wait = commonty_app_core::sync::next_wait(wait);
                    let short = self.sender.retry_ms.load(Ordering::SeqCst);
                    let mut pause = if short > 0 { Duration::from_millis(short) } else { Duration::from_secs(wait) };
                    if unstored.is_some_and(|at| at.elapsed() < NEW_FOR) {
                        pause = pause.min(NEW_PAUSE);
                    }
                    let began = Instant::now();
                    // cut short once a Worker takes the account: what was
                    // refused goes now
                    while began.elapsed() < pause && !crate::hooks::stopping() && self.sender.asked.load(Ordering::SeqCst) == asked {
                        std::thread::sleep(pause.min(Duration::from_millis(200)));
                        if self.tell_due() {
                            wait = 0;
                            break;
                        }
                    }
                    // nothing stored yet: a box that refused this account
                    // takes it from a sync, which the clock's sync loop may
                    // not run for minutes (never behind the window). So too
                    // while the unlock's sync, before which nothing goes up,
                    // has not reached a box
                    let held = self.with_client_mut_bg(|c| Ok(c.take_in_first)).unwrap_or(false);
                    if held || unstored.is_some_and(|at| at.elapsed() < NEW_FOR) {
                        if let Some(Err(e)) = commonty_storage_net::relay_budget::background(|| self.sync_steps()) {
                            eprintln!("sync before a send: {e}");
                        }
                    }
                }
            }
        }
    }

    // App 0.13 and before could record a save as stored whose pieces a sync
    // had just deleted (storage's missing.rs). Asked of the boxes for up to a
    // second each time the uploader has nothing to send, and no longer once
    // something was saved, so it is never beside a person's own upload
    fn look_a_while(&self, look: &mut Look, unsure: bool, saved: impl Fn() -> bool) {
        const AGAIN: Duration = Duration::from_secs(3600);
        if look.at.is_none() {
            if Instant::now() < look.not_before {
                return;
            }
            look.at = self.with_client(|c| Ok(if c.look_due(unsure) { c.look_for_pieces() } else { None })).unwrap_or(None);
        }
        let Some(at) = look.at.as_mut() else {
            look.not_before = Instant::now() + AGAIN;
            return;
        };
        let began = Instant::now();
        let more = loop {
            match commonty_storage_net::relay_budget::background(|| at.step()) {
                Ok(true) if began.elapsed() < Duration::from_secs(1) && !saved() && !crate::hooks::stopping() => {}
                r => break r,
            }
        };
        match more {
            Ok(true) => return,
            Ok(false) => {}
            // a box away: from the start later, nothing is said of anything
            Err(_) => {
                *look = Look { at: None, not_before: Instant::now() + AGAIN };
                return;
            }
        }
        let done = look.at.take();
        look.not_before = Instant::now() + AGAIN;
        let Ok(short) = self.with_client(|c| Ok(done.as_ref().map(|l| c.short_of(l)).unwrap_or_default())) else { return };
        let mut short = short;
        let mut all_sent = true;
        for s in &mut short {
            if crate::hooks::stopping() || self.session().is_none() {
                return;
            }
            let Ok(Some(r)) = self.with_client(|c| Ok(c.resend(s))) else { continue };
            match r.send() {
                Ok(()) => {}
                // the copy here is damaged too: the file is to be named
                Err(commonty_storage::Error::Tampered(_)) => s.cached = false,
                Err(e) => {
                    self.upload_log(&format!("pieces missing on the boxes, not sent again yet: {e}"));
                    all_sent = false;
                }
            }
        }
        if let Err(e) = self.with_client_home(|c| c.note_look(&short, all_sent).map_err(|e| e.to_string())) {
            eprintln!("pieces missing on the boxes, not noted: {e}");
        }
        // what status() says of it, from here
        let _ = self.with_client(|c| {
            self.note_lost(c);
            Ok(())
        });
    }

    fn tell_due(&self) -> bool {
        let taken = self.with_client(|c| Ok(self.net.tell(c))).unwrap_or(false);
        if taken {
            // everything a sync does, at its next turn
            self.sync_soon();
        }
        taken
    }

    // the pause that makes a burst one send
    fn gather(&self, writes: &Writes, not_before: Instant) {
        while self.sender.hurry.load(Ordering::SeqCst) == 0 && !crate::hooks::stopping() {
            let w = writes.now();
            let burst = match (w.first, w.last) {
                (Some(first), Some(last)) => (last + GATHER).min(first + MOST),
                // saved in an earlier sitting: nothing to wait for
                _ => Instant::now(),
            };
            let due = burst.max(not_before);
            #[cfg(test)]
            {
                let mut paused = self.sender.paused.lock().unwrap();
                paused.burst = w.first.map(|first| burst - first).unwrap_or_default();
                let (ended, took) = paused.last.unwrap_or((burst, Duration::ZERO));
                paused.slow = due.saturating_duration_since(burst.max(ended));
                paused.after = took;
            }
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }

    // status() names the files in it from the same hold of the client on
    fn set_apart(&self, bundle: &[u8; 32]) -> Result<bool, String> {
        self.with_client_mut_bg(|c| {
            let apart = c.set_apart(bundle);
            self.note_lost(c);
            apart.map_err(|e| e.to_string())
        })
    }

    // One send: seal, upload, commit, then tell. In that order, so another
    // device is told of a change once it can read it
    pub(crate) fn send_round(&self, writes: &Arc<Writes>, failed: &mut Option<[u8; 32]>) -> Result<bool, String> {
        let count = writes.now().count;
        // `count` is of the client this round began with: the next sitting's
        // counts anew, and is told by a round of its own
        let same = |c: &Client| Arc::ptr_eq(writes, &c.writes());
        let held = self.with_client_mut_bg(|c| {
            c.seal_open().map_err(|e| e.to_string())?;
            Ok(c.take_in_first.then(|| c.left_out()))
        })?;
        // nothing goes up before the sitting's first sync. Asked once, at the
        // start: a sync that ends during this round must not make it a send
        if let Some(why) = held {
            return Err(waits_for("the first sync", why));
        }
        let mut uploaded = false;
        let mut told_at = Instant::now();
        while let Some(job) = self.with_client_mut_bg(|c| Ok(c.take_upload_after(failed.as_ref())))? {
            let bundle = job.bundle();
            let step = || -> Result<(), String> {
                let p = match job.prepare() {
                    Err(commonty_storage::Error::Tampered(_) | commonty_storage::Error::Corrupt(_)) if self.set_apart(&bundle)? => return Ok(()),
                    p => p.map_err(|e| e.to_string())?,
                };
                if !self.with_client_mut_bg(|c| c.start_upload(&p).map_err(|e| e.to_string()))? {
                    return Ok(());
                }
                if let Err(e) = p.send() {
                    self.with_client_mut_bg(|c| c.upload_failed(&p, &e).map_err(|e| e.to_string()))?;
                    return Err(e.to_string());
                }
                for w in self.with_client_mut_bg(|c| c.finish_upload(p).map_err(|e| e.to_string()))? {
                    eprintln!("upload: {w}");
                }
                Ok(())
            };
            if let Err(e) = step() {
                *failed = Some(bundle);
                return Err(e);
            }
            uploaded = true;
            if told_at.elapsed() >= TELL_EVERY {
                let _ = self.with_client_away(|c| if same(c) { c.send_catalog(count).map_err(|e| e.to_string()) } else { Ok(false) });
                told_at = Instant::now();
            }
        }
        #[cfg(test)]
        {
            let step = self.before_tell.lock().unwrap().take();
            if let Some(step) = step {
                step();
            }
        }
        let told = self.with_client_away(|c| {
            if !same(c) {
                return Ok(None);
            }
            #[cfg(test)]
            {
                let pause = self.before_told.lock().unwrap().clone();
                if let Some(pause) = pause {
                    pause.wait();
                    pause.wait();
                }
            }
            // nothing new to upload (a delete, a rename): its recovery commit
            // is a flush's (finish_upload's otherwise)
            let flushed = if uploaded { Ok(()) } else { c.flush().map(|_| ()) };
            // one saved again or deleted is missing no longer, from this send on
            if flushed.is_ok() && self.sender.status().missing > 0 {
                self.note_lost(c);
            }
            match flushed.and_then(|()| c.send_catalog(count)) {
                // locked and unlocked meanwhile: no failure of this sitting's
                Err(_) if c.replaced() => Ok(None),
                r => r.map(Some).map_err(|e| e.to_string()),
            }
        });
        match told.and_then(Result::transpose) {
            None => Ok(false),
            Some(Ok(true)) => Ok(true),
            // flush closed what was written meanwhile: the next round's
            Some(Ok(false)) if self.with_client_mut_bg(|c| Ok(c.writes().now().count != count))? => Ok(false),
            Some(Ok(false)) => Err(waits_for("a box", self.with_client_mut_bg(|c| Ok(c.left_out()))?)),
            Some(Err(e)) => Err(e),
        }
    }

    /// Send what was written now, and return once it is stored: everything
    /// saved on this device before the call is on the boxes and the other
    /// devices told. For whoever must know (a backup, an import, a lock or
    /// quit). No gathering pause, and a pause after a failed send is cut
    /// short. Err says why not: a send failed, the device locked, or `most`
    /// passed. Nothing is dropped then: the sender goes on with it.
    ///
    /// Blocks: never call it on the window's thread, nor while holding the
    /// client (`with_client`), which the sender needs
    pub fn send_now(&self, most: Duration) -> Result<(), String> {
        let (writes, target) = self.with_client_mut_bg(|c| {
            c.ask_send().map_err(|e| e.to_string())?;
            let writes = c.writes();
            let target = writes.now().count;
            Ok((writes, target))
        })?;
        let failures = self.sender.failures.load(Ordering::SeqCst);
        self.sender.hurry.fetch_add(1, Ordering::SeqCst);
        self.sender.asked.fetch_add(1, Ordering::SeqCst);
        let began = Instant::now();
        let out = loop {
            if writes.now().done >= target {
                break self.none_missing();
            }
            if self.sender.failures.load(Ordering::SeqCst) != failures {
                break Err(self.sender.status().error.unwrap_or_else(|| "saved here, waiting for a box".into()));
            }
            if let Err(e) = self.with_client(|_| Ok(())) {
                break Err(e);
            }
            // the sender is started with the unlock: given a moment
            if !self.uploading() && began.elapsed() > Duration::from_millis(500) {
                break Err("saved here: nothing is sending".into());
            }
            if began.elapsed() >= most {
                break Err("saved here, still being sent".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        self.sender.hurry.fetch_sub(1, Ordering::SeqCst);
        out
    }

    // what send_now answers once nothing waits. From the sender's own count,
    // set in the hold that sets a bundle apart, so a lock in between hides none
    pub(crate) fn none_missing(&self) -> Result<(), String> {
        match self.sender.status().missing {
            0 => Ok(()),
            _ => Err("sent, but some files are not on your boxes: see Settings, Storage".into()),
        }
    }

    /// Before the window closes or the app quits: what waits is sent first,
    /// for at most `most`. Nothing is dropped: what did not go stays, and is
    /// sent after the next unlock. False when something still waits
    pub fn send_before_close(&self, most: Duration) -> bool {
        crate::hooks::closing(self);
        let began = Instant::now();
        if self.sender.status().error.is_none() {
            let d = self.clone();
            let _ = crate::reads::within(most, move || {
                d.give_all_saves();
                crate::held::give_all(&d);
                while crate::held::waits(&d) && d.this_sitting().is_some() && began.elapsed() < most {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(())
            });
        }
        let unsent = || crate::held::waits(self) || self.with_client(|c| Ok(c.unsent())).unwrap_or(false);
        // with the last send failed (offline) there is nothing to wait for
        if !unsent() || self.sender.status().error.is_some() {
            return !unsent();
        }
        self.send_now(most).is_ok()
    }
}
