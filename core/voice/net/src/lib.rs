//! A helper computer and the device that asks it (docs/design/dictation.md,
//! Offloading), over the app's own transport on `commonty/ai/1`. A helper
//! reads nothing from a peer until `helper::admit` says it is one of the
//! member's own devices; it writes nothing at all (no history, no audio, no
//! log of the text); the audio lives in memory for the one request and is
//! zeroed; a frame is length-checked before it is parsed.
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use commonty_ai_runtime::backend::{Backend, Event, Flow, Job};
use commonty_transport::{Conn, Error as NetError, Kind, NodeAddr, Stream, Transport};
use commonty_voice::helper::{self, Frame, Intake, Refusal};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The most time any one step of a request may take (tests shorten it with `set_step`).
pub const STEP: Duration = Duration::from_secs(120);

static STEP_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(120_000);

/// Shortens (or restores) the bound on every wait; for tests that look for a hang.
pub fn set_step(d: Duration) {
    STEP_MS.store(d.as_millis() as u64, std::sync::atomic::Ordering::SeqCst);
}

static JITTER_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static JITTER_STATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x9e37_79b9_7f4a_7c15);

/// For tests that look for a race: every wait in the helper path is preceded and followed by a pause of
/// up to `max` (0 turns it off), drawn from a generator seeded with `seed`, so a run that hung can be
/// run again with the same delays.
pub fn set_jitter(max: Duration, seed: u64) {
    JITTER_STATE.store(seed | 1, std::sync::atomic::Ordering::SeqCst);
    JITTER_MS.store(max.as_micros() as u64, std::sync::atomic::Ordering::SeqCst);
}

async fn jitter() {
    let max = JITTER_MS.load(std::sync::atomic::Ordering::Relaxed);
    if max == 0 {
        return;
    }
    // xorshift: the next of a shared sequence
    let mut x = JITTER_STATE.load(std::sync::atomic::Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    JITTER_STATE.store(x, std::sync::atomic::Ordering::Relaxed);
    tokio::time::sleep(Duration::from_micros(x % (max + 1))).await;
}

fn step() -> Duration {
    Duration::from_millis(STEP_MS.load(std::sync::atomic::Ordering::SeqCst))
}

/// Every wait in the helper path is bounded and written down while it lasts, so that a wait that
/// does not end says where it is stuck: `dump` lists the waits in flight, the threads and what
/// each sleeps on, and whatever the test added with `set_dump_hook`.
mod trace {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    static NEXT: AtomicU64 = AtomicU64::new(1);
    static IN_FLIGHT: Mutex<BTreeMap<u64, (&'static str, Instant)>> = Mutex::new(BTreeMap::new());
    type Hook = Box<dyn Fn() -> String + Send + Sync>;
    static HOOK: OnceLock<Mutex<Option<Hook>>> = OnceLock::new();

    pub struct Wait(u64);

    pub fn begin(label: &'static str) -> Wait {
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner()).insert(id, (label, Instant::now()));
        Wait(id)
    }

    impl Drop for Wait {
        fn drop(&mut self) {
            IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
        }
    }

    pub fn set_hook(h: Hook) {
        *HOOK.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
    }

    pub fn dump(stuck: &str) -> String {
        let mut out = format!("== a wait did not end: {stuck}\n-- waits in flight\n");
        for (id, (label, since)) in IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            out += &format!("  #{id} {label} for {:?}\n", since.elapsed());
        }
        out += "-- threads (name, state, kernel wait)\n";
        if let Ok(rd) = std::fs::read_dir("/proc/self/task") {
            for t in rd.flatten() {
                let p = t.path();
                let get = |f: &str| std::fs::read_to_string(p.join(f)).unwrap_or_default().trim().to_string();
                let state = get("stat").rsplit(") ").next().and_then(|r| r.chars().next()).unwrap_or('?');
                out += &format!("  {} {} {} {}\n", t.file_name().to_string_lossy(), get("comm"), state, get("wchan"));
            }
        }
        if let Some(h) = HOOK.get().and_then(|h| h.lock().ok()) {
            if let Some(h) = h.as_ref() {
                out += "-- the test's state\n";
                out += &h();
            }
        }
        out
    }
}

