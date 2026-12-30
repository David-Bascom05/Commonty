//! The speech and clean-up models in a process of their own
//! (docs/design/dictation.md, The engine's process). A model that stops answering can hold
//! a dictation for as long as it likes; in another process it can be ended by its process id
//! and started again, and the recording, which stays in this process's memory, is given to the
//! new one. `Worker` is a `Backend` that does that; `serve` is the other side, run by the app
//! when it is started with the worker flag, and by the tests with a stand-in.
//!
//! The two sides talk over the child's standard input and output in frames: four bytes of
//! length and a JSON message, and after a request for recognition one frame of raw samples
//! (little-endian f32), so audio is never turned into text on the way.
use commonty_ai_runtime::backend::{Backend, Described, Done, Error, Event, Flow, Job, LoadSpec};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What an error says when the engine process stopped answering (and was ended and started again without luck).
pub const NOT_ANSWERING: &str = "did not answer";

/// What the worker loads when it starts: the folder of the models, and whether the clean-up model too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Init {
    pub dir: String,
    pub brain: bool,
}

#[derive(Serialize, Deserialize)]
enum Ask {
    Init(Init),
    /// the job, its samples (if it has any) following as one raw frame
    Run(Job),
    /// the job that runs is no longer wanted (`Backend::hurry`); no answer
    Hurry,
    /// the recording is over: nothing of it is kept (`Backend::clear`); no answer
    Clear,
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Ready,
    Event(Event),
    Done(Done),
    /// the model said no (not a hang: asking again would say it again)
    Failed(String),
}

fn write_frame(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(&(bytes.len() as u32).to_be_bytes())?;
    w.write_all(bytes)?;
    w.flush()
}

/// The largest frame either side takes: ten minutes of samples and a little more.
const MOST_FRAME: usize = 4 * 16_000 * 700;

fn read_frame(r: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    if n > MOST_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a frame too large"));
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body)?;
    Ok(body)
}

fn send<T: Serialize>(w: &mut impl Write, m: &T) -> std::io::Result<()> {
    write_frame(w, &serde_json::to_vec(m).map_err(std::io::Error::other)?)
}

