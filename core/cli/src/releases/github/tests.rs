use super::*;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// How the fake answers the next uploads before it takes one
#[derive(Clone, Copy, Debug)]
enum No {
    /// 403, secondary rate limit, Retry-After in seconds
    RetryAfter(u64),
    /// 429, primary limit used up until a second from now
    Reset,
    /// 403, secondary rate limit, no time named
    Bare,
    /// 502
    Down,
}

struct Asset {
    id: u64,
    name: String,
    data: Vec<u8>,
    state: &'static str,
}

struct Release {
    id: u64,
    tag: String,
    draft: bool,
    latest: bool,
    target: String,
    assets: Vec<Asset>,
    immutable: bool,
}

#[derive(Default)]
struct State {
    releases: Vec<Release>,
    ids: u64,
    refuse: VecDeque<No>,
    /// what changed and when, in order
    log: Vec<(Instant, String)>,
}

impl State {
    fn id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    fn release(&mut self, id: u64) -> &mut Release {
        self.releases
            .iter_mut()
            .find(|r| r.id == id)
            .expect("a release")
    }

    fn events(&self) -> Vec<String> {
        self.log.iter().map(|(_, e)| e.clone()).collect()
    }
}

struct Fake {
    base: String,
    state: Arc<Mutex<State>>,
}

impl Fake {
    fn start() -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let (shared, at) = (state.clone(), base.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (state, base) = (shared.clone(), at.clone());
                std::thread::spawn(move || serve(stream.unwrap(), &state, &base));
            }
        });
        Fake { base, state }
    }

    fn client(&self) -> Client {
        Client::new(
            &self.base,
            "secret",
            Pace {
                workers: 3,
                gap: Duration::from_millis(1),
                limited: Duration::from_millis(20),
                failed: Duration::from_millis(10),
                longest: Duration::from_millis(200),
                tries: 6,
            },
        )
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

fn asset_json(a: &Asset) -> Value {
    json!({
        "id": a.id, "name": a.name, "size": a.data.len(), "state": a.state,
        "digest": format!("sha256:{}", hex::encode(Sha256::digest(&a.data))),
    })
}

fn release_json(r: &Release, base: &str) -> Value {
    json!({
        "id": r.id, "tag_name": r.tag, "draft": r.draft, "immutable": r.immutable,
        "upload_url": format!("{base}/upload/{}/assets{{?name,label}}", r.id),
    })
}

fn serve(stream: TcpStream, state: &Mutex<State>, base: &str) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut parts = line.split_whitespace();
    let (method, target) = (
        parts.next().unwrap().to_string(),
        parts.next().unwrap().to_string(),
    );
    let mut length = 0;
    let mut auth = String::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').unwrap();
        match name.to_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap(),
            "authorization" => auth = value.trim().to_string(),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let (status, headers, reply) = if auth != "Bearer secret" {
        (401, vec![], json!({ "message": "Bad credentials" }))
    } else {
        answer(&mut state.lock().unwrap(), base, &method, &target, body)
    };
    let reply = if status == 204 {
        String::new()
    } else {
        reply.to_string()
    };
    let mut out = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        reply.len()
    );
    for (k, v) in headers {
        out += &format!("{k}: {v}\r\n");
    }
    out += "\r\n";
    out += &reply;
    let mut stream = stream;
    let _ = stream.write_all(out.as_bytes());
}

