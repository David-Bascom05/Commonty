//! The engine in a process of its own: what it does wrong (a crash in a
//! driver, a model that stops answering) ends that process and not the app,
//! and ending it gives all its memory back, the person's words in it too.
//! `Worker` is the app's side; `serve` the other, run by the app's own
//! program started with `FLAG`. Between them, over the child's input and
//! output, one JSON message a line, and after `Start` its bytes. The child ends when its input does, so
//! none is left behind by an app that is gone.
use crate::models::{self, Hardware};
use commonty_ai_engine::Ggml;
use commonty_ai_faces::models::Wants;
use commonty_ai_faces::{Face, Faces, Likeness, Picture, Ready};
use commonty_ai_reading::{reader::{Look, Reader}, Text};
use commonty_ai_runtime::backend::{Backend, Done, Event, Flow, Job, LoadSpec};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod looks;
pub use looks::{MOST_PICTURE, LooksFile, Not as NotLooked};

/// The app's program started with this is the engine and nothing else
pub const FLAG: &str = "--ai-engine";
/// Between two signs of life: a word, or a stretch of the question read
const SILENT: Duration = Duration::from_secs(60);
/// A model read from a slow disk, and a graphics driver preparing for it
const LOADING: Duration = Duration::from_secs(240);
/// A picture looked at: every face in it, on a slow computer
const LOOKING: Duration = Duration::from_secs(60);
/// How often whoever wants a text is asked whether it still does
const ASKED: Duration = Duration::from_millis(10);
/// What is kept of a start is some 40 MB
const MOST_START: usize = 512 << 20;

#[derive(Serialize, Deserialize)]
enum Ask {
    Hardware,
    /// `context`: its memory in tokens; 0: a chat's
    Load { sha256: String, path: PathBuf, gpu: bool, context: u32 },
    /// what was read of a start, in as many bytes after this line
    Start(usize),
    Run(Job),
    Stop,
    /// what finds and compares faces, by its files
    Faces(FaceFiles),
    /// a picture's width and height, its bytes after this line
    Look(usize, usize),
    /// what reads text in pictures, by its files
    Reader(TextFiles),
    /// as `Look`
    Read(usize, usize),
    /// what turns pictures, or words, into numbers to compare (commonty-looks)
    Looks(LooksFile),
    /// a picture's file, in as many bytes after this line
    Picture(usize),
    Words(String),
}

/// The files that read text in pictures (commonty-ai-reading), each checked against its hash by whoever asks
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextFiles {
    pub finds: PathBuf,
    pub reads: PathBuf,
    pub letters: PathBuf,
}

/// The files that find faces and tell them apart (commonty-ai-faces): each checked against its hash by whoever asks, or a
/// person's own
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceFiles {
    /// the hash of `numbers`, by which what it makes is known
    pub id: String,
    pub finder: PathBuf,
    pub points: PathBuf,
    pub numbers: PathBuf,
    /// None: a person's own file, which is asked itself
    pub known: Option<(Wants, Likeness)>,
}

