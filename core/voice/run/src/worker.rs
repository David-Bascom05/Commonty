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
    /// the job asked for last is to end now, if it has not
    Stop,
    /// what was kept of a recording is let go of (`Backend::clear`); nothing is answered
    Clear,
}

/// What is read from the input and waits for the model.
enum Next {
    Run(Job),
    Clear,
    /// not a request: the other side is not what it should be
    Broken,
}

/// How many requests were read, and how many of them are done with.
#[derive(Default)]
struct Count {
    read: u64,
    done: u64,
}

/// Reads the requests as they come, so that a stop is seen while the model runs. Ends with the input.
fn read_requests(mut input: impl Read, count: &Mutex<Count>, backend: &dyn Backend, next: &mpsc::Sender<Next>) {
    while let Ok(frame) = read_frame(&mut input) {
        let n = match serde_json::from_slice::<Ask>(&frame) {
            Ok(Ask::Run(mut job)) => 'job: {
                if let Job::Transcribe { pcm, .. } = &mut job {
                    let Ok(raw) = read_frame(&mut input) else { break 'job Next::Broken };
                    *pcm = bytes_to_samples(&raw);
                }
                Next::Run(job)
            }
            Ok(Ask::Clear) => Next::Clear,
            Ok(Ask::Stop) => {
                // a stop that comes when its job is done stops nothing: the next job is not its
                let c = count.lock().unwrap_or_else(|e| e.into_inner());
                if c.read > c.done {
                    backend.stopping(true);
                }
                continue;
            }
            _ => Next::Broken,
        };
        count.lock().unwrap_or_else(|e| e.into_inner()).read += 1;
        if next.send(n).is_err() {
            return;
        }
    }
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
    let (tx, requests) = mpsc::channel();
    let count = Arc::new(Mutex::new(Count::default()));
    let (c, b) = (count.clone(), backend.clone());
    // ends when the input does, and with this process
    std::thread::spawn(move || read_requests(input, &c, b.as_ref(), &tx));
    // whatever was to stop it has: the next one runs
    let done = || {
        let mut c = count.lock().unwrap_or_else(|e| e.into_inner());
        c.done += 1;
        backend.stopping(false);
    };
    for next in requests {
        let mut job = match next {
            Next::Run(job) => job,
            Next::Clear => {
                let _ = backend.clear(0);
                done();
                continue;
            }
            Next::Broken => return 1,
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
        done();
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

/// The process's input: a request with its samples is written whole, and a stop between two.
type Input = Arc<Mutex<ChildStdin>>;

struct Live {
    child: Child,
    stdin: Input,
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
    /// the input of the process in `live`, which is held for as long as a request runs
    input: Mutex<Option<Input>>,
    /// the processes ended for not answering, for the tests and the log
    ended: Mutex<Vec<u32>>,
    /// set once a process has failed to answer: the next ones are told to use the processor (the graphics card may be what failed)
    processor_only: std::sync::atomic::AtomicBool,
}

/// How many times a request is tried: once, and once more on a new process.
const TRIES: usize = 2;

impl Worker {
    pub fn new(command: Arc<dyn Fn() -> Command + Send + Sync>, init: Init) -> Worker {
        Worker { command, init, deadline: Arc::new(default_deadline), start: Duration::from_secs(300), live: Mutex::new(None), input: Mutex::new(None), ended: Mutex::new(Vec::new()), processor_only: std::sync::atomic::AtomicBool::new(false) }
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
        if self.processor_only.load(std::sync::atomic::Ordering::Relaxed) {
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
            return Err(Error::Engine("the engine process did not take its start-up".into()));
        }
        let stdin = Arc::new(Mutex::new(stdin));
        let live = Live { child, stdin: stdin.clone(), answers };
        match live.answers.recv_timeout(self.start) {
            Ok(Answer::Ready) => {
                *self.input.lock().unwrap_or_else(|e| e.into_inner()) = Some(stdin);
                Ok(live)
            }
            Ok(Answer::Failed(why)) => {
                live.end();
                Err(Error::Engine(why))
            }
            _ => {
                let pid = live.end();
                self.ended.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
                Err(Error::Engine(format!("the engine process {pid} did not load its models")))
            }
        }
    }

    /// Said to the process now running, if one is, whether or not a request runs in it.
    fn tell(&self, ask: &Ask) {
        let input = self.input.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(i) = input {
            // a process that has ended hears nothing, and needs to hear nothing
            let _ = send(&mut *i.lock().unwrap_or_else(|e| e.into_inner()), ask);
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
                write_frame(&mut *stdin, &samples_to_bytes(pcm)).map_err(|_| ())?;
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
        if let Some(l) = self.live.lock().unwrap_or_else(|e| e.into_inner()).take() {
            *self.input.lock().unwrap_or_else(|e| e.into_inner()) = None;
            l.end();
        }
    }

    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        let mut last = Error::Engine("the engine did not answer".into());
        for attempt in 1..=TRIES {
            let mut slot = self.live.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                match self.spawn() {
                    Ok(l) => *slot = Some(l),
                    Err(e) => {
                        last = e;
                        continue;
                    }
                }
            }
            let live = slot.as_mut().expect("just set");
            match self.once(live, job) {
                Ok((events, result)) => {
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
                    self.processor_only.store(true, std::sync::atomic::Ordering::Relaxed);
                    eprintln!("dictation: engine process {pid} did not answer (try {attempt} of {TRIES}); ended it, the recording is kept");
                    last = Error::Engine(format!("the engine process {pid} did not answer"));
                }
            }
        }
        Err(last)
    }

    fn clear(&self, _: u32) -> Result<(), Error> {
        self.tell(&Ask::Clear);
        Ok(())
    }

    fn stopping(&self, on: bool) -> bool {
        // off by itself in the process, once the job it was for is done
        if on {
            self.tell(&Ask::Stop);
        }
        true
    }
}
