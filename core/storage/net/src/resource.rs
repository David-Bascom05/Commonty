//! One admission budget shared by every inbound storage transport.
//! A permit reserves a maximum frame plus decoder/answer/RPC copies until send ends.
use crate::wire::{now, Key};
use commonty_storage::boxes::PieceStore;
use commonty_storage::repair::{Kept, Silences};
use commonty_storage_core::repair::URGENT_AFTER;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub const FRAME_TIME: Duration = Duration::from_secs(60);
/// How long a request waits for a frame slot before the box answers busy.
/// Unread data waits in the transport's flow-control window meanwhile.
pub const BUSY_WAIT: Duration = Duration::from_secs(10);
pub const CONNECTIONS: usize = 64;
pub const PER_CONNECTION: usize = 2;
const FRAME_RESERVATION: usize = crate::wire::MOST_FRAME * 8;

#[derive(Clone)]
pub struct Budget {
    pub frames: Arc<Semaphore>,
    pub connections: Arc<Semaphore>,
    pub busy_wait: Duration,
}
impl Budget {
    pub fn new(frames: usize, connections: usize) -> Self {
        Self { frames: Arc::new(Semaphore::new(frames)), connections: Arc::new(Semaphore::new(connections)), busy_wait: BUSY_WAIT }
    }
    pub fn with_busy_wait(mut self, wait: Duration) -> Self { self.busy_wait = wait; self }
    pub fn frame(&self) -> Option<OwnedSemaphorePermit> { self.frames.clone().try_acquire_owned().ok() }
    /// From a blocking thread: wait for a frame slot until `deadline`. A busy
    /// box makes a caller wait rather than fail its read; only the first Noise
    /// message (at most 64 KiB) is held meanwhile, and connections are capped.
    pub fn frame_until(&self, deadline: std::time::Instant) -> Option<OwnedSemaphorePermit> {
        loop {
            if let Some(permit) = self.frame() { return Some(permit); }
            if std::time::Instant::now() >= deadline { return None; }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
// A system whose memory is not read here (no /proc/meminfo: macOS and
// Windows, where only the app's own servers and its tests run, never a box)
// is taken at 4 GiB. Taken at 1 GiB it reserved no frame at all, and every
// request to such a server was refused.
const UNREAD_RAM: usize = 4 << 30;

fn frame_slots() -> usize {
    // Half of the aggregate storage slice's 25% RAM allowance. Read the real
    // memory limit as well when running in a constrained container/cgroup.
    let ram = std::fs::read_to_string("/proc/meminfo").ok().and_then(|s| {
        s.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|n| n.parse::<usize>().ok()).map(|n| n.saturating_mul(1024))
    }).unwrap_or(UNREAD_RAM);
    let mut cgroup_limit = None;
    if let Ok(group) = std::fs::read_to_string("/proc/self/cgroup") {
        if let Some(path) = group.lines().find_map(|l| l.strip_prefix("0::")) {
            let root = std::path::Path::new("/sys/fs/cgroup");
            let leaf = root.join(path.trim_start_matches('/'));
            for at in leaf.ancestors().take_while(|p| p.starts_with(root)) {
                if let Ok(limit) = std::fs::read_to_string(at.join("memory.max")) {
                    if let Ok(n) = limit.trim().parse::<usize>() {
                        cgroup_limit = Some(cgroup_limit.map_or(n, |old:usize| old.min(n)));
                    }
                }
            }
        }
    }
    slots_for(ram, cgroup_limit)
}
fn slots_for(ram: usize, cgroup_limit: Option<usize>) -> usize {
    let bytes = cgroup_limit.map_or(ram / 8, |limit| (ram / 8).min(limit / 2));
    // No unsafe minimum: a machine unable to reserve one frame refuses work.
    (bytes / FRAME_RESERVATION).min(4)
}

/// A budget the size of one box's: what one serving daemon admits.
pub fn per_server() -> Budget { Budget::new(frame_slots(), CONNECTIONS) }

pub fn network() -> &'static Budget {
    static BUDGET: OnceLock<Budget> = OnceLock::new();
    BUDGET.get_or_init(|| Budget::new(frame_slots(), CONNECTIONS))
}

/// Every disk in this daemon spends the same home connection allowance.
pub fn repair_rounds() -> Arc<Semaphore> {
    static ROUNDS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    ROUNDS.get_or_init(|| Arc::new(Semaphore::new(1))).clone()
}

/// Fixed-width fanout; no OS thread per fleet member.
pub fn poll<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let values: Vec<_> = (0..items.len()).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..items.len().min(4) {
            let (next, values, f) = (&next, &values, &f);
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= items.len() { break; }
                *values[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(f(&items[i]));
            });
        }
    });
    values.into_iter().map(|v| v.into_inner().unwrap_or_else(|e| e.into_inner()).expect("poll worker returned")).collect()
}