impl Ask {
    /// how many bytes come after its line
    fn more(&self) -> usize {
        match self {
            Ask::Start(n) | Ask::Picture(n) => *n,
            Ask::Look(w, h) | Ask::Read(w, h) => w.saturating_mul(*h).saturating_mul(3),
            _ => 0,
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Hardware(Hardware),
    /// whether it is on the GPU
    Loaded(bool),
    Event(Event),
    /// as `Ask::Start`
    Start(usize),
    Done(Done),
    Failed(String),
    /// what finds faces is ready, and at what likeness its numbers mean one person, when that is known
    Ready(Option<Likeness>),
    Seen(Vec<Face>),
    /// what reads text is ready
    Reads,
    /// None: stopped
    Text(Option<Text>),
    Looking,
    Numbers(f32, Vec<i8>),
    /// this one picture, or line, could not be read
    Blind(String),
}

fn send<T: Serialize>(w: &mut impl Write, m: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)?;
    w.flush()
}

/// The next message, and the bytes `Start` brings; None: the other side is gone
fn next<T: serde::de::DeserializeOwned>(r: &mut impl BufRead, start: impl Fn(&T) -> usize) -> Option<(T, Vec<u8>)> {
    let mut line = String::new();
    if r.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let m = serde_json::from_str(&line).ok()?;
    let mut bytes = vec![0; Some(start(&m)).filter(|n| *n <= MOST_START)?];
    r.read_exact(&mut bytes).ok()?;
    Some((m, bytes))
}

fn load(engine: &Ggml, sha256: String, path: &Path, gpu: bool, most: u32) -> Result<bool, String> {
    let spec = |layers, context| LoadSpec { sha256: sha256.clone(), context: if most > 0 { most } else { context }, slots: 1, gpu_layers: Some(layers), cpu_moe: 0, threads: models::cores() };
    // a card whose memory something else took: the processor answers instead
    if gpu && engine.load(&spec(999, 16_384), path, None).is_ok() {
        return Ok(true);
    }
    engine.load(&spec(0, 8_192), path, None).map(|()| false).map_err(|e| e.to_string())
}

/// The files read, this process shut in, and only then a byte of them taken apart
fn shut_in_with<const N: usize>(files: [&Path; N]) -> Result<[Vec<u8>; N], String> {
    let mut all = [const { Vec::new() }; N];
    for (bytes, p) in all.iter_mut().zip(files) {
        let file = std::fs::File::open(p).map_err(|e| format!("the model could not be read: {e}"))?;
        let most = commonty_ai_engine::onnx::MOST_BYTES as u64;
        std::io::Read::read_to_end(&mut std::io::Read::take(file, most + 1), bytes).map_err(|e| format!("the model could not be read: {e}"))?;
    }
    #[cfg(target_os = "linux")]
    crate::shut::shut().map_err(|e| format!("the model's process could not be shut in: {e}"))?;
    Ok(all)
}

fn faces(files: &FaceFiles) -> Result<Ready, String> {
    let [finder, points, numbers] = shut_in_with([&files.finder, &files.points, &files.numbers])?;
    Ready::open(&files.id, &finder, &points, numbers, files.known, models::cores(), Arc::default())
}

fn reader(files: &TextFiles, stop: &Arc<AtomicBool>) -> Result<Reader, String> {
    let [finds, reads, letters] = shut_in_with([&files.finds, &files.reads, &files.letters])?;
    commonty_ai_engine::reading::open(&commonty_ai_engine::reading::Files { finds: &finds, reads: &reads, letters: &letters }, models::cores(), stop)
}

/// No crash file of this process. The limit alone does not stop a system that
/// hands crashes to a program (systemd-coredump), so on Linux it is made one
/// that is never dumped too
#[cfg(unix)]
fn no_crash_file() -> std::io::Result<()> {
    use rustix::process::{setrlimit, Resource, Rlimit};
    setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) })?;
    #[cfg(target_os = "linux")]
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    Ok(())
}

/// The engine's process, until its input ends; the exit code
pub fn serve() -> i32 {
    serve_to(&mut std::io::stdout())
}

/// `serve`, with its answers written to `out`
pub fn serve_to(out: &mut impl Write) -> i32 {
    // a crash here would write the chat it was reading to a file
    #[cfg(unix)]
    if let Err(e) = no_crash_file() {
        let _ = send(out, &Answer::Failed(format!("the engine cannot keep a crash from being written: {e}")));
        return 2;
    }
    if let Err(e) = commonty_ai_engine::cpu_supported() {
        let _ = send(out, &Answer::Failed(e));
        return 2;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, asks) = mpsc::channel();
    let heard = stop.clone();
    // Stop comes while an answer is written, so the input is read beside it
    std::thread::spawn(move || {
        let mut asked = std::io::stdin().lock();
        while let Some((ask, bytes)) = next(&mut asked, Ask::more) {
            match ask {
                Ask::Stop => heard.store(true, Ordering::SeqCst),
                ask => {
                    // a stop that came after the picture before this one was read was not for this one
                    if matches!(ask, Ask::Read(..)) {
                        heard.store(false, Ordering::SeqCst);
                    }
                    if tx.send((ask, bytes)).is_err() {
                        break;
                    }
                }
            }
        }
        // the app is gone: whatever is being written is for nobody
        std::process::exit(0);
    });
    let engine = Ggml::new();
    let mut ready: Option<Ready> = None;
    let mut reads: Option<Reader> = None;
    let mut looking = looks::Looking::default();
    for (ask, bytes) in asks {
        let answer = match ask {
            Ask::Hardware => Answer::Hardware(Hardware { gpu: commonty_ai_engine::gpu(), ram: models::ram() }),
            Ask::Load { sha256, path, gpu, context } => load(&engine, sha256, &path, gpu, context).map_or_else(Answer::Failed, Answer::Loaded),
            Ask::Run(job) => {
                let done = engine.run(&job, &mut |e| {
                    let told = send(out, &Answer::Event(e)).is_ok();
                    if told && !stop.load(Ordering::SeqCst) { Flow::Go } else { Flow::Stop }
                });
                // it was for this answer, or came just after its end
                stop.store(false, Ordering::SeqCst);
                if let Some(s) = engine.take_start() {
                    if send(out, &Answer::Start(s.len())).and_then(|()| out.write_all(&s)).is_err() {
                        return 1;
                    }
                }
                done.map_or_else(|e| Answer::Failed(e.to_string()), Answer::Done)
            }
            Ask::Start(_) => {
                engine.give_start(&bytes);
                continue;
            }
            Ask::Stop => continue,
            Ask::Faces(files) => faces(&files).map_or_else(Answer::Failed, |r| {
                let like = r.likeness();
                ready = Some(r);
                Answer::Ready(like)
            }),
            Ask::Look(w, h) => {
                let seen = Picture::new(w, h, &bytes).and_then(|p| ready.as_mut().ok_or("no model is loaded")?.look(&p));
                seen.map_or_else(Answer::Failed, Answer::Seen)
            }
            Ask::Reader(files) => reader(&files, &stop).map_or_else(Answer::Failed, |r| {
                reads = Some(r);
                Answer::Reads
            }),
            Ask::Read(width, height) => {
                let picture = commonty_ai_reading::Picture::of(width, height, &bytes).ok_or("not a picture".to_string());
                let text = picture.and_then(|p| reads.as_mut().ok_or("no model is loaded")?.read(p, Look::default()));
                text.map_or_else(Answer::Failed, Answer::Text)
            }
            Ask::Looks(file) => looking.open(&file),
            Ask::Picture(_) => looking.picture(&bytes),
            Ask::Words(line) => looking.words(&line),
        };
        if send(out, &answer).is_err() {
            return 1;
        }
    }
    0
}

