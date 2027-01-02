// Connections to a box opened behind a request, for a device: away from home
// its other routes swallow every packet, and a person's read waited 23 s for
// them before the relay was asked (2027-01-01). A request goes out on a route
// whose connection is open, else through the relay; once a connection is
// open the next request leaves the relay.

use crate::link::Link;
use crate::noise;
use crate::remote::Route;
use crate::wire::Key;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

// what a request waits for a first connection before the relay: a box in
// the same house answers well within it
pub const GRACE: Duration = Duration::from_millis(400);
// a failure quicker than this costs a person nothing: tried again each time
const SLOW: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    // open Noise connections, per direct route
    open: HashMap<usize, noise::Client>,
    under_way: HashMap<usize, Instant>,
    // how the last try of a route ended: its error, if it took long, when
    failed: HashMap<usize, (io::ErrorKind, String, bool, Instant)>,
}

#[derive(Default)]
pub struct Dials {
    state: Mutex<State>,
    ended: Condvar,
}

impl Dials {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn take(&self, at: usize) -> Option<noise::Client> {
        self.state().open.remove(&at)
    }

    pub fn keep(&self, at: usize, c: noise::Client) {
        self.state().open.insert(at, c);
    }

    pub fn ready(&self, at: usize, route: &Route, link: Option<&Arc<Link>>) -> bool {
        match route {
            Route::Direct(_) => self.state().open.contains_key(&at),
            Route::Net(to) => link.is_some_and(|l| l.path(&to.key).is_some()),
            Route::Relay(_) => false,
        }
    }

    /// Open a connection on `at` behind the caller, one try at a time
    pub fn start(self: &Arc<Self>, at: usize, route: &Route, key: Key, link: Option<Arc<Link>>) {
        {
            let mut s = self.state();
            if s.under_way.contains_key(&at) {
                return;
            }
            s.under_way.insert(at, Instant::now());
        }
        let (me, route) = (self.clone(), route.clone());
        let run = move || {
            let began = Instant::now();
            let done = match &route {
                Route::Direct(url) => noise::Client::connect(url, &key).map(Some),
                Route::Net(to) => match &link {
                    Some(l) => l.open(to).map(|()| None),
                    None => Err(io::Error::new(io::ErrorKind::NotConnected, "no transport")),
                },
                Route::Relay(_) => Err(io::Error::other("a relay is not dialled")),
            };
            let mut s = me.state();
            s.under_way.remove(&at);
            match done {
                Ok(c) => {
                    s.failed.remove(&at);
                    if let Some(c) = c {
                        s.open.insert(at, c);
                    }
                }
                Err(e) => {
                    s.failed.insert(at, (e.kind(), e.to_string(), began.elapsed() > SLOW, Instant::now()));
                }
            }
            drop(s);
            me.ended.notify_all();
        };
        if std::thread::Builder::new().name("dial".into()).spawn(run).is_err() {
            self.state().under_way.remove(&at);
        }
    }

    /// Waited until `any` holds, no try is under way, or `most` is over
    pub fn wait(&self, most: Duration, any: impl Fn() -> bool) {
        let until = Instant::now() + most;
        while !any() {
            let s = self.state();
            let left = until.saturating_duration_since(Instant::now());
            if s.under_way.is_empty() || left.is_zero() {
                return;
            }
            // a connection of the link's tells nobody here: looked at often
            drop(self.ended.wait_timeout(s, left.min(Duration::from_millis(50))));
        }
    }

    /// Why `at` has no connection
    pub fn error(&self, at: usize) -> io::Error {
        match self.state().failed.get(&at) {
            Some((kind, why, _, _)) => io::Error::new(*kind, why.clone()),
            None => io::Error::new(io::ErrorKind::TimedOut, "no connection"),
        }
    }

    /// A try of `at` that failed since `began`, or took long and failed less
    /// than `within` ago: the next one would only cost the person the same again
    pub fn in_vain(&self, at: usize, began: Instant, within: Duration) -> bool {
        self.state().failed.get(&at).is_some_and(|(_, _, slow, when)| *when >= began || (*slow && when.elapsed() < within))
    }

    #[cfg(test)]
    pub fn going(&self, at: usize) -> bool {
        self.state().under_way.contains_key(&at)
    }

    pub fn forget(&self) {
        self.state().failed.clear();
    }
}