/// A peer's free space and its disks as it said them, or nothing from one
/// that did not answer; not asked is neither (boxes::NotAsked)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said<T> {
    Is(T),
    Silent,
    NotAsked,
}
impl<T> Said<T> {
    pub fn of(r: std::io::Result<T>) -> Said<T> {
        match r {
            Ok(v) => Said::Is(v),
            Err(e) if commonty_storage::boxes::not_asked(&e) => Said::NotAsked,
            Err(_) => Said::Silent,
        }
    }
}
fn free_of<T>(free: &Said<u64>) -> Said<T> {
    if *free == Said::NotAsked { Said::NotAsked } else { Said::Silent }
}
pub type DiskSaid = (u64, u64, u64, bool);
pub type PeerObservation = (Said<u64>, Said<Vec<DiskSaid>>);
/// Short-lived advisory observations of peers, shared by every disk repairer
/// of one daemon. Each daemon (and each test world) owns its cache, so a box
/// observed by another daemon in the same process is never reported up here.
/// Allocation admission still checks actual durable capacity; these
/// observations never grant space.
pub struct PeerCache {
    slots: Mutex<HashMap<(Key, [u8; 32]), PeerSlot>>,
    /// how long each place has been silent
    pub silences: Mutex<Silences>,
    /// how long this box was off before it started
    pub off: u64,
    /// what each peer last said: it stands while the peer is not asked
    pub told: Mutex<HashMap<Key, Told>>,
    // where the times of asking over the relay are kept (asks_kept_in)
    kept: std::sync::OnceLock<std::path::PathBuf>,
}
/// What the boxes only the relay reaches last said, in the state directory
pub const TOLD: &str = "relay-told.json";
const MOST_KEPT: u64 = 1 << 20;

