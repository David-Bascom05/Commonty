//! The fleet's public files arriving as part of a release (storage.md,
//! Public fleet files: Delivery): the release names each file in an index an
//! admin signed, beside the file's admin-signed record; a box reads the
//! index, and the box with the most free space of those a record names
//! fetches every chunk not yet whole from where the index says (Protomaps
//! for the planet), checks it against the record and puts its pieces on the
//! boxes through their `public/` gates. Nothing it fetches is trusted until
//! it matches the signed record; the version the boxes hold stays published
//! until the new one is whole.
use commonty_storage::boxes::PieceStore;
use commonty_storage::public::{self, Record, Signed, CHUNK};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type Boxes = [(String, Arc<dyn PieceStore>)];

// what a box keeps free past a new version's pieces: a tenth of its disk, at least this
const MOST_KEPT_FREE: u64 = 10 << 30;

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

pub fn get(agent: &ureq::Agent, url: &str, most: u64) -> Result<Vec<u8>, String> {
    let mut resp = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let status = resp.status().as_u16();
    if status != 200 { return Err(format!("{url}: HTTP {status}")); }
    resp.body_mut().with_config().limit(most).read_to_vec().map_err(|e| format!("{url}: {e}"))
}

// exactly bytes [from, from + len) of `url`
fn range(agent: &ureq::Agent, url: &str, from: u64, len: u64) -> Result<Vec<u8>, String> {
    let mut resp = agent.get(url).header("range", &format!("bytes={from}-{}", from + len - 1)).call().map_err(|e| format!("{url}: {e}"))?;
    let status = resp.status().as_u16();
    if status != 206 { return Err(format!("{url}: HTTP {status} to a range")); }
    let b = resp.body_mut().with_config().limit(len + 1).read_to_vec().map_err(|e| format!("{url}: {e}"))?;
    if b.len() as u64 != len { return Err(format!("{url}: {} bytes for a range of {len}", b.len())); }
    Ok(b)
}

/// The box that fetches a record's file: of the boxes it names that answer,
/// the one with the most free space (the lowest key among equals).
pub fn stager<'a>(record: &Record, boxes: &'a Boxes) -> Option<&'a str> {
    let named: std::collections::BTreeSet<&str> = record.chunks.iter().flat_map(|c| c.at.iter().map(String::as_str)).collect();
    boxes.iter().filter(|(k, _)| named.contains(k.as_str()))
        .filter_map(|(k, s)| s.free().ok().map(|f| (f, k.as_str())))
        .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(a.1)))
        .map(|(_, k)| k)
}

/// Every box a record names has room for its pieces not yet there, with a
/// tenth of its disk (at least 10 GiB) still free after; or which has not.
pub fn room(record: &Record, boxes: &Boxes) -> Result<(), String> {
    let todo = public::missing(record, boxes);
    let mut need: std::collections::BTreeMap<&str, u64> = Default::default();
    for i in todo {
        let len = public::piece_len(record, i).unwrap_or(0);
        for at in &record.chunks[i].at { *need.entry(at.as_str()).or_default() += len; }
    }
    for (at, bytes) in need {
        let store = boxes.iter().find(|b| b.0 == at).map(|b| &b.1).ok_or_else(|| format!("box {}: not reached", &at[..8]))?;
        let (free, total) = store.space().map_err(|e| format!("box {}: {e}", &at[..8]))?;
        if free < bytes.saturating_add((total / 10).max(MOST_KEPT_FREE)) {
            return Err(format!("box {} has {} GB free, too little for {} GB of {}", &at[..8], free / 1_000_000_000, bytes / 1_000_000_000, record.name));
        }
    }
    Ok(())
}

