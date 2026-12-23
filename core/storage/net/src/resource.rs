//! One admission budget shared by every inbound storage transport.
//! A permit reserves a maximum frame plus decoder/answer/RPC copies until send ends.
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use commonty_transport::lane::Lane;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub const FRAME_TIME: Duration = Duration::from_secs(60);
/// A frame of another box, either way: a box of 0.46 on a slow line takes this
/// long over a piece, and one cut short is a piece lost to it.
pub const BOX_FRAME_TIME: Duration = Duration::from_secs(180);
/// How long a request waits for a frame slot before the box answers busy. A
/// box of 0.46 takes any answer but the real one for a lost piece and rebuilds
/// it, so the wait is as long as an answer is still good for: under the
/// relay's 60 s (worker.js, WAIT) and a request's 120 s (server.rs, SKEW).
pub const BUSY_WAIT: Duration = Duration::from_secs(45);
pub const CONNECTIONS: usize = 64;
pub const PER_CONNECTION: usize = 2;
/// Other boxes' short questions (is this piece here, its header, the space
/// left) have places of their own, so transfers never make a box look as if
/// it lost what it holds. Small ones only: frame and answer at most this
pub const GLANCE: usize = 256 << 10;
const GLANCES: usize = 8;
const GLANCES_EACH: usize = 2;
/// Connections past the common ones that only another box may keep.
const BOX_CONNECTIONS: usize = 16;
const BOX_CONNECTIONS_EACH: usize = 4;
const FRAME_RESERVATION: usize = crate::wire::MOST_FRAME * 8;
const WAITING: usize = crate::wire::MOST_FRAME + 4096;

#[derive(Clone)]
pub struct Budget {
    pub frames: Arc<Semaphore>,
    pub connections: Arc<Semaphore>,
    pub busy_wait: Duration,
    pub glances: Lane,
    pub box_connections: Lane,
    // bytes of relay frames waiting for a slot: they are read already, so
    // each side holds one full frame's worth at most
    pub waiting: Arc<Semaphore>,
    pub boxes_waiting: Arc<Semaphore>,
}
impl Budget {
    pub fn new(frames: usize, connections: usize) -> Self {
        Self { frames: Arc::new(Semaphore::new(frames)), connections: Arc::new(Semaphore::new(connections)), busy_wait: BUSY_WAIT,
            glances: Lane::new(GLANCES, GLANCES_EACH), box_connections: Lane::new(BOX_CONNECTIONS, BOX_CONNECTIONS_EACH),
            waiting: Arc::new(Semaphore::new(WAITING)), boxes_waiting: Arc::new(Semaphore::new(WAITING)) }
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
    use std::sync::{atomic::{AtomicUsize, Ordering}, Mutex};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerObservation {
    /// Its free space, when it answered.
    pub free: Option<u64>,
    pub disks: Option<Vec<(u64, u64, u64, bool)>>,
    /// Whether it was asked at all: what the relay's budget held back was not.
    pub asked: bool,
    /// When: the disks that share this one do not make it several.
    pub at: std::time::Instant,
}
/// Short-lived advisory poll cache shared across disks. Allocation admission
/// still checks actual durable capacity; these observations never grant space.
/// Short-lived advisory observations of peers, shared by every disk repairer
/// of one daemon. Each daemon (and each test world) owns its cache, so a box
/// observed by another daemon in the same process is never reported up here.
#[derive(Default)]
pub struct PeerCache(std::sync::Mutex<std::collections::HashMap<(crate::wire::Key, [u8; 32]), PeerSlot>>);
type PeerSlot = Arc<std::sync::Mutex<Option<(std::time::Instant, PeerObservation)>>>;
impl PeerCache {
    pub fn observe(&self, key: (crate::wire::Key, [u8; 32]), fetch: impl FnOnce() -> PeerObservation) -> PeerObservation {
        let entry = {
            let mut peers = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if peers.len() >= 1024 && !peers.contains_key(&key) {
                if let Some(old) = peers.keys().next().copied() { peers.remove(&old); }
            }
            peers.entry(key).or_default().clone()
        };
        let mut cached = entry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, value)) = &*cached {
            if at.elapsed() < Duration::from_secs(30) { return value.clone(); }
        }
        let value = fetch();
        *cached = Some((std::time::Instant::now(), value.clone()));
        value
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
        let said = |free| PeerObservation { free, disks: None, asked: true, at: std::time::Instant::now() };
        std::thread::scope(|s| for _ in 0..8 {
            s.spawn(|| cache.observe(key, || { fetched.fetch_add(1, Ordering::SeqCst); std::thread::sleep(Duration::from_millis(20)); said(Some(5)) }));
        });
        assert_eq!(fetched.load(Ordering::SeqCst), 1, "fleet polling multiplied by disk count");
        assert_eq!(cache.observe(key, || unreachable!()).free, Some(5));
        assert_eq!(PeerCache::default().observe(key, || said(None)).free, None, "another daemon's cache is its own");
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
