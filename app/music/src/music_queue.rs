//! Music's queue across restarts and locks: one text of Music's saves on
//! this device, merged with other devices' by the later change. Saved, and so
//! sent to the boxes, at a pause, a song change, a lock and as the app closes.
//! What changes between, and the place while a song plays, is kept on this
//! device alone (`keep_here`). Brought back paused at its place, built afresh
//! from the open library, only into a player with no queue of its own.
use commonty_app_device::device::Device;
use commonty_music_core::entry::TrackRef;
use commonty_music_play::{Repeat as Plays, State};
use commonty_music_store::mine::{Queue, Repeat};

/// The text's name among Music's saves: the queue's own place in Music's
/// files (`Personal::queue`), which Files and programs never see (own_file)
pub(crate) const NAME: &str = "music/p/queue";
/// How often a player that plays is looked at, whichever page is open, and
/// its place kept here: together never more than 15 s behind
pub(crate) const LOOK_MS: u64 = 1_000;
pub(crate) const EVERY_MS: u64 = 14_000;

/// The version of the queue's text this device last read or wrote: a save
/// as the app locks types on it, when the text can no longer be read
static LAST: std::sync::Mutex<Stamps> = std::sync::Mutex::new(Stamps::new());

// by the device's folder
type Stamps = std::collections::BTreeMap<std::path::PathBuf, commonty_app_device::saves::Stamp>;

fn last() -> std::sync::MutexGuard<'static, Stamps> {
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}

fn to_store(r: Plays) -> Repeat {
    match r {
        Plays::Off => Repeat::Off,
        Plays::All => Repeat::All,
        Plays::One => Repeat::One,
    }
}

fn to_play(r: Repeat) -> Plays {
    match r {
        Repeat::Off => Plays::Off,
        Repeat::All => Plays::All,
        Repeat::One => Plays::One,
    }
}

/// The player's state as it is kept: the tracks in the order they play
pub(crate) fn of(state: &State, changed: i64) -> Option<Queue> {
    let tracks: Vec<TrackRef> = state.order.iter().filter_map(|&i| state.queue.get(i).cloned()).collect();
    if tracks.is_empty() {
        return None;
    }
    let index = state.at.min(tracks.len() - 1);
    let q = Queue { tracks, index, position_ms: state.position_ms, shuffle: state.shuffle, repeat: to_store(state.repeat), changed, device: String::new() };
    q.valid().then_some(q)
}

/// What the player is given back, paused: songs no longer there left out
/// (a gone current song gives way to the next one, from its start), and
/// from the first song when `from_start` (the queue played out while locked)
pub(crate) fn state(q: &Queue, there: &dyn Fn(&TrackRef) -> bool, from_start: bool) -> Option<State> {
    let (mut tracks, mut before, mut kept_current) = (Vec::new(), 0, false);
    for (i, t) in q.tracks.iter().enumerate() {
        if !there(t) {
            continue;
        }
        if i < q.index {
            before += 1;
        }
        kept_current |= i == q.index;
        tracks.push(t.clone());
    }
    if tracks.is_empty() {
        return None;
    }
    let (at, position_ms) = match (from_start, kept_current) {
        (true, _) => (0, 0),
        (false, true) => (before, q.position_ms),
        (false, false) => (before.min(tracks.len() - 1), 0),
    };
    Some(State { order: (0..tracks.len()).collect(), queue: tracks, at, position_ms, playing: false, shuffle: q.shuffle, repeat: to_play(q.repeat) })
}

fn parse(bytes: &[u8]) -> Option<Queue> {
    serde_json::from_slice::<Queue>(bytes).ok().filter(Queue::valid)
}

/// The kept queue: what is kept here, this device's text and every other
/// device's, the later change winning
pub(crate) fn read(device: &Device) -> Option<Queue> {
    let saves = device.saves("music");
    // the place of a song the app ended in the middle of
    let mut best = saves.read_here(NAME).ok().flatten().as_deref().and_then(parse);
    let Some(text) = saves.read(NAME).ok().flatten() else { return best };
    last().insert(device.dir.clone(), text.stamp);
    if let Some(q) = parse(&text.bytes) {
        best = Some(best.map_or(q.clone(), |b| b.merge(&q)));
    }
    for other in &text.others {
        if let Some(q) = saves.read_other(NAME, other.stamp).ok().as_deref().and_then(parse) {
            best = Some(match best {
                Some(b) => b.merge(&q),
                None => q,
            });
        }
    }
    best
}

/// `q` kept on this device alone
pub(crate) fn keep_here(device: &Device, q: &Queue) -> Result<(), String> {
    let bytes = serde_json::to_vec(q).map_err(|e| e.to_string())?;
    device.saves("music").keep_here(NAME, &bytes).map_err(|e| format!("the queue was not kept: {e:?}"))
}