struct Live {
    child: Arc<Mutex<Child>>,
    stdin: ChildStdin,
    answers: Receiver<(Answer, Vec<u8>)>,
    /// the model in it, and whether on the GPU
    model: Option<(String, bool)>,
    /// what finds faces in it
    faces: Option<(FaceFiles, Option<Likeness>)>,
    /// what reads text in it
    reader: Option<TextFiles>,
    looks: Option<LooksFile>,
}

impl Live {
    fn wait(&self, most: Duration) -> Result<Answer, String> {
        self.wait_all(most).map(|(a, _)| a)
    }

    fn wait_all(&self, most: Duration) -> Result<(Answer, Vec<u8>), String> {
        match self.answers.recv_timeout(most) {
            Ok((Answer::Failed(e), _)) => Err(e),
            Ok(a) => Ok(a),
            Err(RecvTimeoutError::Timeout) => Err("The model stopped answering".into()),
            Err(RecvTimeoutError::Disconnected) => Err("The model ended unexpectedly".into()),
        }
    }
}

fn end(child: &Mutex<Child>) {
    let mut c = child.lock().unwrap_or_else(|e| e.into_inner());
    let _ = c.kill();
    let _ = c.wait();
}

impl Drop for Live {
    fn drop(&mut self) {
        end(&self.child);
    }
}

type Program = Arc<dyn Fn() -> Command + Send + Sync>;

struct Start {
    sha256: String,
    gpu: bool,
    bytes: Vec<u8>,
}

/// One engine process, started when it is first needed
pub struct Worker {
    program: Program,
    live: Mutex<Option<Live>>,
    /// the process now, to end it while it answers
    now: Mutex<Option<Arc<Mutex<Child>>>>,
    /// how often `end` was asked for
    ends: AtomicU64,
    /// what a model, here or on the GPU, read of the newest `Job::Generate` start:
    /// given to the next process, which then need not read it again. A
    /// start is the app's own words, the same for everyone, never a person's
    start: Mutex<Option<Start>>,
}

/// What is asked of the engine from one moment on. An `end` since then ends
/// this too: however late it comes to it, it starts no process
#[derive(Clone, Copy)]
pub struct Turn<'a> {
    worker: &'a Worker,
    began: u64,
}

/// Tests start their engine in a way of their own (feature `testing`)
#[cfg(feature = "testing")]
pub static INSTEAD: std::sync::OnceLock<Program> = std::sync::OnceLock::new();

/// This program again, as the engine
pub fn this_program() -> Program {
    #[cfg(feature = "testing")]
    if let Some(p) = INSTEAD.get() {
        return p.clone();
    }
    Arc::new(|| {
        let mut c = Command::new(std::env::current_exe().unwrap_or_default());
        c.arg(FLAG);
        c
    })
}

impl Worker {
    pub fn new(program: Program) -> Worker {
        Worker { program, live: Mutex::new(None), now: Mutex::new(None), ends: AtomicU64::new(0), start: Mutex::new(None) }
    }

