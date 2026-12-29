// The change-over in a person's real systemd session, for the machine test
// `network-locked` (tests/network/locked.nix): `the_app` is the app there,
// without its window, and is started again by the app's own code as
// `the_service`; `the_box` carries alice's computer `db`. The arguments of each
// come in ARGS, a line each. By themselves they do nothing.
#![cfg(target_os = "linux")]
#[path = "../../../core/network/tests/world/mod.rs"]
mod world;

const ARGS: &str = "COMMONTY_TRY_SESSION";

fn args() -> Option<Vec<String>> {
    Some(std::env::var(ARGS).ok()?.lines().map(str::to_string).collect())
}

fn run(f: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap().block_on(f)
}

#[test]
fn the_service() {
    let Some(a) = args() else { return };
    let ended = commonty_app_network::drive::carrying::started(&a);
    assert!(ended.is_ok(), "network-service: {ended:?}");
}

#[test]
fn the_notice() {
    let Some(a) = args() else { return };
    commonty_app_network::notice::started(&a).unwrap();
}

#[test]
fn the_signin() {
    let Some(a) = args() else { return };
    commonty_app_network::signin::started(&a).unwrap();
}

// in the place of the app's window: asks for one page of this computer's and
// for the Wi-Fi's by the way it was given, and writes down both answers and all
// it is told
#[test]
fn the_window() {
    use std::io::{Read, Write};
    let Some(a) = args() else { return };
    let mut out = std::fs::File::create(std::path::Path::new(&std::env::var("HOME").unwrap()).join("window")).unwrap();
    let mut word = String::new();
    std::io::stdin().read_line(&mut word).unwrap();
    use base64::Engine;
    let word = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", commonty_network::out::signin::USER, word.trim()));
    for page in ["127.0.0.1:8080", "portal.hotel:8080"] {
        let mut c = std::net::TcpStream::connect(("127.0.0.1", a[0].parse().unwrap())).unwrap();
        write!(c, "GET http://{page}/ HTTP/1.1\r\nHost: {page}\r\nProxy-Authorization: Basic {word}\r\n\r\n").unwrap();
        let mut said = String::new();
        c.read_to_string(&mut said).unwrap();
        writeln!(out, "{} {}", said.lines().next().unwrap_or(""), said.lines().last().unwrap_or("")).unwrap();
    }
    for l in std::io::stdin().lines() {
        writeln!(out, "told {}", l.unwrap()).unwrap();
    }
    writeln!(out, "over").unwrap();
}

// what the app has pkexec start, as the app's own main does
#[test]
fn the_helper() {
    let Some(a) = args() else { return };
    commonty_app_network::helper(&a).unwrap();
}

#[test]
fn the_box() {
    let Some(a) = args() else { return };
    run(there::a_box(a[0].as_ref()));
}

#[test]
fn the_app() {
    let Some(a) = args() else { return };
    run(there::app(a[0].as_ref(), a[1].as_ref()));
}