/// A file of a box's own state, whole or not at all; one that is not there,
/// too long or not to be read is none
pub fn read_kept<T: serde::de::DeserializeOwned>(dir: &std::path::Path, name: &str) -> Option<T> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(dir.join(name)).ok()?.take(MOST_KEPT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MOST_KEPT).then(|| serde_json::from_slice(&bytes).ok())?
}
pub fn keep<T: serde::Serialize>(dir: &std::path::Path, name: &str, what: &T) {
    let bytes = serde_json::to_vec(what).map_err(std::io::Error::other);
    if let Err(e) = bytes.and_then(|b| commonty_storage::boxes::atomic_write(dir, name, &b, None)) {
        eprintln!("{name} not kept: {e}");
    }
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Told {
    pub free: u64,
    pub disks: Vec<DiskSaid>,
    /// asked for its disks last, and when it is asked anything again; both
    /// only of a box this one reaches by the Cloudflare relay alone
    disks_at: u64,
    next: u64,
    pub relay: bool,
    // whether it answered when last asked over the relay
    answered: bool,
}
// A box only the relay reaches is asked for its room every three hours, less
// often when there are many, so all of them take a frame an hour at most; for
// its disks once a day; and one long silent every hour
const ROOM_EVERY: u64 = 3 * 3600;
const PEER_HOUR: u64 = 3600;
const DISKS_EVERY: u64 = 86_400;
const SILENCES: &str = "repair-silences.json";
impl Default for PeerCache {
    fn default() -> PeerCache {
        PeerCache { slots: Mutex::default(), silences: Mutex::new(Silences::new(now())), off: 0, told: Mutex::default(), kept: Default::default() }
    }
}
type PeerSlot = Arc<std::sync::Mutex<Option<(std::time::Instant, PeerObservation)>>>;
impl PeerCache {
    /// What the boxes behind the relay say is kept in `dir` from here on, and
    /// one that answered there is not asked again before its time. One that did
    /// not answer is on no such list: it is asked in the first round
    pub fn asks_kept_in(&self, dir: &std::path::Path) {
        let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
        if self.kept.set(dir.to_path_buf()).is_err() {
            return;
        }
        let t = now();
        for (k, mut was) in read_kept::<std::collections::BTreeMap<String, Told>>(dir, TOLD).unwrap_or_default() {
            // after a clock was set back it is asked within a day all the same
            was.next = was.next.min(t + DISKS_EVERY);
            if let Some(k) = crate::wire::unhex32(&k).filter(|_| was.disks_at <= t) {
                told.entry(k).or_insert(was);
            }
        }
    }

    /// The silences as `save` left them in `dir`; from now on when there are
    /// none. The same when they cannot be read, which is said: a rebuild only
    /// comes later for it, never too early, and the next round keeps them anew
    pub fn kept_in(dir: &std::path::Path) -> PeerCache {
        let read = commonty_storage::kept::read(&dir.join(SILENCES))
            .and_then(|b| b.map(|b| serde_json::from_slice::<Kept>(&b).map_err(std::io::Error::from)).transpose());
        let kept = match read {
            Ok(Some(kept)) => kept,
            Ok(None) => return PeerCache::default(),
            Err(e) => {
                eprintln!("repair: how long the other boxes were silent could not be read, counted from now: {e}");
                return PeerCache::default();
            }
        };
        let t = now();
        PeerCache { silences: Mutex::new(Silences::kept(&kept, t)), off: t.saturating_sub(kept.at), ..PeerCache::default() }
    }

    pub fn save(&self, dir: &std::path::Path, t: u64) -> std::io::Result<()> {
        let kept = self.silences.lock().unwrap_or_else(|e| e.into_inner()).keep(t);
        commonty_storage::boxes::atomic_write(dir, SILENCES, &serde_json::to_vec(&kept).map_err(std::io::Error::other)?, None)
    }

    /// What a box said, or that it did not answer, stands this long for the
    /// other disks' rounds
    pub const HOLD: Duration = Duration::from_secs(30);

    /// `hold` runs on the clock silence is counted on (BoxConfig::time_scale):
    /// a box is not away here longer than its silence says
    pub fn observe(&self, key: (crate::wire::Key, [u8; 32]), hold: Duration, fetch: impl FnOnce() -> PeerObservation) -> PeerObservation {
        let entry = {
            let mut peers = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            if peers.len() >= 1024 && !peers.contains_key(&key) {
                if let Some(old) = peers.keys().next().copied() { peers.remove(&old); }
            }
            peers.entry(key).or_default().clone()
        };
        let mut cached = entry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, value)) = &*cached {
            if at.elapsed() < hold { return value.clone(); }
        }
        let value = fetch();
        *cached = Some((std::time::Instant::now(), value.clone()));
        value
    }

    /// The answers of the last half minute, to be asked for again
    pub fn forget(&self) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// `key` is asked at the next round, whatever it was last found to be
    pub fn again(&self, key: &Key) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).retain(|(k, _), _| k != key);
        if let Some(known) = self.told.lock().unwrap_or_else(|e| e.into_inner()).get_mut(key) {
            known.next = 0;
        }
    }

    /// `key` asked for its free space and disks, one of `peers`: any time on a
    /// way of its own, through the relay only when its time has come. Times
    /// run `scale` times faster (a test's)
    pub fn ask(&self, key: &Key, st: &dyn PieceStore, peers: usize, scale: u64) -> PeerObservation {
        use crate::relay_budget::{working, Work};
        let direct = working(Work::NoRelay, || {
            let free = Said::of(st.free());
            let disks = if let Said::Is(_) = free { Said::of(st.disks()) } else { free_of(&free) };
            (free, disks)
        });
        if direct.0 != Said::NotAsked {
            self.told.lock().unwrap_or_else(|e| e.into_inner()).entry(*key).or_default().relay = false;
            return direct;
        }
        let (t, scale) = (now(), scale.max(1));
        let (due, disks_due) = {
            let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
            let known = told.entry(*key).or_default();
            known.relay = true;
            (known.next <= t, known.disks_at == 0 || t.saturating_sub(known.disks_at) >= DISKS_EVERY / scale)
        };
        if !due {
            return (Said::NotAsked, Said::NotAsked);
        }
        let free = Said::of(st.free());
        let disks = match free {
            Said::Is(_) if disks_due => Said::of(st.disks()),
            Said::Is(_) => Said::NotAsked,
            _ => free_of(&free),
        };
        let long = self.silences.lock().unwrap_or_else(|e| e.into_inner()).of(crate::config::place_id(key), t).saturating_mul(scale) >= URGENT_AFTER;
        let pause = match free {
            Said::Is(_) => ROOM_EVERY.max(PEER_HOUR * peers as u64),
            Said::Silent if long => PEER_HOUR,
            _ => 0,
        };
        let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
        let known = told.entry(*key).or_default();
        known.next = t + pause / scale;
        if let Said::Is(n) = free {
            known.free = n;
        }
        if let Said::Is(d) = &disks {
            (known.disks, known.disks_at) = (d.clone(), t);
        }
        known.answered = matches!(free, Said::Is(_));
        if let Some(dir) = self.kept.get() {
            let list: std::collections::BTreeMap<String, &Told> = told.iter().filter(|(_, k)| k.relay && k.answered).map(|(k, v)| (crate::wire::hex(k), v)).collect();
            keep(dir, TOLD, &list);
        }
        (free, disks)
    }
}