fn answer(
    state: &mut State,
    base: &str,
    method: &str,
    target: &str,
    body: Vec<u8>,
) -> (u32, Vec<(String, String)>, Value) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let page = query.contains("page=1");
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let sent = || serde_json::from_slice::<Value>(&body).unwrap();
    let now = Instant::now();
    match (method, parts.as_slice()) {
        ("GET", ["repos", _, _, "releases"]) => {
            let list = if page {
                state
                    .releases
                    .iter()
                    .map(|r| release_json(r, base))
                    .collect()
            } else {
                vec![]
            };
            (200, vec![], Value::Array(list))
        }
        ("POST", ["repos", _, _, "releases"]) => {
            let v = sent();
            let id = state.id();
            let latest = v["make_latest"] != "false" && v["draft"] != true;
            if latest {
                state.releases.iter_mut().for_each(|r| r.latest = false);
            }
            state.releases.push(Release {
                id,
                tag: v["tag_name"].as_str().unwrap().into(),
                draft: v["draft"] == true,
                latest,
                target: v["target_commitish"].as_str().unwrap_or("main").into(),
                assets: vec![],
                immutable: false,
            });
            state
                .log
                .push((now, format!("create {}", v["tag_name"].as_str().unwrap())));
            (
                201,
                vec![],
                release_json(state.releases.last().unwrap(), base),
            )
        }
        ("PATCH", ["repos", _, _, "releases", id]) => {
            let v = sent();
            if v["make_latest"] == "true" {
                state.releases.iter_mut().for_each(|r| r.latest = false);
            }
            let r = state.release(id.parse().unwrap());
            if v["draft"] == false {
                r.draft = false;
            }
            r.latest |= v["make_latest"] == "true";
            if let Some(t) = v["target_commitish"].as_str() {
                r.target = t.into();
            }
            let event = format!("publish {}", r.tag);
            let reply = release_json(r, base);
            state.log.push((now, event));
            (200, vec![], reply)
        }
        ("GET", ["repos", _, _, "releases", id, "assets"]) => {
            let r = state.release(id.parse().unwrap());
            let list = if page {
                r.assets.iter().map(asset_json).collect()
            } else {
                vec![]
            };
            (200, vec![], Value::Array(list))
        }
        ("DELETE", ["repos", _, _, "releases", "assets", id]) => {
            let id: u64 = id.parse().unwrap();
            for r in &mut state.releases {
                if let Some(at) = r.assets.iter().position(|a| a.id == id) {
                    let gone = r.assets.remove(at);
                    state.log.push((now, format!("delete {}", gone.name)));
                    return (204, vec![], Value::Null);
                }
            }
            (404, vec![], json!({ "message": "Not Found" }))
        }
        ("PATCH", ["repos", _, _, "releases", "assets", id]) => {
            let id: u64 = id.parse().unwrap();
            let name = sent()["name"].as_str().unwrap().to_string();
            for r in &mut state.releases {
                if let Some(a) = r.assets.iter_mut().find(|a| a.id == id) {
                    state.log.push((now, format!("rename {} {name}", a.name)));
                    a.name = name;
                    return (200, vec![], asset_json(a));
                }
            }
            (404, vec![], json!({ "message": "Not Found" }))
        }
        ("POST", ["upload", id, "assets"]) => {
            let name = query.strip_prefix("name=").unwrap().to_string();
            if let Some(no) = state.refuse.pop_front() {
                state.log.push((now, format!("refuse {name} {no:?}")));
                let limit = json!({ "message": "You have exceeded a secondary rate limit. Please wait a few minutes before you try again." });
                let reset = (now_secs() + 1).to_string();
                return match no {
                    No::RetryAfter(s) => (403, vec![("Retry-After".into(), s.to_string())], limit),
                    No::Reset => (
                        429,
                        vec![
                            ("x-ratelimit-remaining".into(), "0".into()),
                            ("x-ratelimit-reset".into(), reset),
                        ],
                        json!({ "message": "API rate limit exceeded" }),
                    ),
                    No::Bare => (403, vec![], limit),
                    No::Down => (502, vec![], json!({ "message": "Server Error" })),
                };
            }
            let asset_id = state.id();
            let r = state.release(id.parse().unwrap());
            if r.assets.iter().any(|a| a.name == name) {
                return (
                    422,
                    vec![],
                    json!({ "message": "Validation Failed", "errors": [{ "code": "already_exists" }] }),
                );
            }
            r.assets.push(Asset {
                id: asset_id,
                name: name.clone(),
                data: body,
                state: "uploaded",
            });
            let reply = asset_json(r.assets.last().unwrap());
            state.log.push((now, format!("upload {name}")));
            (201, vec![], reply)
        }
        _ => (
            404,
            vec![],
            json!({ "message": format!("no route {method} {path}") }),
        ),
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn files(dir: &Path, n: usize) -> Vec<PathBuf> {
    (0..n)
        .map(|i| {
            let path = dir.join(format!("sha256-{i}.nar.zst"));
            std::fs::write(&path, vec![b'a' + i as u8; 10 + i]).unwrap();
            path
        })
        .collect()
}

fn names(r: &Release) -> Vec<String> {
    let mut names: Vec<String> = r.assets.iter().map(|a| a.name.clone()).collect();
    names.sort();
    names
}

#[test]
fn rate_limits_are_waited_out_and_the_release_published_whole() {
    let fake = Fake::start();
    let dir = tempfile::tempdir().unwrap();
    let files = files(dir.path(), 8);
    fake.state().refuse = [No::RetryAfter(1), No::Reset, No::Bare, No::Down, No::Bare].into();
    let started = Instant::now();
    fake.client()
        .publish(
            "o/r",
            "v0.7",
            "abc",
            "Release 0.7",
            "Built from abc",
            &files,
        )
        .unwrap();
    // Retry-After 1 and a reset a second away were both honoured
    assert!(started.elapsed() >= Duration::from_secs(1));

    let state = fake.state();
    let r = &state.releases[0];
    assert!(!r.draft && r.latest);
    assert_eq!(r.target, "abc");
    assert_eq!(names(r).len(), 8);
    for f in &files {
        let a = r
            .assets
            .iter()
            .find(|a| a.name == f.file_name().unwrap().to_str().unwrap())
            .unwrap();
        assert_eq!(a.data, std::fs::read(f).unwrap());
    }
    // the file refused with Retry-After went again only once it ran out
    let (held, event) = state
        .log
        .iter()
        .find(|(_, e)| e.contains("RetryAfter"))
        .unwrap();
    let name = event.split(' ').nth(1).unwrap();
    let again = state
        .log
        .iter()
        .find(|(t, e)| t > held && e.split(' ').nth(1) == Some(name))
        .unwrap();
    assert!(
        again.0.duration_since(*held) >= Duration::from_millis(950),
        "{:?}",
        state.events()
    );
    let events = state.events();
    let last_upload = events
        .iter()
        .rposition(|e| e.starts_with("upload"))
        .unwrap();
    let publish = events.iter().position(|e| e == "publish v0.7").unwrap();
    assert!(publish > last_upload, "{events:?}");
}

#[test]
fn a_second_run_uploads_only_what_is_missing_or_wrong() {
    let fake = Fake::start();
    let dir = tempfile::tempdir().unwrap();
    let files = files(dir.path(), 4);
    let read = |i: usize| std::fs::read(&files[i]).unwrap();
    {
        let mut state = fake.state();
        let assets = vec![
            Asset {
                id: 101,
                name: "sha256-0.nar.zst".into(),
                data: read(0),
                state: "uploaded",
            },
            // the right size, other content: a different build
            Asset {
                id: 102,
                name: "sha256-1.nar.zst".into(),
                data: vec![b'z'; 11],
                state: "uploaded",
            },
            // an upload cut off
            Asset {
                id: 103,
                name: "sha256-2.nar.zst".into(),
                data: read(2),
                state: "starter",
            },
            Asset {
                id: 104,
                name: "sha256-9.nar.zst".into(),
                data: vec![1],
                state: "uploaded",
            },
        ];
        state.releases.push(Release {
            id: 1,
            tag: "v0.7".into(),
            draft: true,
            latest: false,
            target: "old".into(),
            assets,
            immutable: false,
        });
        state.ids = 200;
    }
    fake.client()
        .publish("o/r", "v0.7", "abc", "t", "n", &files)
        .unwrap();

    let state = fake.state();
    let events = state.events();
    assert!(
        !events.iter().any(|e| e == "upload sha256-0.nar.zst"),
        "{events:?}"
    );
    for kept in ["sha256-1", "sha256-2"] {
        assert!(
            events.contains(&format!("delete {kept}.nar.zst")),
            "{events:?}"
        );
        assert!(
            events.contains(&format!("upload {kept}.nar.zst")),
            "{events:?}"
        );
    }
    assert!(
        events.contains(&"upload sha256-3.nar.zst".to_string()),
        "{events:?}"
    );
    let r = &state.releases[0];
    assert_eq!(
        names(r),
        [
            "sha256-0.nar.zst",
            "sha256-1.nar.zst",
            "sha256-2.nar.zst",
            "sha256-3.nar.zst"
        ]
    );
    assert_eq!(
        r.assets
            .iter()
            .find(|a| a.name == "sha256-1.nar.zst")
            .unwrap()
            .data,
        read(1)
    );
    assert!(!r.draft && r.latest && r.target == "abc");
}

#[test]
fn a_release_github_keeps_refusing_stays_a_draft() {
    let fake = Fake::start();
    let dir = tempfile::tempdir().unwrap();
    let files = files(dir.path(), 3);
    fake.state().refuse = std::iter::repeat_n(No::Bare, 100).collect();
    let error = fake
        .client()
        .publish("o/r", "v0.7", "abc", "t", "n", &files)
        .unwrap_err();
    assert!(format!("{error:#}").contains("still a draft"), "{error:#}");
    let state = fake.state();
    assert!(state.releases[0].draft && !state.releases[0].latest);
    assert!(!state.events().iter().any(|e| e.starts_with("publish")));
}

#[test]
fn a_forbidden_answer_that_is_no_rate_limit_is_not_tried_again() {
    let answer = |status, headers: &[(&str, &str)], body: &str| Answer {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: body.as_bytes().to_vec(),
    };
    let s = Duration::from_secs;
    assert_eq!(
        limit(&answer(403, &[("retry-after", "30")], ""), 0),
        Some(Some(s(30)))
    );
    assert_eq!(
        limit(
            &answer(
                403,
                &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "110")],
                ""
            ),
            100
        ),
        Some(Some(s(11)))
    );
    assert_eq!(limit(&answer(429, &[], ""), 0), Some(None));
    assert_eq!(
        limit(
            &answer(
                403,
                &[],
                r#"{"message":"You have exceeded a secondary rate limit"}"#
            ),
            0
        ),
        Some(None)
    );
    assert_eq!(
        limit(
            &answer(
                403,
                &[("x-ratelimit-remaining", "4999")],
                "Resource not accessible"
            ),
            0
        ),
        None
    );
    assert_eq!(limit(&answer(404, &[("retry-after", "30")], ""), 0), None);
}