mod there {
    use crate::world::*;
    use commonty_app_network::drive::carrying::{self, Way};
    use commonty_app_network::drive::{Drive, Turn};
    use commonty_app_network::given::ABox;
    use commonty_app_network::Joins;
    use commonty_network::kept::{self, Keeper, Signers};
    use commonty_network::locked::service::Mine;
    use commonty_network::net_records::{self, Records};
    use commonty_network::rules::Kind as NetKind;
    use commonty_network::out;
    use commonty_network::userspace::Stack;
    use commonty_network::{follow_records, Either, NetTrust, Router};
    use commonty_transport::iroh::{Config, IrohTransport};
    use commonty_transport::{Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
    use std::io::{BufRead, Write};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    const TABLET: u8 = 25;
    const BOX_AT: &str = "127.0.0.1:7481";

    fn lines(at: &Path) -> Vec<Vec<u8>> {
        std::fs::read_to_string(at).unwrap().lines().map(|l| hex::decode(l).unwrap()).collect()
    }

    fn write(at: &Path, recs: &[Vec<u8>]) {
        let half = at.with_extension("half");
        std::fs::write(&half, recs.iter().map(|r| hex::encode(r) + "\n").collect::<String>()).unwrap();
        std::fs::rename(half, at).unwrap();
    }

    // the keys of World, whose records are the box's
    fn signers() -> Signers {
        Signers {
            owner: public(&key(200)),
            admins: vec![admin().public_key().to_openssh().unwrap()],
            names: public(&key(NAMES)),
            controller: public(&key(CONTROLLER)),
        }
    }

    async fn until(what: &str, mut f: impl FnMut() -> bool) {
        for _ in 0..600 {
            if tokio::task::block_in_place(&mut f) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        panic!("never: {what}");
    }

    /// Its records are made once, and are the same after a restart. What the
    /// app offers it takes from `offered`; the tablet is removed by `remove`
    pub async fn a_box(dir: &Path) {
        let (records, removed) = (dir.join("records"), dir.join("removed"));
        if !records.exists() {
            let mut w = tokio::task::spawn_blocking(World::new).await.unwrap();
            let mut all = w.all();
            // her laptop has updated
            all.push(net_key(w.alice.id(), &key(21), None, now()));
            w.alice.keep_only(&["laptop"]);
            write(&removed, &[kept::chain_record(&w.alice.chain)]);
            write(&records, &all);
        }
        let keeper = Arc::new(Keeper::new(signers(), Some(dir.join("kept.json"))));
        keeper.take(&lines(&records), now());
        let trust = NetTrust::new();
        let mut c = Config::new(key(BOX1).to_bytes(), trust.clone());
        c.alpns = vec![commonty_network::ALPN.to_vec(), net_records::ALPN.to_vec(), out::link::ALPN.to_vec()];
        c.bind = vec![BOX_AT.parse().unwrap()];
        let t = IrohTransport::bind(c).await.unwrap();
        let router = Router::new(t.clone());
        trust.set(&router);
        tokio::spawn(follow_records(keeper.clone(), router.clone()));
        let (says, r, t2) = (Records::new(keeper.clone()), router.clone(), t.clone());
        tokio::spawn(async move {
            while let Some(c) = t2.accept().await {
                if c.alpn() == net_records::ALPN {
                    tokio::spawn(says.clone().answer(c));
                } else if c.alpn() == out::link::ALPN {
                    // every site is this computer's port 8080
                    let ((from, rx), (tx, to)) = (mpsc::channel(out::link::QUEUE), mpsc::channel(out::link::QUEUE));
                    tokio::spawn(out::link::carry(c, to, from));
                    let site = Arc::new(|_| Some("127.0.0.1:8080".parse().unwrap()));
                    tokio::spawn(out::way::carry(out::DEVICE, rx, tx, Arc::default(), site, out::way::MOST));
                } else {
                    r.take(c);
                }
            }
        });
        let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let by = echo.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = echo.accept().await {
                tokio::spawn(async move {
                    let (mut a, mut b) = s.split();
                    let _ = tokio::io::copy(&mut a, &mut b).await;
                });
            }
        });
        until("its networks", || !router.networks().is_empty()).await;
        let net = router.networks().into_iter().find(|n| n.kind == NetKind::Member && n.label == "alice").unwrap().id;
        let _db = Stack::computer(router.clone(), router.attach(&net, "db.alice").unwrap(), 5432, by).unwrap();
        write(&dir.join("ready"), &[]);
        let (offered, remove) = (dir.join("offered"), dir.join("remove"));
        loop {
            // one from each person who signs in there
            for f in std::fs::read_dir(&offered).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_none()) {
                keeper.take(&lines(&f), now());
            }
            if remove.exists() {
                keeper.take(&lines(&removed), now());
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    // unlocked: a transport by the device's own key
    struct Open {
        transport: Arc<IrohTransport>,
        router: Arc<Router>,
        tasks: Vec<tokio::task::JoinHandle<()>>,
    }

    impl Open {
        async fn new(keeper: &Arc<Keeper>, joins: &Joins) -> Open {
            let boxes = Roster::new();
            boxes.set(nk(&key(BOX1)), Peer { kind: Kind::Box, name: "attic".into(), owner: String::new() });
            let trust = NetTrust::new();
            let mut c = Config::new(key(TABLET).to_bytes(), Arc::new(Either { first: boxes, net: trust.clone() }));
            c.alpns = vec![commonty_network::ALPN.to_vec()];
            c.bind = vec!["127.0.0.1:0".parse().unwrap()];
            let t = IrohTransport::bind(c).await.unwrap();
            let router = Router::new(t.clone());
            trust.set(&router);
            let tasks = vec![tokio::spawn(router.clone().serve()), tokio::spawn(follow_records(keeper.clone(), router.clone())), tokio::spawn(joins.keep(router.clone()))];
            Open { transport: t, router, tasks }
        }
    }

    /// One line in, one line out: what it is told, and how it then stands
    pub async fn app(dir: &Path, own: &Path) {
        carrying::allow("9.9.9");
        let keeper = Arc::new(Keeper::new(signers(), Some(own.join("network-records.json"))));
        keeper.take(&lines(&dir.join("records")), now());
        let (joins, drive) = (Joins::default(), Drive::default());
        joins.open(own);
        drive.open(own);
        // as the app does at its start, locked
        let began = tokio::task::block_in_place(|| drive.begin());
        eprintln!("began: {began:?}");
        let mine = Mine { account: public(&key(1)), device: public(&key(TABLET)) };
        let at = NodeAddr::parse(nk(&key(BOX1)), &format!("direct={BOX_AT}")).unwrap();
        let mut open: Option<Open> = None;
        let sits = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // one reader for good: the pipe is opened to write too, and never ends
        let mut ask = std::io::BufReader::new(std::fs::File::options().read(true).write(true).open(own.join("ask")).unwrap());
        loop {
            let mut told = String::new();
            tokio::task::block_in_place(|| ask.read_line(&mut told)).unwrap();
            let told = told.trim();
            let mut said = String::new();
            match told {
                "unlock" | "sync" => {
                    let first = open.is_none();
                    if first {
                        open = Some(Open::new(&keeper, &joins).await);
                    }
                    let o = open.as_ref().unwrap();
                    o.router.set_hints([(at.key, at.clone())].into_iter().collect());
                    let offer = || {
                        if let Some(r) = drive.record(&keeper, &mine) {
                            write(&dir.join("offered").join(own.parent().unwrap().file_name().unwrap()), &[r]);
                        }
                    };
                    let by = |m: &[u8]| ed25519_dalek::Signer::sign(&key(TABLET), m).to_bytes();
                    let named = |k: &NodeKey| ABox { name: "a box".into(), at: NodeAddr::new(*k) };
                    let way = Way {
                        signers: signers(),
                        boxes: vec![ABox { name: "attic".into(), at: at.clone() }],
                        at: &named,
                        relays: vec![],
                        pinned: vec![],
                        transport: o.transport.clone(),
                        rt: tokio::runtime::Handle::current(),
                    };
                    let others = vec![(public(&key(21)), "Laptop".to_string())];
                    let turn = Turn { mine, by: &by, keeper: &keeper, joins: &joins, others, lets_known: &|| true, unlocked: first, offer: &offer, still: &|| true, way };
                    std::thread::scope(|s| {
                        s.spawn(|| drive.turn(&turn));
                    });
                }
                "lock" => {
                    drive.lock();
                    if let Some(o) = open.take() {
                        o.tasks.iter().for_each(|t| t.abort());
                        joins.leave();
                        o.transport.close().await;
                    }
                }
                "forward" => {
                    let f = tokio::task::block_in_place(|| drive.forward(&joins, &keeper, &mine.device, "db.alice.internal", 5432));
                    said = f.map_or_else(|e| e, |f| f.local.to_string());
                }
                "out" | "in" => {
                    said = format!("{:?}", tokio::task::block_in_place(|| if told == "out" { drive.way_out(&at.key) } else { drive.way_out_ends() }));
                }
                "signin" | "signin late" => {
                    // late: the app was locked while it was being asked for
                    sits.store(told == "signin", std::sync::atomic::Ordering::SeqCst);
                    let sits = sits.clone();
                    let sits = move || sits.load(std::sync::atomic::Ordering::SeqCst);
                    said = format!("{:?}", tokio::task::block_in_place(|| drive.sign_in(&["192.168.1.0/24".into()], sits)));
                }
                "another sitting" => sits.store(false, std::sync::atomic::Ordering::SeqCst),
                "off" | "on" => {
                    said = format!("{:?}", tokio::task::block_in_place(|| drive.switch(told == "on")));
                }
                _ => {}
            }
            let up = tokio::task::block_in_place(|| drive.up());
            let v = serde_json::json!({ "told": told, "said": said, "up": up, "locked": open.is_none(), "shown": drive.shown(), "wayOut": tokio::task::block_in_place(|| drive.way_out_now()) });
            let half = own.join("said.half");
            std::fs::File::create(&half).unwrap().write_all(v.to_string().as_bytes()).unwrap();
            std::fs::rename(half, own.join("said")).unwrap();
            if told == "quit" {
                return;
            }
        }
    }
}