fn samples_to_bytes(s: &[f32]) -> Vec<u8> {
    s.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn bytes_to_samples(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// The worker's side: loads what `make` gives for `Init`, then answers requests until its input ends.
/// Returns the process's exit code.
pub fn serve(mut input: impl Read + Send + 'static, mut output: impl Write, make: impl FnOnce(&Init) -> Result<Arc<dyn Backend>, String>) -> i32 {
    let Ok(first) = read_frame(&mut input) else { return 1 };
    let Ok(Ask::Init(init)) = serde_json::from_slice::<Ask>(&first) else { return 1 };
    let backend = match make(&init) {
        Ok(b) => b,
        Err(why) => {
            let _ = send(&mut output, &Answer::Failed(why));
            return 2;
        }
    };
    if send(&mut output, &Answer::Ready).is_err() {
        return 1;
    }
    // the requests are read on a thread of their own, so that a job can be given up while it runs. It ends with the input,
    // or with the process
    let (tx, asked) = mpsc::channel();
    let told = backend.clone();
    std::thread::spawn(move || {
        while let Ok(frame) = read_frame(&mut input) {
            let ask = match serde_json::from_slice::<Ask>(&frame) {
                Ok(Ask::Hurry) => {
                    told.hurry();
                    continue;
                }
                Ok(Ask::Run(mut job)) => {
                    if let Job::Transcribe { pcm, .. } = &mut job {
                        let Ok(mut raw) = read_frame(&mut input) else { break };
                        *pcm = bytes_to_samples(&raw);
                        raw.fill(0);
                    }
                    Some(Ask::Run(job))
                }
                Ok(Ask::Clear) => Some(Ask::Clear),
                _ => None,
            };
            let bad = ask.is_none();
            if tx.send(ask).is_err() || bad {
                return;
            }
        }
        // nobody is there for the answer
        told.hurry();
    });
    while let Ok(ask) = asked.recv() {
        let mut job = match ask {
            Some(Ask::Run(job)) => job,
            Some(Ask::Clear) => {
                let _ = backend.clear(0);
                continue;
            }
            _ => return 1,
        };
        let mut broken = false;
        let result = backend.run(&job, &mut |e| {
            if send(&mut output, &Answer::Event(e)).is_err() {
                broken = true;
                return Flow::Stop;
            }
            Flow::Go
        });
        // the samples are the person's: gone from this process as soon as the model is done with them
        if let Job::Transcribe { pcm, .. } = &mut job {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        let reply = match result {
            Ok(done) => Answer::Done(done),
            Err(e) => Answer::Failed(e.to_string()),
        };
        if broken || send(&mut output, &reply).is_err() {
            return 1;
        }
    }
    0
}

/// How long a request may take before the process is taken for hung: a fixed part for loading and
/// start-up, and a multiple of the audio (recognition is several times faster than speech on a
/// computer that has no GPU, so the multiple is generous).
pub fn default_deadline(job: &Job) -> Duration {
    match job {
        Job::Transcribe { pcm, .. } => Duration::from_secs(60) + Duration::from_secs_f32(pcm.len() as f32 / 16_000.0 * 6.0),
        _ => Duration::from_secs(120),
    }
}

/// The process's input: a request is written whole before another
type Mouth = Arc<Mutex<ChildStdin>>;

struct Live {
    child: Child,
    stdin: Mouth,
    answers: Receiver<Answer>,
}

impl Live {
    fn end(mut self) -> u32 {
        let pid = self.child.id();
        let _ = self.child.kill();
        let _ = self.child.wait();
        pid
    }
}

/// A `Backend` over a worker process that is started when first needed, watched at every request,
/// ended by its process id when it does not answer in time, and started again with the same samples.
pub struct Worker {
    command: Arc<dyn Fn() -> Command + Send + Sync>,
    init: Init,
    deadline: Arc<dyn Fn(&Job) -> Duration + Send + Sync>,
    /// how long the worker may take to load its models
    start: Duration,
    live: Mutex<Option<Live>>,
    /// the input of the process that runs, for what is said to it during a request (`live` is held then)
    mouth: Mutex<Option<Mouth>>,
    /// the processes ended for not answering, for the tests and the log
    ended: Mutex<Vec<u32>>,
    /// set once a process has failed to answer, or a request only the processor could do: the next ones are told to use the
    /// processor (the graphics card may be what failed)
    processor_only: std::sync::atomic::AtomicBool,
    /// the request that runs was given up (`hurry`): what it says then is no reason for another try
    given_up: std::sync::atomic::AtomicBool,
}

/// How many times a request is tried: once, and once more on a new process.
const TRIES: usize = 2;
/// How long a process that may use the graphics card has to load its models: a driver that hangs there is left for the processor
const WITH_CARD: Duration = Duration::from_secs(90);

impl Worker {
    pub fn new(command: Arc<dyn Fn() -> Command + Send + Sync>, init: Init) -> Worker {
        Worker { command, init, deadline: Arc::new(default_deadline), start: Duration::from_secs(300), live: Mutex::new(None), mouth: Mutex::new(None), ended: Mutex::new(Vec::new()), processor_only: Default::default(), given_up: Default::default() }
    }

    pub fn with_deadlines(mut self, start: Duration, deadline: Arc<dyn Fn(&Job) -> Duration + Send + Sync>) -> Worker {
        self.start = start;
        self.deadline = deadline;
        self
    }

    /// Starts the process now, behind the caller, if it is not running: the models load while the person is
    /// still speaking. A request that comes meanwhile waits for it. Nothing is waited for here.
    pub fn warm(self: &Arc<Worker>) {
        let w = self.clone();
        // ends when the process is up (or did not start: the first request tries again)
        std::thread::spawn(move || {
            let mut slot = w.live.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                if let Ok(l) = w.spawn() {
                    *slot = Some(l);
                }
            }
        });
    }

    /// The process ids ended because they did not answer, oldest first.
    pub fn ended(&self) -> Vec<u32> {
        self.ended.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The process id now running, if one is.
    pub fn pid(&self) -> Option<u32> {
        self.live.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|l| l.child.id())
    }

    fn spawn(&self) -> Result<Live, Error> {
        let mut command = (self.command)();
        let processor = self.processor_only.load(Relaxed);
        if processor {
            command.env("COMMONTY_ENGINE_CPU", "1");
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| Error::Engine(format!("the engine process did not start: {e}")))?;
        let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(Error::Engine("the engine process has no pipes".into()));
        };
        let (tx, answers) = mpsc::channel();
        // ends when the process does: killing it closes its output
        std::thread::spawn(move || {
            while let Ok(frame) = read_frame(&mut stdout) {
                let Ok(a) = serde_json::from_slice::<Answer>(&frame) else { break };
                if tx.send(a).is_err() {
                    break;
                }
            }
        });
        if send(&mut stdin, &Ask::Init(self.init.clone())).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            self.ended.lock().unwrap_or_else(|e| e.into_inner()).push(child.id());
            self.processor_only.store(true, Relaxed);
            return Err(Error::Engine("the engine process did not take its start-up".into()));
        }
        let stdin = Arc::new(Mutex::new(stdin));
        *self.mouth.lock().unwrap_or_else(|e| e.into_inner()) = Some(stdin.clone());
        let live = Live { child, stdin, answers };
        match live.answers.recv_timeout(if processor { self.start } else { self.start.min(WITH_CARD) }) {
            Ok(Answer::Ready) => Ok(live),
            Ok(Answer::Failed(why)) => {
                live.end();
                Err(Error::Engine(why))
            }
            _ => {
                let pid = live.end();
                self.ended.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
                // it died or hung while it loaded, which a driver can do as well
                self.processor_only.store(true, Relaxed);
                Err(Error::Engine(format!("the engine process {pid} did not load its models")))
            }
        }
    }

    /// Said to the process beside its requests, if one runs; nothing is waited for
    fn say(&self, ask: &Ask) {
        let mouth = self.mouth.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(m) = mouth {
            let _ = send(&mut *m.lock().unwrap_or_else(|e| e.into_inner()), ask);
        }
    }

    /// One try on the process now running: its events and then how it ended; Err(()) when it did not answer.
    fn once(&self, live: &mut Live, job: &Job) -> Result<(Vec<Event>, Result<Done, Error>), ()> {
        let mut shell = job.clone();
        if let Job::Transcribe { pcm, .. } = &mut shell {
            pcm.clear();
        }
        {
            let mut stdin = live.stdin.lock().unwrap_or_else(|e| e.into_inner());
            send(&mut *stdin, &Ask::Run(shell)).map_err(|_| ())?;
            if let Job::Transcribe { pcm, .. } = job {
                let mut raw = samples_to_bytes(pcm);
                let sent = write_frame(&mut *stdin, &raw);
                raw.fill(0);
                sent.map_err(|_| ())?;
            }
        }
        let limit = (self.deadline)(job);
        let mut events = Vec::new();
        loop {
            match live.answers.recv_timeout(limit) {
                Ok(Answer::Event(e)) => events.push(e),
                Ok(Answer::Done(d)) => return Ok((events, Ok(d))),
                Ok(Answer::Failed(why)) => return Ok((events, Err(Error::Engine(why)))),
                Ok(Answer::Ready) => {}
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => return Err(()),
            }
        }
    }
}