#[test]
fn the_index_replaces_its_files_after_the_new_ones_are_up() {
    let fake = Fake::start();
    let dir = tempfile::tempdir().unwrap();
    let index = dir.path().join("os.json");
    let signature = dir.path().join("os.json.sig");
    std::fs::write(&index, "new").unwrap();
    std::fs::write(&signature, "new sig").unwrap();
    {
        let mut state = fake.state();
        state.releases.push(Release {
            id: 1,
            tag: "v0.6".into(),
            draft: false,
            latest: true,
            target: "x".into(),
            assets: vec![],
            immutable: false,
        });
        state.ids = 10;
    }
    let client = fake.client();
    client
        .replace("o/r", "index", &[index.clone(), signature.clone()])
        .unwrap();
    std::fs::write(&index, "newer").unwrap();
    fake.state().refuse = [No::RetryAfter(0)].into();
    client.replace("o/r", "index", &[index, signature]).unwrap();

    let state = fake.state();
    // the index is never the newest release
    assert!(state.releases[0].latest && !state.releases[1].latest && !state.releases[1].draft);
    let r = &state.releases[1];
    assert_eq!(names(r), ["os.json", "os.json.sig"]);
    assert_eq!(
        r.assets.iter().find(|a| a.name == "os.json").unwrap().data,
        b"newer"
    );
    let events = state.events();
    let up = events
        .iter()
        .rposition(|e| e == "upload new-os.json")
        .unwrap();
    let gone = events.iter().rposition(|e| e == "delete os.json").unwrap();
    let renamed = events
        .iter()
        .rposition(|e| e == "rename new-os.json os.json")
        .unwrap();
    assert!(up < gone && gone < renamed, "{events:?}");
    let sig = events
        .iter()
        .rposition(|e| e == "rename new-os.json.sig os.json.sig")
        .unwrap();
    assert!(renamed < sig, "{events:?}");
}

