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

/// The most time any one step of a request may take.
pub const STEP: Duration = Duration::from_secs(120);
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
    s.send.write_all(&(bytes.len() as u32).to_be_bytes()).await.map_err(io)?;
    s.send.write_all(&bytes).await.map_err(io)?;
    s.send.flush().await.map_err(io)
}

/// One frame, or None at the end of the stream. The length is checked before a byte is read.
async fn read_frame(s: &mut Stream) -> Result<Option<Frame>, Error> {
    let mut len = [0u8; 4];
    match tokio::time::timeout(STEP, s.recv.read_exact(&mut len)).await {
        Err(_) => return Err(Error::Net("timed out".into())),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Ok(Err(e)) => return Err(Error::Net(e.to_string())),
        Ok(Ok(_)) => {}
    }
    let n = u32::from_be_bytes(len) as usize;
    if n == 0 || n > helper::MOST_FRAME {
        return Err(Error::Protocol("a frame of a size not allowed"));
    }
    let mut body = vec![0u8; n];
    tokio::time::timeout(STEP, s.recv.read_exact(&mut body)).await.map_err(|_| Error::Net("timed out".into()))?.map_err(|e| Error::Net(e.to_string()))?;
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
    fn gate(&self, conn: &Conn) -> Result<(), Refusal> {
        // only a device of the member's own: a box, or anything else the records know, is not
        if conn.peer().kind != Kind::Device {
            return Err(Refusal::NotMine);
        }
        let power = (self.power)();
        helper::admit(&conn.key().hex(), &(self.devices)(), power.battery, power.charging, power.own_dictation)?;
        if !(self.enabled)() {
            return Err(Refusal::Off);
        }
        Ok(())
    }

    /// A refusal: a stranger learns nothing, not even why; the member's own device is told.
    async fn refuse(conn: &Conn, r: Refusal, on: Option<Stream>) {
        if r != Refusal::NotMine {
            let stream = match on {
                Some(s) => Some(s),
                None => tokio::time::timeout(STEP, conn.accept()).await.ok().and_then(Result::ok),
            };
            if let Some(mut s) = stream {
                if write_frame(&mut s, &Frame::Refused { why: format!("{r:?}") }).await.is_ok() {
                    let _ = s.send.shutdown().await;
                    // the answer is read before the connection goes
                    let _ = tokio::time::timeout(Duration::from_secs(3), conn.closed()).await;
                }
            }
        }
        conn.close("refused");
    }

    async fn connection(&self, conn: Conn) {
        // before one frame is read: a device of the member's own, helping on, or closed
        if let Err(r) = self.gate(&conn) {
            Self::refuse(&conn, r, None).await;
            return;
        }
        while let Ok(mut s) = conn.accept().await {
            // and again for each request
            if let Err(r) = self.gate(&conn) {
                Self::refuse(&conn, r, Some(s)).await;
                return;
            }
            if self.request(&mut s).await.is_err() {
                conn.close("a request broke the protocol");
                return;
            }
        }
    }

    async fn request(&self, s: &mut Stream) -> Result<(), Error> {
        let Some(Frame::Ask { languages, vocabulary, .. }) = read_frame(s).await? else { return Err(Error::Protocol("a request starts with Ask")) };
        let mut intake = Intake::default();
        loop {
            match read_frame(s).await? {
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
        let (text, lang) = tokio::task::spawn_blocking(move || {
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
        })
        .await
        .map_err(|_| Error::Protocol("the job was lost"))?
        .map_err(|e| Error::Net(e.to_string()))?;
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
}

/// Asks a helper to recognise `pcm`: the recognised text and its language.
pub async fn ask(t: &dyn Transport, helper_addr: &NodeAddr, r: Request<'_>) -> Result<(String, Option<String>), Error> {
    let conn = tokio::time::timeout(STEP, t.dial(helper_addr, helper::ALPN.as_bytes())).await.map_err(|_| Error::Net("timed out".into()))??;
    let out = ask_over(&conn, r).await;
    conn.close("done");
    out
}

/// The same over a connection already made (a few dictations in a row use one).
pub async fn ask_over(conn: &Conn, r: Request<'_>) -> Result<(String, Option<String>), Error> {
    async {
        let mut s = conn.open().await?;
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
        let answer = read_frame(&mut s).await;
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
