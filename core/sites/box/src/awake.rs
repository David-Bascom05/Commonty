//! When a site's server runs (docs/design/sites.md, A site with a server): it
//! is started by the first request for it, stopped when nobody has asked for a
//! while, and stopped when its deployment is shown no more. What starts it is
//! the box's ([`Machine`]); nothing here knows of VMs.

use crate::forward::{Connecting, Servers, Stream};
use commonty_sites::pass::Passed;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::watch;

pub type Doing<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What runs the server of a deployment, by its id. No two calls to start and
/// stop one are ever under way together.
pub trait Machine: Send + Sync + 'static {
    /// Ends once the server takes connections, or with why it does not.
    fn start(&self, deployment: &str) -> Doing<io::Result<()>>;
    fn connect(&self, deployment: &str) -> Connecting;
    /// Ends once nothing of it runs. Also after a start that failed.
    fn stop(&self, deployment: &str) -> Doing<()>;
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Servers on this box at once.
    pub most: usize,
    /// One site's of those, its previews' with them: they take no other
    /// site's room.
    pub each: usize,
    /// How long nobody has to have asked before it is stopped.
    pub quiet: Duration,
    /// How long after one failed or broke it is not started again: visitors
    /// who keep asking start nothing.
    pub again: Duration,
    /// How long one that is shown no more may finish its answers.
    pub finish: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { most: 16, each: 4, quiet: Duration::from_secs(600), again: Duration::from_secs(10), finish: Duration::from_secs(60) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Starting,
    Up,
    Stopping,
}

struct One {
    label: String,
    state: State,
    /// Those who wait for it see it change, and see it go.
    told: watch::Sender<State>,
    /// Connections open to it, and when the last one ended.
    open: usize,
    used: Instant,
    /// Since when it is shown no more.
    over: Option<Instant>,
}

#[derive(Default)]
struct All {
    servers: HashMap<String, One>,
    failed: HashMap<String, Instant>,
}

/// The servers of this box's sites. Its clone is the same servers.
#[derive(Clone)]
pub struct Awake {
    machine: Arc<dyn Machine>,
    limits: Limits,
    all: Arc<Mutex<All>>,
}

fn why(kind: io::ErrorKind, words: &str) -> io::Error {
    io::Error::new(kind, words)
}

impl Awake {
    pub fn new(machine: Arc<dyn Machine>, limits: Limits) -> Awake {
        Awake { machine, limits, all: Arc::default() }
    }

    fn all(&self) -> MutexGuard<'_, All> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The deployments whose server is up, starting or stopping.
    pub fn running(&self) -> HashSet<String> {
        self.all().servers.keys().cloned().collect()
    }

    fn stop(&self, all: &mut All, id: &str) {
        let Some(one) = all.servers.get_mut(id).filter(|o| o.state != State::Stopping) else { return };
        one.state = State::Stopping;
        one.told.send_replace(State::Stopping);
        let (me, id) = (self.clone(), id.to_string());
        tokio::spawn(async move {
            me.machine.stop(&id).await;
            // its place is free only now that nothing of it runs
            me.all().servers.remove(&id);
        });
    }

    /// Room for one more of `label`'s: of those nobody is using, the one asked
    /// for longest ago goes, the site's own when the site has its share. One
    /// that is going already makes the room: a visitor who asks again until it
    /// is gone stops no other.
    fn room(&self, all: &mut All, label: &str) -> bool {
        let count = |of: &dyn Fn(&One) -> bool| all.servers.values().filter(|o| of(o)).count();
        let own = count(&|o| o.label == label) >= self.limits.each;
        if !own && all.servers.len() < self.limits.most {
            return true;
        }
        let stays = |o: &One| o.state != State::Stopping;
        if if own { count(&|o| o.label == label && stays(o)) < self.limits.each } else { count(&stays) < self.limits.most } {
            return false;
        }
        let idle = |o: &One| o.state == State::Up && o.open == 0 && (!own || o.label == label);
        let last = all.servers.iter().filter(|(_, o)| idle(o)).min_by_key(|(_, o)| o.used).map(|(id, _)| id.clone());
        if let Some(id) = last {
            self.stop(all, &id);
        }
        false
    }