/// `q` saved, typed on the newest text here; `now` when the app locks or
/// quits (no wait). Never on the window's own thread
pub(crate) fn write(device: &Device, q: &Queue, now: bool) -> Result<(), String> {
    let saves = device.saves("music");
    // the newest text here, or, locking, the one this device last knew
    let on = saves.read(NAME).ok().flatten().map(|t| t.stamp).or_else(|| last().get(&device.dir).copied());
    let bytes = serde_json::to_vec(q).map_err(|e| e.to_string())?;
    let done = if now { saves.save_now(NAME, &bytes, on) } else { saves.save(NAME, &bytes, on) };
    let stamp = done.map_err(|e| format!("the queue was not kept: {e:?}"))?;
    last().insert(device.dir.clone(), stamp);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: &str) -> TrackRef {
        TrackRef::new("me", id)
    }

    fn queue(ids: &[&str], index: usize, position_ms: u64, changed: i64) -> Queue {
        Queue { tracks: ids.iter().map(|i| r(i)).collect(), index, position_ms, shuffle: false, repeat: Repeat::All, changed, device: String::new() }
    }

    #[test]
    fn the_queue_is_kept_in_the_order_it_plays_and_comes_back_paused_at_its_place() {
        let s = State { queue: vec![r("a"), r("b"), r("c")], order: vec![2, 0, 1], at: 1, position_ms: 4_000, playing: true, shuffle: true, repeat: Plays::One };
        let q = of(&s, 7).unwrap();
        assert_eq!((q.tracks.clone(), q.index, q.position_ms, q.shuffle, q.repeat), (vec![r("c"), r("a"), r("b")], 1, 4_000, true, Repeat::One));
        let back = state(&q, &|_| true, false).unwrap();
        assert_eq!((back.queue[back.order[back.at]].clone(), back.position_ms, back.playing, back.repeat), (r("a"), 4_000, false, Plays::One));
        assert!(of(&State { queue: vec![], order: vec![], at: 0, position_ms: 0, playing: false, shuffle: false, repeat: Plays::Off }, 1).is_none());
    }

    #[test]
    fn songs_deleted_meanwhile_are_left_out_quietly() {
        let q = queue(&["a", "b", "c", "d"], 2, 9_000, 1);
        // an earlier one gone: the same song, at its place
        let s = state(&q, &|t| t.id != "a", false).unwrap();
        assert_eq!((s.queue.clone(), s.at, s.position_ms), (vec![r("b"), r("c"), r("d")], 1, 9_000));
        // the song it was at gone: the next one, from its start
        let s = state(&q, &|t| t.id != "c", false).unwrap();
        assert_eq!((s.queue[s.at].clone(), s.position_ms), (r("d"), 0));
        // the last songs gone with it: the last one left
        let s = state(&q, &|t| t.id == "a" || t.id == "b", false).unwrap();
        assert_eq!((s.queue[s.at].clone(), s.position_ms), (r("b"), 0));
        // none left: nothing comes back
        assert!(state(&q, &|_| false, false).is_none());
    }

    #[test]
    fn a_queue_that_played_out_while_locked_comes_back_at_its_first_song() {
        let s = state(&queue(&["a", "b"], 1, 60_000, 1), &|_| true, true).unwrap();
        assert_eq!((s.at, s.position_ms, s.playing), (0, 0, false));
    }

    // a lock while a write of the queue is under way: one of the two is kept
    // whole, never a mix, and the next write goes in
    #[cfg(unix)]
    #[test]
    fn a_lock_during_a_write_keeps_one_whole_queue_and_the_next_write_goes_in() {
        let _one = crate::music::tests::one_at_a_time();
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        write(&d, &queue(&["a"], 0, 0, 1), false).unwrap();
        // a write just before: the next one waits its turn (PACE), as the 15 s write does
        write(&d, &queue(&["a"], 0, 500, 2), false).unwrap();
        let (playing, locking) = (queue(&["a", "b", "c"], 2, 15_000, 3), queue(&["a", "b", "c"], 2, 15_400, 4));
        std::thread::scope(|scope| {
            let behind = scope.spawn(|| write(&d, &playing, false));
            std::thread::sleep(std::time::Duration::from_millis(20));
            d.lock(commonty_app_core::lock::Why::Asked);
            write(&d, &locking, true).unwrap();
            let _ = behind.join().unwrap();
        });
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        let got = read(&d).unwrap();
        assert!(got == playing || got == locking, "a mix: {got:?}");
        let next = queue(&["d"], 0, 0, 5);
        write(&d, &next, false).unwrap();
        assert_eq!(read(&d), Some(next));
    }

    // the app closed and opened again: the queue is there, as it was kept
    #[cfg(unix)]
    #[test]
    fn the_kept_queue_is_there_after_a_restart() {
        let _one = crate::music::tests::one_at_a_time();
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        assert!(read(&d).is_none(), "nothing kept yet");
        let q = queue(&["a", "b", "c"], 1, 42_000, 5);
        write(&d, &q, false).unwrap();
        drop(d);
        let d = commonty_app_device::testing::again(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        assert_eq!(read(&d), Some(q));
    }

    // the place written as the lock begins is there after the unlock
    #[cfg(unix)]
    #[test]
    fn the_place_kept_at_a_lock_is_there_after_the_unlock() {
        let _one = crate::music::tests::one_at_a_time();
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        write(&d, &queue(&["a", "b"], 0, 1_000, 5), false).unwrap();
        let at_lock = queue(&["a", "b"], 1, 61_000, 6);
        d.lock(commonty_app_core::lock::Why::Asked);
        write(&d, &at_lock, true).unwrap();
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        assert_eq!(read(&d), Some(at_lock));
    }

    // the app's own file: hidden from Files and from programs, its conflict copies too
    #[test]
    fn the_queue_is_one_of_musics_own_files() {
        assert_eq!(NAME, commonty_music_core::names::Personal::queue().as_str());
        assert!(commonty_app_core::apps::own_file(NAME) && commonty_app_core::apps::own_file(&format!("{NAME} (conflict from desk)")));
        assert!(commonty_app_core::apps::hidden_from_files(NAME));
    }

    #[test]
    fn of_two_devices_the_later_queue_is_kept() {
        let desk = queue(&["a", "b"], 0, 1_000, 10);
        let phone = queue(&["c"], 0, 2_000, 20);
        assert_eq!(desk.merge(&phone), phone);
        assert_eq!(phone.merge(&desk), phone);
    }
}