/// One look at the release's index: for each file it names, nothing when the
/// boxes hold that version whole; pieces put back when they hold it but lost
/// some; else, on the box chosen to, the file fetched and published. `me` is
/// this box's key (hex), `rate` the bytes a second it may fetch (0: no limit).
pub fn round(index_url: &str, admins: &[String], me: &str, boxes: &Boxes, rate: u64) -> Vec<String> {
    let agent = agent();
    let index = match get(&agent, index_url, public::MOST_INDEX)
        .and_then(|b| serde_json::from_slice::<Signed>(&b).map_err(|e| e.to_string()))
        .and_then(|s| public::open_index(&s, admins)) {
        Ok(i) => i,
        Err(e) => return vec![format!("the index: {e}")],
    };
    let mut said = Vec::new();
    for f in index.files {
        let r = one(&agent, index_url, &f, admins, me, boxes, rate);
        said.push(format!("{} version {}: {}", f.name, f.version, r.unwrap_or_else(|e| e)));
    }
    said
}

fn one(agent: &ureq::Agent, index_url: &str, f: &public::Listed, admins: &[String], me: &str, boxes: &Boxes, rate: u64) -> Result<String, String> {
    let newest = public::newest(&f.name, admins, boxes).ok();
    let held = newest.as_ref().map(|(_, r)| r.version);
    if held.is_some_and(|v| v > f.version) { return Ok("the boxes hold a newer one".into()); }
    // the record the boxes hold when it is that version, else the release's
    let (signed, record) = match newest {
        Some(n) if n.1.version == f.version => n,
        _ => {
            let signed: Signed = serde_json::from_slice(&get(agent, &public::beside(index_url, &f.record), public::MOST_RECORD)?).map_err(|e| e.to_string())?;
            let record = signed.open(admins)?;
            (signed, record)
        }
    };
    if record.name != f.name || record.version != f.version { return Err("its record names another file or version".into()); }
    if stager(&record, boxes) != Some(me) { return Ok("another box fetches it".into()); }
    if held == Some(f.version) {
        // held: what a box lost is put back from the other two, and every box holds the record
        let (fixed, bad) = public::recheck(&signed, false, boxes, &|_| {});
        let bytes = serde_json::to_vec(&signed).map_err(|e| e.to_string())?;
        for (k, s) in boxes.iter().filter(|(k, _)| record.chunks.iter().any(|c| c.at.contains(k))) {
            if !s.get(&public::record_name(&f.name)).is_ok_and(|b| b == bytes) {
                let _ = s.put(&public::record_name(&f.name), &bytes).map_err(|e| eprintln!("public: box {}: {e}", &k[..8]));
            }
        }
        if bad == 0 { return Ok(if fixed > 0 { format!("held; {fixed} pieces put back") } else { "held whole".into() }); }
    }
    room(&record, boxes)?;
    let source = public::beside(index_url, &f.source);
    let started = Instant::now();
    let fetched = std::sync::atomic::AtomicU64::new(0);
    let chunk = |i: usize| -> Result<Vec<u8>, String> {
        let at = i as u64 * CHUNK;
        let len = (record.size - at).min(CHUNK);
        // paced: never ahead of `rate` bytes a second on the whole
        let done = fetched.fetch_add(len, std::sync::atomic::Ordering::Relaxed);
        if rate > 0 {
            let due = Duration::from_secs_f64(done as f64 / rate as f64);
            if let Some(wait) = due.checked_sub(started.elapsed()) { std::thread::sleep(wait); }
        }
        let mut last = String::new();
        for tries in 0..5u32 {
            match range(agent, &source, at, len) {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
            std::thread::sleep(Duration::from_secs(5 << tries));
        }
        Err(last)
    };
    let last_said = std::sync::Mutex::new(Instant::now());
    public::fill_from(&signed, boxes, &chunk, &|_, done, of| {
        let mut l = last_said.lock().unwrap_or_else(|e| e.into_inner());
        if l.elapsed() > Duration::from_secs(600) || done == of {
            eprintln!("public: {} version {}: {done} of {of} chunks fetched", f.name, f.version);
            *l = Instant::now();
        }
    })?;
    Ok(format!("fetched and published, {} bytes", record.size))
}

/// Days since 1970 of an eight-digit date (YYYYMMDD).
pub fn days(date: u64) -> i64 {
    let (y, m, d) = ((date / 10_000) as i64, (date / 100 % 100) as i64, (date % 100) as i64);
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * m + 2) / 5 + d - 1 - 719_468
}