#[test]
fn only_a_loopback_test_server_stands_in_for_github() {
    assert!(loopback("http://127.0.0.1:8099"));
    for api in [
        "https://api.github.com",
        "http://127.0.0.1",
        "http://127.0.0.1:80@evil.example",
        "http://127.0.0.1:80/x",
        "http://localhost:8099",
        "https://127.0.0.1:8099",
        "http://10.0.0.1:8099",
    ] {
        assert!(!loopback(api), "{api}");
    }
}

// published, a release's files never change (the repository has immutable
// releases): a file that differs or is missing is said, never uploaded
#[test]
fn a_published_release_is_never_changed() {
    let fake = Fake::start();
    let dir = tempfile::tempdir().unwrap();
    let files = files(dir.path(), 2);
    fake.state().releases.push(Release {
        id: 1,
        tag: "v0.7".into(),
        draft: false,
        latest: true,
        target: "abc".into(),
        assets: vec![],
        immutable: true,
    });
    let error = fake.client().publish("o/r", "v0.7", "abc", "t", "n", &files).unwrap_err();
    assert!(format!("{error:#}").contains("published and its files cannot change"), "{error:#}");
    let events = fake.state().events();
    assert!(!events.iter().any(|e| e.starts_with("upload") || e.starts_with("delete")), "{events:?}");
}

// a rolling release made immutable is refused before anything is uploaded
#[test]
fn an_immutable_index_is_refused() {
    let fake = Fake::start();
    let dir = tempfile::tempdir().unwrap();
    let index = dir.path().join("os.json");
    std::fs::write(&index, "new").unwrap();
    fake.state().releases.push(Release {
        id: 1,
        tag: "index".into(),
        draft: false,
        latest: false,
        target: "main".into(),
        assets: vec![],
        immutable: true,
    });
    let error = fake.client().replace("o/r", "index", &[index]).unwrap_err();
    assert!(format!("{error:#}").contains("immutable"), "{error:#}");
    assert!(!fake.state().events().iter().any(|e| e.starts_with("upload")));
}

// github.com is asked a second apart (held above); a stand-in is not
#[test]
fn only_a_stand_in_on_this_machine_is_asked_without_a_gap() {
    assert_eq!(super::Pace::default().gap, Duration::from_secs(1));
    let stand_in = super::Pace::stand_in();
    assert_eq!((stand_in.gap, stand_in.tries), (Duration::ZERO, super::Pace::default().tries));
}