/// What a test adds to the dump of a wait that did not end (devices, switches, streams it holds).
pub fn set_dump_hook(h: impl Fn() -> String + Send + Sync + 'static) {
    trace::set_hook(Box::new(h));
}

/// A wait of at most `step()`, written down while it lasts; when it does not end, the state is
/// printed to stderr and the wait fails with the label.
async fn bound<T>(label: &'static str, f: impl std::future::Future<Output = T>) -> Result<T, Error> {
    bound_for(label, step(), f).await
}

/// The same with a limit of its own: the asking side waits for a helper as long as the audio could be
/// recognised in, not as long as an idle connection may sit.
async fn bound_for<T>(label: &'static str, limit: Duration, f: impl std::future::Future<Output = T>) -> Result<T, Error> {
    jitter().await;
    let _w = trace::begin(label);
    let waited = tokio::time::timeout(limit.min(step()), f).await;
    jitter().await;
    match waited {
        Ok(v) => Ok(v),
        Err(_) => {
            eprintln!("{}", trace::dump(label));
            Err(Error::Net(format!("timed out at {label}")))
        }
    }
}
/// How long a helper has to know whom it may serve and whether it is on, before it says it is busy.
const GATE: Duration = Duration::from_secs(3);
/// How long an asker waits for a helper to be reached.
const CONNECT: Duration = Duration::from_secs(8);
/// How long a helper has to answer after the last of the audio: a fixed part, and some per second of audio
/// (`Request::wait` says otherwise).
const ANSWER: Duration = Duration::from_secs(20);
const ANSWER_PER_SECOND: f32 = 4.0;
/// Raw audio bytes in one frame (base64 makes it a third larger, inside `MOST_FRAME`).
const CHUNK_BYTES: usize = 32 * 1024;

#[derive(Debug)]
pub enum Error {
    Net(String),
    /// the helper said no, and why
    Refused(String),
    /// the other end broke the protocol
    Protocol(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Net(e) => write!(f, "{e}"),
            Error::Refused(e) => write!(f, "refused: {e}"),
            Error::Protocol(e) => write!(f, "protocol: {e}"),
        }
    }
}
impl std::error::Error for Error {}

impl From<NetError> for Error {
    fn from(e: NetError) -> Error {
        Error::Net(e.to_string())
    }
}

async fn write_frame(s: &mut Stream, f: &Frame) -> Result<(), Error> {
    let bytes = serde_json::to_vec(f).map_err(|_| Error::Protocol("a frame did not encode"))?;
    if bytes.len() > helper::MOST_FRAME {
        return Err(Error::Protocol("a frame too large"));
    }
    let io = |e: std::io::Error| Error::Net(e.to_string());
    bound("write length", s.send.write_all(&(bytes.len() as u32).to_be_bytes())).await?.map_err(io)?;
    bound("write frame", s.send.write_all(&bytes)).await?.map_err(io)?;
    bound("flush", s.send.flush()).await?.map_err(io)
}

/// One frame, or None at the end of the stream. The length is checked before a byte is read.
async fn read_frame(s: &mut Stream) -> Result<Option<Frame>, Error> {
    read_frame_within(s, step()).await
}

/// The same, waiting for the first byte of it no longer than `first`.
async fn read_frame_within(s: &mut Stream, first: Duration) -> Result<Option<Frame>, Error> {
    let mut len = [0u8; 4];
    match bound_for("read length", first, s.recv.read_exact(&mut len)).await? {
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(Error::Net(e.to_string())),
        Ok(_) => {}
    }
    let n = u32::from_be_bytes(len) as usize;
    if n == 0 || n > helper::MOST_FRAME {
        return Err(Error::Protocol("a frame of a size not allowed"));
    }
    let mut body = vec![0u8; n];
    bound("read body", s.recv.read_exact(&mut body)).await?.map_err(|e| Error::Net(e.to_string()))?;
    helper::read_frame(&body).map(Some).ok_or(Error::Protocol("not a frame"))
}

/// What a helper knows of its own state, asked at each request.
pub struct Power {
    pub battery: Option<u8>,
    pub charging: bool,
    pub own_dictation: bool,
}

pub struct Helper {
    /// helping at all: the switch in Settings, and never on a phone (`helper::serves`); asked at each request
    pub enabled: Arc<dyn Fn() -> bool + Send + Sync>,
    pub backend: Arc<dyn Backend>,
    /// the member's own devices' keys, hex, from the newest account link
    pub devices: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    pub power: Arc<dyn Fn() -> Power + Send + Sync>,
    /// how long the device has to say whom it may serve before the helper says it is busy; None: three seconds
    pub gate_within: Option<Duration>,
}