/// A file read once from `url` (`size` bytes), as it comes: a dropped
/// connection is taken up again from where it stopped. What the release
/// reads the planet through, keeping none of it.
pub struct Resuming {
    agent: ureq::Agent,
    url: String,
    at: u64,
    size: u64,
    body: Option<ureq::BodyReader<'static>>,
    tries: u32,
    /// the first bytes, for the file's header
    pub head: Vec<u8>,
}

impl Resuming {
    pub fn new(url: &str, size: u64) -> Resuming {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(120)))
            .build()
            .into();
        Resuming { agent, url: url.into(), at: 0, size, body: None, tries: 0, head: Vec::new() }
    }

    fn open(&mut self) -> std::io::Result<()> {
        let resp = self.agent.get(&self.url).header("range", &format!("bytes={}-", self.at)).call().map_err(std::io::Error::other)?;
        let status = resp.status().as_u16();
        if status != 206 { return Err(std::io::Error::other(format!("{}: HTTP {status} to a range", self.url))); }
        self.body = Some(resp.into_body().into_reader());
        Ok(())
    }
}

impl Resuming {
    // the connection dropped or would not open: again from here after a pause, twenty times at most
    fn again(&mut self, e: Option<std::io::Error>) -> std::io::Result<()> {
        self.body = None;
        self.tries += 1;
        let why = e.map_or_else(|| "it ended early".to_string(), |e| e.to_string());
        if self.tries > 20 { return Err(std::io::Error::other(format!("{} stopped at byte {}: {why}", self.url, self.at))); }
        eprintln!("\npublic: {} stopped at byte {} ({why}); again", self.url, self.at);
        std::thread::sleep(Duration::from_secs(5 * u64::from(self.tries)));
        Ok(())
    }
}

impl std::io::Read for Resuming {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.at >= self.size || buf.is_empty() { return Ok(0); }
            if self.body.is_none() {
                if let Err(e) = self.open() { self.again(Some(e))?; }
                continue;
            }
            let Some(body) = self.body.as_mut() else { continue };
            match body.read(buf) {
                Ok(n) if n > 0 => {
                    let n = n.min((self.size - self.at) as usize);
                    if self.head.len() < 16 { self.head.extend_from_slice(&buf[..n.min(16 - self.head.len())]); }
                    self.at += n as u64;
                    self.tries = 0;
                    return Ok(n);
                }
                Ok(_) => self.again(None)?,
                Err(e) => self.again(Some(e))?,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::MemStore;
    use commonty_storage::public::{Chunk, Record};

    fn rec(at: &[&str]) -> Record {
        Record { name: "planet.pmtiles".into(), version: 20261215, size: CHUNK * 2, blake3: "0".repeat(64), chunk: CHUNK,
            chunks: (0..2).map(|_| Chunk { hash: "1".repeat(64), pieces: vec!["2".repeat(64); 3], at: at.iter().map(|s| s.to_string()).collect() }).collect() }
    }

    #[test]
    fn dates_count_days() {
        assert_eq!(days(19700101), 0);
        assert_eq!(days(20261215) - days(20261115), 30);
        assert_eq!(days(20240301) - days(20240228), 2);
    }

    #[test]
    fn the_box_with_the_most_room_of_those_named_fetches_and_only_with_room_to_spare() {
        let (a, b, c, d) = ("a".repeat(64), "b".repeat(64), "c".repeat(64), "d".repeat(64));
        let mk = |free: u64| Arc::new(MemStore::new(free)) as Arc<dyn PieceStore>;
        let boxes: Vec<(String, Arc<dyn PieceStore>)> = vec![(a.clone(), mk(100 << 30)), (b.clone(), mk(300 << 30)), (c.clone(), mk(200 << 30)), (d.clone(), mk(900 << 30))];
        let r = rec(&[&a, &b, &c]);
        // d has the most room but holds none of it
        assert_eq!(stager(&r, &boxes), Some(b.as_str()));
        assert!(room(&r, &boxes).is_ok());
        let tight: Vec<(String, Arc<dyn PieceStore>)> = vec![(a.clone(), mk(10 << 30)), (b.clone(), mk(300 << 30)), (c.clone(), mk(200 << 30))];
        assert!(room(&r, &tight).unwrap_err().contains(&a[..8]));
    }
}