/// Legacy GET must not read an arbitrarily large local object before rejecting
/// its outbound frame. Range-capable storage checks the bound while reading.
pub fn get(store: &dyn commonty_storage::boxes::PieceStore, name: &str) -> std::io::Result<Vec<u8>> {
    let limit = crate::wire::MOST_FRAME - 4096;
    let bytes = store.get_range(name, 0, (limit + 1) as u64)?;
    if bytes.len() > limit { return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "object requires bounded range reads")); }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deployed_cgroup_and_ram_both_bound_admission_without_unsafe_minimum() {
        let gib = 1usize << 30;
        assert_eq!(slots_for(2*gib, Some(2*gib/4)), 1);
        assert_eq!(slots_for(2*gib, Some(2*gib/5)), 0);
        assert_eq!(slots_for(gib, Some(gib/4)), 0);
        assert_eq!(slots_for(32*gib, Some(32*gib/4)), 4);
        assert_eq!(slots_for(1920 << 20, Some(480 << 20)), 1);
        assert_eq!(slots_for((1920 << 20)-1, Some(480 << 20)), 0);
    }
    #[test]
    fn a_system_whose_memory_is_not_read_still_takes_a_frame() {
        assert!(slots_for(UNREAD_RAM, None) >= 1);
    }
    #[test]
    fn admission_releases_only_when_owned_permit_drops() {
        let b = Budget::new(1, 1);
        let p = b.frame().unwrap();
        assert!(b.frame().is_none());
        drop(p);
        assert!(b.frame().is_some());
    }
    #[test]
    fn disks_polling_the_same_peer_share_one_request() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let fetched = AtomicUsize::new(0);
        let key = ([77; 32], [78; 32]);
        // Eight disk repairers of one daemon asking the same peer at once.
        let cache = PeerCache::default();
        std::thread::scope(|s| for _ in 0..8 {
            s.spawn(|| cache.observe(key, PeerCache::HOLD, || { fetched.fetch_add(1, Ordering::SeqCst); std::thread::sleep(Duration::from_millis(20)); (Said::Is(5), Said::Silent) }));
        });
        assert_eq!(fetched.load(Ordering::SeqCst), 1, "fleet polling multiplied by disk count");
        assert_eq!(cache.observe(key, PeerCache::HOLD, || unreachable!()).0, Said::Is(5));
        assert_eq!(PeerCache::default().observe(key, PeerCache::HOLD, || (Said::Silent, Said::Silent)).0, Said::Silent, "another daemon's cache is its own");
    }
    #[test]
    fn a_start_goes_on_from_what_the_boxes_last_said() {
        let dir = tempfile::tempdir().unwrap();
        let t = now();
        let told = |next, disks_at| Told { free: 5, disks: vec![(1, 2, 3, true)], disks_at, next, relay: true, answered: true };
        let kept: std::collections::BTreeMap<String, Told> = [
            // of a fleet of 40, asked every 40 hours
            ([1; 32], told(t + 40 * PEER_HOUR, t)),
            // from a clock that was ahead
            ([2; 32], told(t + 90 * DISKS_EVERY, t + 89 * DISKS_EVERY)),
        ].map(|(k, v)| (crate::wire::hex(&k), v)).into();
        keep(dir.path(), TOLD, &kept);
        let started = || {
            let c = PeerCache::default();
            c.asks_kept_in(dir.path());
            let told = c.told.lock().unwrap().clone();
            told
        };
        let got = started();
        assert_eq!((got.len(), got[&[1; 32]].free, got[&[1; 32]].disks.len()), (1, 5, 1));
        assert!((t + PEER_HOUR..=now() + DISKS_EVERY).contains(&got[&[1; 32]].next), "asked within a day");
        std::fs::write(dir.path().join(TOLD), b"[]").unwrap();
        assert!(started().is_empty());
        std::fs::write(dir.path().join(TOLD), vec![b' '; MOST_KEPT as usize + 1]).unwrap();
        assert!(started().is_empty());
    }
    #[test]
    fn fleet_polling_has_fixed_worker_width_and_keeps_order() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let input: Vec<_> = (0..256).collect();
        let result = poll(&input, |n| {
            let current = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(current, Ordering::SeqCst);
            std::thread::yield_now();
            active.fetch_sub(1, Ordering::SeqCst);
            n * 2
        });
        assert!(peak.load(Ordering::SeqCst) <= 4);
        assert_eq!(result, input.into_iter().map(|n| n * 2).collect::<Vec<_>>());
    }
}