impl Helper {
    /// Serves requests until the transport closes.
    pub async fn serve(self: Arc<Self>, t: Arc<dyn Transport>) {
        while let Some(conn) = t.accept().await {
            let me = self.clone();
            tokio::spawn(async move { me.handle(conn).await });
        }
    }

    /// Serves one connection a transport accepted (the device hands over those on this protocol).
    pub async fn handle(self: Arc<Self>, conn: Conn) {
        if conn.alpn() != helper::ALPN.as_bytes() {
            conn.close("not this protocol");
            return;
        }
        self.connection(conn).await;
    }

    /// Whether this peer may be helped right now: asked again at every request, so a device the
    /// account's list no longer names is refused at once, on a connection it already held.
    ///
    /// What it asks (the account's list, the switch, the power) belongs to the device, which may be busy with its
    /// own locks: it is asked on a thread of its own, never on the transport's, and given `GATE` to answer. A
    /// helper that cannot say who may use it, or whether it is on, is not asked of: it says it is busy.
    async fn gate(&self, conn: &Conn) -> Result<(), Refusal> {
        // only a device of the member's own: a box, or anything else the records know, is not
        if conn.peer().kind != Kind::Device {
            return Err(Refusal::NotMine);
        }
        let (devices, power, enabled) = (self.devices.clone(), self.power.clone(), self.enabled.clone());
        let asked = bound_for("gate", self.gate_within.unwrap_or(GATE), tokio::task::spawn_blocking(move || (devices(), power(), enabled()))).await;
        let Ok(Ok((devices, power, enabled))) = asked else { return Err(Refusal::Busy) };
        helper::admit(&conn.key().hex(), &devices, power.battery, power.charging, power.own_dictation)?;
        if !enabled {
            return Err(Refusal::Off);
        }
        Ok(())
    }

    /// A refusal: a stranger learns nothing, not even why; the member's own device is told.
    async fn refuse(conn: &Conn, r: Refusal, on: Option<Stream>) {
        if r != Refusal::NotMine {
            let stream = match on {
                Some(s) => Some(s),
                None => bound("refuse: accept", conn.accept()).await.ok().and_then(Result::ok),
            };
            if let Some(mut s) = stream {
                if write_frame(&mut s, &Frame::Refused { why: format!("{r:?}") }).await.is_ok() {
                    let _ = bound("refuse: shutdown", s.send.shutdown()).await;
                    // the answer is read before the connection goes
                    let _ = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
                }
            }
        }
        conn.close("refused");
    }

    async fn connection(&self, conn: Conn) {
        // before one frame is read: a device of the member's own, helping on, or closed
        if let Err(r) = self.gate(&conn).await {
            Self::refuse(&conn, r, None).await;
            return;
        }
        while let Ok(Ok(mut s)) = bound("wait for a request", conn.accept()).await {
            // and again for each request
            if let Err(r) = self.gate(&conn).await {
                Self::refuse(&conn, r, Some(s)).await;
                return;
            }
            if self.request(&mut s).await.is_err() {
                conn.close("a request broke the protocol");
                return;
            }
        }
    }