    /// Ends the process, whatever it is doing: an answer being written fails
    /// at once, and one that has yet to come to it fails too. The next turn
    /// starts another
    pub fn end(&self) {
        // before the process is looked for: one started since then sees it
        self.ends.fetch_add(1, Ordering::SeqCst);
        if let Some(c) = self.now.lock().unwrap_or_else(|e| e.into_inner()).take() {
            end(&c);
        }
    }

    /// Its memory given back too, when something else needs it
    pub fn forget_start(&self) {
        *self.start.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn turn(&self) -> Turn<'_> {
        Turn { worker: self, began: self.ends.load(Ordering::SeqCst) }
    }

    pub fn running(&self) -> bool {
        self.now.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    fn start(&self) -> Result<Live, String> {
        let mut child = (self.program)().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("The model could not start: {e}"))?;
        let (stdin, stdout) = (child.stdin.take().ok_or("no input")?, child.stdout.take().ok_or("no output")?);
        let (tx, answers) = mpsc::channel();
        // ends when the process does
        std::thread::spawn(move || {
            let mut said = BufReader::new(stdout);
            while let Some(a) = next(&mut said, |a| if let Answer::Start(n) = a { *n } else { 0 }) {
                if tx.send(a).is_err() {
                    break;
                }
            }
        });
        let child = Arc::new(Mutex::new(child));
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) = Some(child.clone());
        Ok(Live { child, stdin, answers, model: None, faces: None, reader: None, looks: None })
    }
}