impl Drop for Worker {
    // the lock drops the recorder and with it the worker: its process goes with it
    fn drop(&mut self) {
        self.unload();
    }
}

impl Backend for Worker {
    fn describe(&self) -> Described {
        Described { engine: "ggml (own process)".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }

    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), Error> {
        Ok(())
    }

    fn unload(&self) {
        self.mouth.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(l) = self.live.lock().unwrap_or_else(|e| e.into_inner()).take() {
            l.end();
        }
    }

    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        let mut last = Error::Engine("the engine did not answer".into());
        // the model said no, with the graphics card: said again if the processor cannot either
        let mut refused = false;
        self.given_up.store(false, Relaxed);
        for attempt in 1..=TRIES {
            let mut slot = self.live.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                match self.spawn() {
                    Ok(l) => *slot = Some(l),
                    Err(e) => {
                        if !refused {
                            last = e;
                        }
                        continue;
                    }
                }
            }
            let live = slot.as_mut().expect("just set");
            match self.once(live, job) {
                // the card may be what refused (its memory is full): once more without it
                Ok((_, Err(e))) if attempt < TRIES && !self.processor_only.load(Relaxed) && !self.given_up.load(Relaxed) => {
                    slot.take().map(Live::end);
                    self.processor_only.store(true, Relaxed);
                    (refused, last) = (true, e);
                }
                Ok((events, result)) => {
                    if refused && result.is_err() {
                        // not the card's doing: the next process may use it again
                        slot.take().map(Live::end);
                        self.processor_only.store(false, Relaxed);
                    }
                    // the events are given once the request is whole, so a request that is tried again
                    // gives none of the first try's
                    for e in events {
                        if out(e) == Flow::Stop {
                            break;
                        }
                    }
                    return result;
                }
                Err(()) => {
                    let pid = slot.take().map(Live::end).unwrap_or(0);
                    self.ended.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
                    // whatever failed, the next process goes without the graphics card: slower, and certain
                    self.processor_only.store(true, Relaxed);
                    eprintln!("dictation: engine process {pid} did not answer (try {attempt} of {TRIES}); ended it, the recording is kept");
                    last = Error::Engine(format!("the engine process {pid} did not answer"));
                }
            }
        }
        Err(last)
    }

    fn hurry(&self) {
        self.given_up.store(true, Relaxed);
        self.say(&Ask::Hurry);
    }

    fn clear(&self, _: u32) -> Result<(), Error> {
        self.say(&Ask::Clear);
        Ok(())
    }
}