    /// An error is a broken protocol, which ends the connection. An asker that lets go of its request wants no answer to it, and may
    /// ask again on the same connection.
    async fn request(&self, s: &mut Stream) -> Result<(), Error> {
        let Some(Frame::Ask { languages, vocabulary, .. }) = read_frame(s).await? else { return Err(Error::Protocol("a request starts with Ask")) };
        let mut intake = Intake::default();
        loop {
            let frame = match read_frame(s).await {
                Ok(None) | Err(Error::Net(_)) => return Ok(()),
                f => f?,
            };
            match frame {
                Some(Frame::Audio { pcm }) => {
                    let bytes = B64.decode(pcm).map_err(|_| Error::Protocol("audio is not base64"))?;
                    if intake.push(&bytes).is_err() {
                        let _ = write_frame(s, &Frame::Refused { why: "too much audio".into() }).await;
                        return Err(Error::Protocol("too much audio"));
                    }
                }
                Some(Frame::End) => break,
                _ => return Err(Error::Protocol("audio, then End")),
            }
        }
        let pcm = intake.take();
        let backend = self.backend.clone();
        let mut model = tokio::task::spawn_blocking(move || {
            let mut job = Job::Transcribe { pcm, languages, context: vocabulary };
            let mut text = Vec::new();
            let mut lang = None;
            let run = backend.run(&job, &mut |e| {
                if let Event::Segment { text: t, lang: l, .. } = e {
                    text.push(t.trim().to_string());
                    lang = lang.take().or(l);
                }
                Flow::Go
            });
            // nothing of what was said stays here after the answer: the audio is zeroed, ran or not
            wipe(&mut job);
            run?;
            Ok::<_, commonty_ai_runtime::backend::Error>((text.join(" "), lang))
        });
        let mut given_up = false;
        let done = bound("the model", async {
            tokio::select! {
                done = &mut model => return done,
                // nothing comes after End: whatever is read here is the asker letting go
                _ = s.recv.read_u8() => given_up = true,
            }
            self.backend.hurry();
            model.await
        })
        .await?;
        let (text, lang) = match done.map_err(|_| Error::Protocol("the job was lost"))? {
            _ if given_up => return Ok(()),
            Ok(done) => done,
            Err(e) => return Err(Error::Net(e.to_string())),
        };
        write_frame(s, &Frame::Final { text, lang }).await
    }
}

/// Zeroes the audio of a job.
pub fn wipe(job: &mut Job) {
    if let Job::Transcribe { pcm, .. } = job {
        use zeroize::Zeroize;
        pcm.zeroize();
    }
}

/// What the asking device wants recognised.
pub struct Request<'a> {
    pub languages: Vec<String>,
    pub vocabulary: Vec<String>,
    pub model: String,
    pub pcm: &'a [f32],
    /// how long to wait for the answer once the audio is sent; None: as long as recognition of that much audio takes on a slow computer
    pub wait: Option<Duration>,
}

/// A connection to a helper; one that cannot be reached is known in seconds, so that the asker finishes on itself
/// without a long wait.
pub async fn dial(t: &dyn Transport, helper_addr: &NodeAddr) -> Result<Conn, Error> {
    Ok(bound_for("dial", CONNECT, t.dial(helper_addr, helper::ALPN.as_bytes())).await??)
}

/// Asks a helper to recognise `pcm`: the recognised text and its language.
pub async fn ask(t: &dyn Transport, helper_addr: &NodeAddr, r: Request<'_>) -> Result<(String, Option<String>), Error> {
    let conn = dial(t, helper_addr).await?;
    let out = ask_over(&conn, r).await;
    conn.close("done");
    out
}

/// The same over a connection already made (a few dictations in a row use one).
pub async fn ask_over(conn: &Conn, r: Request<'_>) -> Result<(String, Option<String>), Error> {
    // the answer is waited for as long as recognition on a slow computer takes, and no longer
    let answer_within = r.wait.unwrap_or(ANSWER + Duration::from_secs_f32(r.pcm.len() as f32 / 16_000.0 * ANSWER_PER_SECOND));
    async {
        let mut s = bound("open", conn.open()).await??;
        let mut bytes = helper::encode_pcm(r.pcm);
        // a helper that refuses answers at once and may stop listening: what it said is
        // read even when the writing failed
        let sent: Result<(), Error> = async {
            write_frame(&mut s, &Frame::Ask { languages: r.languages, vocabulary: r.vocabulary, model: r.model, clean_up: false }).await?;
            for chunk in bytes.chunks(CHUNK_BYTES) {
                write_frame(&mut s, &Frame::Audio { pcm: B64.encode(chunk) }).await?;
            }
            write_frame(&mut s, &Frame::End).await
        }
        .await;
        {
            use zeroize::Zeroize;
            bytes.zeroize();
        }
        let answer = read_frame_within(&mut s, answer_within).await;
        if let (Err(e), Err(_) | Ok(None)) = (sent, &answer) {
            return Err(e);
        }
        match answer? {
            Some(Frame::Final { text, lang }) => Ok((text, lang)),
            Some(Frame::Refused { why }) => Err(Error::Refused(why)),
            _ => Err(Error::Protocol("an answer, or a refusal")),
        }
    }
    .await
}