    /// The server's own word that it is up, starting it if nobody has.
    fn wake(&self, to: &Passed) -> io::Result<watch::Receiver<State>> {
        let all = &mut *self.all();
        match all.servers.get(&to.deployment) {
            Some(one) if one.state == State::Stopping => return Err(why(io::ErrorKind::WouldBlock, "it is being stopped")),
            Some(one) => return Ok(one.told.subscribe()),
            None => {}
        }
        all.failed.retain(|_, at| at.elapsed() < self.limits.again);
        if all.failed.contains_key(&to.deployment) {
            return Err(why(io::ErrorKind::ConnectionRefused, "it did not start a moment ago"));
        }
        if !self.room(all, &to.label) {
            return Err(why(io::ErrorKind::WouldBlock, "no room for one more server"));
        }
        let (told, hears) = watch::channel(State::Starting);
        all.servers.insert(to.deployment.clone(), One { label: to.label.clone(), state: State::Starting, told, open: 0, used: Instant::now(), over: None });
        // its own task: the visitor who woke it may leave
        let (me, id) = (self.clone(), to.deployment.clone());
        tokio::spawn(async move {
            let started = me.machine.start(&id).await;
            let all = &mut *me.all();
            match started {
                Ok(()) => {
                    if let Some(one) = all.servers.get_mut(&id) {
                        (one.state, one.used) = (State::Up, Instant::now());
                        one.told.send_replace(State::Up);
                    }
                }
                Err(e) => {
                    eprintln!("commonty-site-box: the server of a deployment did not start: {e}");
                    all.failed.insert(id.clone(), Instant::now());
                    me.stop(all, &id);
                }
            }
        });
        Ok(hears)
    }

    async fn open(self, to: Passed) -> io::Result<Box<dyn Stream>> {
        let used = loop {
            let mut hears = match self.wake(&to) {
                Ok(h) => h,
                // it is on its way out, or all are in use: the visitor's own
                // time limit ends the wait
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
                Err(e) => return Err(e),
            };
            let up = hears.wait_for(|s| *s != State::Starting).await.is_ok_and(|s| *s == State::Up);
            if !up {
                return Err(why(io::ErrorKind::ConnectionAborted, "it did not start"));
            }
            // stopped just now for being quiet: started again
            if let Some(one) = self.all().servers.get_mut(&to.deployment).filter(|o| o.state == State::Up) {
                one.open += 1;
                break Used { all: self.all.clone(), id: to.deployment.clone() };
            }
        };
        match self.machine.connect(&to.deployment).await {
            Ok(stream) => Ok(Box::new(Held { stream, _used: used })),
            Err(e) => {
                // it ended by itself: the next visitor after a moment starts it
                drop(used);
                let all = &mut *self.all();
                all.failed.insert(to.deployment.clone(), Instant::now());
                self.stop(all, &to.deployment);
                Err(e)
            }
        }
    }

    /// Stops what nobody has asked for lately, and what is not among `shown`,
    /// the deployments this box still shows. To be called every few seconds.
    pub fn look(&self, shown: &HashSet<String>) {
        let all = &mut *self.all();
        let now = Instant::now();
        let mut done = vec![];
        for (id, one) in all.servers.iter_mut().filter(|(_, o)| o.state == State::Up) {
            one.over = if shown.contains(id) { None } else { one.over.or(Some(now)) };
            let late = one.over.is_some_and(|at| one.open == 0 || at.elapsed() >= self.limits.finish);
            if late || (one.open == 0 && one.used.elapsed() >= self.limits.quiet) {
                done.push(id.clone());
            }
        }
        for id in done {
            self.stop(all, &id);
        }
    }
}

impl Servers for Awake {
    fn connect(&self, to: &Passed) -> Connecting {
        Box::pin(self.clone().open(to.clone()))
    }
}

/// A connection counted as open for as long as it is held.
struct Used {
    all: Arc<Mutex<All>>,
    id: String,
}

impl Drop for Used {
    fn drop(&mut self) {
        if let Some(one) = self.all.lock().unwrap_or_else(PoisonError::into_inner).servers.get_mut(&self.id) {
            one.open = one.open.saturating_sub(1);
            one.used = Instant::now();
        }
    }
}

struct Held {
    stream: Box<dyn Stream>,
    _used: Used,
}

impl AsyncRead for Held {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Held {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut *self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.stream).poll_shutdown(cx)
    }
}
