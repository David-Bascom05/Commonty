//! A measurement, not a check: N boxes rebuild SETS pieces onto one box at the
//! same moment, over the Worker's own limits (support/relay_rules.mjs, needs
//! node), with MEMBERS frames of members' devices before each of theirs, from
//! AT seconds after midnight UTC. OLD=1: without the frames kept for records.
//!   N=12 SETS=144 MEMBERS=3 AT=3600 cargo test -p commonty-storage-net \
//!     --test relay_measure -- --ignored --nocapture
#[path = "support/relay_frames.rs"]
mod relay_frames;
use relay_frames::*;
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;
use commonty_storage_net::wire::Op;
use commonty_storage::repair::LocalArbiter;
use commonty_storage_net::wire::{leave, now, pause, skip, together};
use std::sync::atomic::AtomicBool;
use std::collections::HashMap;
#[test]
#[ignore = "a measurement: needs node and its settings"]
fn boxes_that_rebuild_onto_one_box() {
    let e = |n: &str| std::env::var(n).unwrap().parse::<usize>().unwrap();
    let (n, sets, members, at) = (e("N"), e("SETS"), e("MEMBERS") as u32, e("AT") as u64);
    // the first n boxes hold two pieces of each stripe, box n the third; box n+1 is empty
    let w = set(n + 2, sets as u32, workers_rules_with(0, Arc::default(), members), Arc::new(LocalArbiter::from_seed([42; 32])),
        &|x, j| { let two = [x % n, (x + 1 + x / n % (n - 1)) % n]; let g = x / n % 3; if j == g { n } else { two[(j + 3 - g) % 3 - 1] } }, Setting::default());
    let keys: Vec<[u8; 32]> = w.listed.boxes().iter().map(|b| b.key).collect();
    let l = w.listed.boxes(); skip(DAY - now() % DAY + at); w.listed.replace(l);
    // every box knows the others, and which is the empty one
    let room = |i: usize| {
        let b = &w.boxes[i]; b.repair.peers.forget(); b.repair.fleet(); b.repair.peers.forget();
        for (j, k) in keys.iter().enumerate().filter(|(j, _)| *j != i) { b.repair.peers.told.lock().unwrap().entry(*k).or_default().free = if j == n + 1 { 1 << 30 } else { 0 }; }
    };
    for i in 0..n { room(i); }
    w.boxes[n].up.store(false, Ordering::SeqCst);
    skip(60);
    let began = now();
    let (done, ended) = (AtomicBool::new(false), std::sync::atomic::AtomicU64::new(0));
    together(n);
    std::thread::scope(|s| for i in 0..n {
        let (w, room, done, ended) = (&w, &room, &done, &ended);
        s.spawn(move || {
            while !done.load(Ordering::SeqCst) && now() < began + 5 * DAY {
                let next = now() + ROUND;
                if i == 0 { w.listed.replace(w.listed.boxes()); }
                room(i);
                w.boxes[i].repair.round();
                if w.unlisted() == 0 && w.waiting() == 0 && !done.swap(true, Ordering::SeqCst) { ended.store(now(), Ordering::SeqCst); }
                pause(next.saturating_sub(now()).max(1));
            }
            leave();
        });
    });
    together(0);
    let log: Vec<(Frame, Way)> = w.log.lock().unwrap().iter().filter(|(f, _)| f.at >= began).cloned().collect();
    let start = log.iter().filter(|(f, _)| f.to == n + 1 && f.op == Op::Put).map(|(f, _)| f.at).min().unwrap_or(began);
    let most = (0..n).map(|b| log.iter().filter(|(f, _)| f.from == b && f.at / DAY == start / DAY).count()).max().unwrap();
    let (mut put, mut gap, mut sent) = (HashMap::new(), 0u64, 0);
    let mut minutes: HashMap<u64, usize> = HashMap::new();
    for (f, x) in log.iter().filter(|(f, _)| f.to == n + 1) {
        *minutes.entry(f.at / 60).or_default() += 1;
        let name: String = f.name.split('/').skip(3).collect::<Vec<_>>().join("/");
        let id = name.split('/').last().unwrap_or("").split('.').next().unwrap_or("").to_string();
        if *x != Way::Through { continue; }
        if f.op == Op::Put && f.name.contains("/pieces/") { sent += 1; put.entry(id).or_insert(f.at); }
        else if f.op == Op::Put && f.name.contains("/stripes/") { if let Some(a) = put.remove(&id) { gap = gap.max(f.at - a); } }
    }
    let (mut bx, mut se) = (0, 0);
    let mut first = None;
    for (f, x) in log.iter() { if let Way::Refused { spent, .. } = x { first.get_or_insert(f.at.saturating_sub(start)); if *spent == "box" { bx += 1 } else { se += 1 } } }
    println!("RES n {n} sets {sets} members {members} at {}h: ended {:.2} h after the first piece, a box's most frames a day {most}, pieces sent {sent}, refused box {bx} sender {se}, first {first:?}, piece to record at most {gap} s, busiest minute {}, left {} waiting {}",
        at / 3600, ended.load(Ordering::SeqCst).saturating_sub(start) as f64 / 3600.0, minutes.values().max().unwrap_or(&0), w.unlisted(), w.waiting());
}

pub fn workers_rules(ahead: u64, quiet: Arc<std::sync::atomic::AtomicU64>) -> Policy {
    workers_rules_with(ahead, quiet, 0)
}


pub fn workers_rules_with(ahead: u64, quiet: Arc<std::sync::atomic::AtomicU64>, members: u32) -> Policy {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/relay_rules.mjs");
    let mut child = std::process::Command::new("node").arg(script)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().expect("node runs the Worker's own limits");
    let io = Mutex::new((child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap())));
    Arc::new(move |f| {
        let mut io = io.lock().unwrap();
        let until = quiet.load(Ordering::SeqCst);
        writeln!(io.0, "{}", serde_json::json!({ "t": f.at + ahead, "from": format!("{:064x}", f.from), "box": format!("{:064x}", f.to), "urgent": false, "op": f.op as u8, "name": f.name, "quiet": until, "members": members })).unwrap();
        let mut line = String::new();
        io.1.read_line(&mut line).unwrap();
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        if v["status"] == 200 {
            return Way::Through;
        }
        let spent = match v["spent"].as_str() { Some("box") => "box", Some("sender") => "sender", _ => "" };
        Way::Refused { wait: v["wait"].as_u64().unwrap(), spent, quiet: (until > f.at + ahead).then_some(until) }
    })
}