impl Turn<'_> {
    /// Whether an `end` was asked for since it began
    pub fn ended(&self) -> bool {
        self.over()
    }

    fn over(&self) -> bool {
        self.worker.ends.load(Ordering::SeqCst) != self.began
    }

    /// `f` with the process, started if there is none; one that failed is
    /// ended, and the next call starts another
    fn with<T>(&self, f: impl FnOnce(&mut Live) -> Result<T, String>) -> Result<T, String> {
        let w = self.worker;
        let mut slot = w.live.lock().unwrap_or_else(|e| e.into_inner());
        // ended between two answers
        if !w.running() {
            *slot = None;
        }
        if self.over() {
            return Err("ended".into());
        }
        if slot.is_none() {
            *slot = Some(w.start()?);
        }
        // once more: an end as it started may have found no process yet
        let r = if self.over() { Err("ended".into()) } else { f(slot.as_mut().ok_or("no process")?) };
        if r.is_err() {
            *slot = None;
            w.now.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
        r
    }

    pub fn hardware(&self) -> Result<Hardware, String> {
        self.with(|l| {
            send(&mut l.stdin, &Ask::Hardware).map_err(|e| e.to_string())?;
            match l.wait(SILENT)? {
                Answer::Hardware(h) => Ok(h),
                _ => Err("not an answer".into()),
            }
        })
    }

    /// The model `sha256` at `path` (a checked file), loaded unless it is
    /// already; whether it is on the GPU
    pub fn load(&self, sha256: &str, path: &Path, gpu: bool) -> Result<bool, String> {
        self.load_for(sha256, path, gpu, 0)
    }

    /// `load` with a memory of `context` tokens, for a model that is no chat; 0: a chat's
    pub fn load_for(&self, sha256: &str, path: &Path, gpu: bool, context: u32) -> Result<bool, String> {
        self.with(|l| {
            if let Some((_, on)) = l.model.as_ref().filter(|m| m.0 == sha256) {
                return Ok(*on);
            }
            l.model = None;
            send(&mut l.stdin, &Ask::Load { sha256: sha256.into(), path: path.into(), gpu, context }).map_err(|e| e.to_string())?;
            match l.wait(LOADING)? {
                Answer::Loaded(on) => {
                    if let Some(s) = self.worker.start.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|s| s.sha256 == sha256 && s.gpu == on) {
                        send(&mut l.stdin, &Ask::Start(s.bytes.len())).and_then(|()| l.stdin.write_all(&s.bytes)).and_then(|()| l.stdin.flush()).map_err(|e| e.to_string())?;
                    }
                    l.model = Some((sha256.into(), on));
                    Ok(on)
                }
                _ => Err("not an answer".into()),
            }
        })
    }

    /// What finds faces, ready; the likeness at which two are one person, None when a person's own file does not
    /// say. Its process opens no file after them, so another model is another process
    pub fn faces(&self, files: &FaceFiles) -> Result<Option<Likeness>, String> {
        let other = self.with(|l| Ok(l.faces.as_ref().is_some_and(|f| f.0 != *files) || l.model.is_some() || l.reader.is_some() || l.looks.is_some()))?;
        if other {
            // (an error ends it)
            let _ = self.with(|_| Err::<(), _>(String::new()));
        }
        self.with(|l| {
            if let Some((_, like)) = l.faces {
                return Ok(like);
            }
            send(&mut l.stdin, &Ask::Faces(files.clone())).map_err(|e| e.to_string())?;
            match l.wait(LOADING)? {
                Answer::Ready(like) => {
                    l.faces = Some((files.clone(), like));
                    Ok(like)
                }
                _ => Err("not an answer".into()),
            }
        })
    }

    /// The faces of a picture. Never starts a process: one ended since `faces` (a lock) is given no picture
    pub fn look(&self, w: usize, h: usize, rgb: &[u8]) -> Result<Vec<Face>, String> {
        // held here too: the other side reads as many bytes as it is told
        Picture::new(w, h, rgb)?;
        self.with(|l| {
            if l.faces.is_none() {
                return Err("no model is loaded".into());
            }
            send(&mut l.stdin, &Ask::Look(w, h)).and_then(|()| l.stdin.write_all(rgb)).and_then(|()| l.stdin.flush()).map_err(|e| e.to_string())?;
            match l.wait(LOOKING)? {
                Answer::Seen(f) => Ok(f),
                _ => Err("not an answer".into()),
            }
        })
    }

    /// What reads text in pictures, ready. As `faces`, another model is another process
    pub fn reader(&self, files: &TextFiles) -> Result<(), String> {
        if self.with(|l| Ok(l.reader.as_ref().is_some_and(|f| f != files) || l.model.is_some() || l.faces.is_some() || l.looks.is_some()))? {
            // (an error ends it)
            let _ = self.with(|_| Err::<(), _>(String::new()));
        }
        self.with(|l| {
            if l.reader.is_some() {
                return Ok(());
            }
            send(&mut l.stdin, &Ask::Reader(files.clone())).map_err(|e| e.to_string())?;
            match l.wait(LOADING)? {
                Answer::Reads => {
                    l.reader = Some(files.clone());
                    Ok(())
                }
                _ => Err("not an answer".into()),
            }
        })
    }

    /// The text in a picture; None when `go_on` said no, which it is asked all the while. Never starts a process, as `look`
    pub fn read(&self, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, String> {
        commonty_ai_reading::Picture::of(w, h, rgb).ok_or("not a picture")?;
        self.with(|l| {
            if l.reader.is_none() {
                return Err("no model is loaded".into());
            }
            send(&mut l.stdin, &Ask::Read(w, h)).and_then(|()| l.stdin.write_all(rgb)).and_then(|()| l.stdin.flush()).map_err(|e| e.to_string())?;
            let (began, mut told) = (std::time::Instant::now(), false);
            loop {
                if !told && !go_on() {
                    told = true;
                    send(&mut l.stdin, &Ask::Stop).map_err(|e| e.to_string())?;
                }
                match l.answers.recv_timeout(ASKED) {
                    // one that was ready as it was stopped is given all the same
                    Ok((Answer::Text(text), _)) => return Ok(text),
                    Ok((Answer::Failed(e), _)) => return Err(e),
                    Ok(_) => return Err("not an answer".into()),
                    Err(RecvTimeoutError::Timeout) if began.elapsed() < LOOKING => {}
                    Err(RecvTimeoutError::Timeout) => return Err("The model stopped answering".into()),
                    Err(RecvTimeoutError::Disconnected) => return Err("The model ended unexpectedly".into()),
                }
            }
        })
    }

    /// Each event as it comes. Never starts a process: one ended since its
    /// `load` (a lock) is not given the words. `out` is told how far it is while the
    /// question is still being read
    pub fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, String> {
        self.with(|l| {
            let (sha256, gpu) = l.model.clone().ok_or("no model is loaded")?;
            send(&mut l.stdin, &Ask::Run(job.clone())).map_err(|e| e.to_string())?;
            let mut stopped = false;
            loop {
                let (answer, bytes) = l.wait_all(SILENT)?;
                match answer {
                    Answer::Start(_) => *self.worker.start.lock().unwrap_or_else(|e| e.into_inner()) = Some(Start { sha256: sha256.clone(), gpu, bytes }),
                    Answer::Event(e) if !stopped => {
                        if out(e) == Flow::Stop {
                            stopped = true;
                            send(&mut l.stdin, &Ask::Stop).map_err(|e| e.to_string())?;
                        }
                    }
                    Answer::Event(_) => {}
                    Answer::Done(d) => return Ok(d),
                    _ => return Err("not an answer".into()),
                }
            }
        })
    }
}
