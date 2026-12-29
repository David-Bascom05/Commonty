//! When a site's server is started and stopped, with a made-up machine.

use commonty_sites::pass::Passed;
use commonty_sites_box::awake::{Awake, Doing, Limits, Machine};
use commonty_sites_box::forward::{Connecting, Servers, Stream};
use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What was done, in order, and which servers do not start or answer.
#[derive(Default)]
struct Made {
    did: Mutex<Vec<String>>,
    broken: Mutex<HashSet<String>>,
    /// The other ends, kept so that a connection stays open.
    ends: Mutex<Vec<tokio::io::DuplexStream>>,
    /// How much longer one takes to be gone.
    slow: Mutex<Duration>,
}

struct Box_(Arc<Made>);
impl Machine for Box_ {
    fn start(&self, id: &str) -> Doing<io::Result<()>> {
        let (made, id) = (self.0.clone(), id.to_string());
        Box::pin(async move {
            made.did.lock().unwrap().push(format!("start {id}"));
            tokio::time::sleep(Duration::from_millis(20)).await;
            if made.broken.lock().unwrap().contains(&id) { Err(io::ErrorKind::Other.into()) } else { Ok(()) }
        })
    }
    fn connect(&self, id: &str) -> Connecting {
        let (made, id) = (self.0.clone(), id.to_string());
        Box::pin(async move {
            if made.broken.lock().unwrap().contains(&id) {
                return Err(io::ErrorKind::ConnectionRefused.into());
            }
            let (ours, theirs) = tokio::io::duplex(64);
            made.ends.lock().unwrap().push(theirs);
            Ok(Box::new(ours) as Box<dyn Stream>)
        })
    }
    fn stop(&self, id: &str) -> Doing<()> {
        let (made, id) = (self.0.clone(), id.to_string());
        Box::pin(async move {
            let slow = *made.slow.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(10) + slow).await;
            made.did.lock().unwrap().push(format!("stop {id}"));
        })
    }
}

fn to(label: &str, id: &str) -> Passed {
    Passed { label: label.into(), deployment: id.into(), preview: false, headers: vec![] }
}

fn limits() -> Limits {
    Limits { most: 3, each: 2, quiet: Duration::from_secs(60), again: Duration::from_millis(300), finish: Duration::from_millis(100) }
}

fn world(limits: Limits) -> (Arc<Made>, Awake) {
    let made = Arc::new(Made::default());
    (made.clone(), Awake::new(Arc::new(Box_(made)), limits))
}

fn ids(all: &[&str]) -> HashSet<String> {
    all.iter().map(|s| s.to_string()).collect()
}

impl Made {
    fn did(&self) -> Vec<String> {
        self.did.lock().unwrap().clone()
    }
    async fn until(&self, what: &str) {
        for _ in 0..500 {
            if self.did().iter().any(|d| d == what) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never: {what}; {:?}", self.did());
    }
}

#[tokio::test]
async fn many_visitors_start_a_server_once_and_a_quiet_one_is_stopped() {
    let (made, awake) = world(Limits { quiet: Duration::from_millis(50), ..limits() });
    let (a, b) = (to("shop--ann", "one"), to("shop--ann", "one"));
    let (a, b) = tokio::join!(awake.connect(&a), awake.connect(&b));
    let open = (a.unwrap(), b.unwrap());
    assert_eq!(made.did(), ["start one"]);
    // somebody still reads: it stays, however long ago they asked
    tokio::time::sleep(Duration::from_millis(80)).await;
    awake.look(&ids(&["one"]));
    drop(open);
    awake.look(&ids(&["one"]));
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(made.did(), ["start one"]);
    tokio::time::sleep(Duration::from_millis(50)).await;
    awake.look(&ids(&["one"]));
    made.until("stop one").await;
    // and the next visitor wakes it again
    awake.connect(&to("shop--ann", "one")).await.unwrap();
    assert_eq!(made.did(), ["start one", "stop one", "start one"]);
}

#[tokio::test]
async fn a_visitor_who_leaves_does_not_stop_the_start() {
    let (made, awake) = world(limits());
    let gone = tokio::time::timeout(Duration::from_millis(2), awake.connect(&to("shop--ann", "one"))).await;
    assert!(gone.is_err());
    awake.connect(&to("shop--ann", "one")).await.unwrap();
    assert_eq!(made.did(), ["start one"]);
}

#[tokio::test]
async fn a_server_that_does_not_start_is_not_started_by_each_visitor() {
    let (made, awake) = world(limits());
    made.broken.lock().unwrap().insert("one".into());
    for _ in 0..5 {
        assert!(awake.connect(&to("shop--ann", "one")).await.is_err());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(made.did(), ["start one", "stop one"]);
    // mended: it starts once the wait is over
    made.broken.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(300)).await;
    awake.connect(&to("shop--ann", "one")).await.unwrap();
    // one that broke while up is cleared away and started again
    made.broken.lock().unwrap().insert("one".into());
    assert!(awake.connect(&to("shop--ann", "one")).await.is_err());
    made.broken.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(400)).await;
    awake.connect(&to("shop--ann", "one")).await.unwrap();
    assert_eq!(made.did(), ["start one", "stop one", "start one", "stop one", "start one"]);
}

#[tokio::test]
async fn a_site_takes_no_other_sites_room() {
    let (made, awake) = world(limits());
    let one = awake.connect(&to("shop--ann", "one")).await.unwrap();
    drop(awake.connect(&to("shop--ann", "two")).await.unwrap());
    // its third waits for its own that nobody uses, not for another's place
    let _three = awake.connect(&to("shop--ann", "three")).await.unwrap();
    assert_eq!(made.did(), ["start one", "start two", "stop two", "start three"]);
    let _blog = awake.connect(&to("blog--bob", "blog")).await.unwrap();
    // all in use: a visitor waits, and is served when one is free
    let (late, full) = (awake.clone(), to("news--eve", "news"));
    let waits = tokio::spawn(async move { late.connect(&full).await.is_ok() });
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(!waits.is_finished());
    drop(one);
    assert!(waits.await.unwrap());
    assert_eq!(awake.running(), ids(&["three", "blog", "news"]));
}

#[tokio::test]
async fn one_new_visitor_ends_one_server_however_long_it_takes_to_go() {
    let (made, awake) = world(limits());
    *made.slow.lock().unwrap() = Duration::from_millis(400);
    for (label, id) in [("a--ann", "one"), ("b--ann", "two"), ("c--ann", "three")] {
        drop(awake.connect(&to(label, id)).await.unwrap());
    }
    awake.connect(&to("d--ann", "four")).await.unwrap();
    assert_eq!(made.did()[3..], ["stop one", "start four"]);
    // nor of the site's own, when it has its share
    drop(awake.connect(&to("d--ann", "five")).await.unwrap());
    awake.connect(&to("d--ann", "six")).await.unwrap();
    assert_eq!(made.did()[5..], ["stop two", "start five", "stop four", "start six"]);
    assert_eq!(awake.running(), ids(&["three", "five", "six"]));
}

#[tokio::test]
async fn a_deployment_shown_no_more_finishes_its_answers_and_ends() {
    let (made, awake) = world(limits());
    let old = awake.connect(&to("shop--ann", "old")).await.unwrap();
    awake.connect(&to("shop--ann", "new")).await.unwrap();
    awake.look(&ids(&["new"]));
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(made.did(), ["start old", "start new"]);
    // one that never ends its answer does not keep it
    tokio::time::sleep(Duration::from_millis(100)).await;
    awake.look(&ids(&["new"]));
    made.until("stop old").await;
    drop(old);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(awake.running(), ids(&["new"]));
}
