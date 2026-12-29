//! The person is one of several members: ann, ben and cara share a space of
//! ann's and one of ben's, each with a folder, an album and a repository, and
//! each of the three adds to all of them. Ann loses every device. Her new one
//! shows it all again, and what she adds from it the others see.
//!
//! Not yet: the new device shows nothing shared until another member's app
//! has looked at the space since, which lets it into the space's keys
use super::*;
use commonty_agent::proto::{Request, Update};
use commonty_agent::server::Reply;
use commonty_app_core::org::Org;
use std::collections::BTreeMap;

const PEOPLE: [&str; 3] = ["ann", "ben", "cara"];
const SPACES: [&str; 2] = ["ann-home", "ben-choir"];

pub(super) fn org(d: &Device, a: Value) -> Value { ask("Organisations", d.org(&serde_json::from_value::<Org>(a.clone()).unwrap()), &a) }

pub(super) fn spaces(d: &Device) -> BTreeMap<String, String> {
    org(d, json!({ "do": "list" })).as_array().unwrap().iter().map(|o| (o["title"].as_str().unwrap().into(), id(o))).collect()
}

pub(super) fn found(d: &Device, name: &str) {
    let space = id(&org(d, json!({ "do": "found", "name": name, "kind": "family" })));
    let me = name.split('-').next().unwrap();
    for person in PEOPLE.iter().filter(|p| **p != me) {
        org(d, json!({ "do": "add", "id": space, "username": person, "role": "member", "pin": PIN }));
    }
    let owner = d.users().unwrap().state().unwrap().account_named(name).unwrap();
    // for as long as the tests run: another test's lock takes away its own way alone
    commonty_git::order::set_for(&owner, Arc::new(Ordered), || Some(u64::MAX));
    // the album and the repository; the folder comes with its first file
    photos(d, json!({ "do": "sharedNew", "org": space, "name": format!("Album of {name}") }));
    let made = d.git_in(Some(&space), commonty_app_git::git::action(json!({ "do": "create", "repo": "songs", "description": format!("Songs of {name}"), "public": false })).unwrap());
    made.unwrap_or_else(|e| panic!("{name}'s repository: {e}"));
}

// yes to every space this person is invited to
pub(super) fn agrees(d: &Device) {
    for i in org(d, json!({ "do": "spaces" }))["invited"].as_array().unwrap() {
        org(d, json!({ "do": "answer", "id": i["id"], "shown": i["shown"], "yes": true }));
    }
}

// the founder's app takes in who said yes
pub(super) fn all_in(d: &Device, name: &str) {
    let space = spaces(d)[name].clone();
    until("not everybody who said yes is in", || {
        let _ = d.shared_maintenance();
        org(d, json!({ "do": "read", "id": space }))["people"].as_array().unwrap().len() == PEOPLE.len()
    });
}

// one person's own of everything, in every space
pub(super) fn adds(d: &Device, who: &str, shade: u8, at: &Path) {
    let picture = id(&d.photos_add(vec![(format!("{who}.jpg"), jpeg(shade), 1_700_000_000 + shade as i64)]).unwrap()[0]);
    for (name, space) in spaces(d) {
        d.shared_save_file(&space, &format!("Recipes/{who}.txt"), format!("{who}'s soup in {name}").as_bytes()).unwrap();
        d.shared_save_file(&space, &format!("Recipes/{who}-film.bin"), &noise(400_000 + shade as usize)).unwrap();
        let albums = photos(d, json!({ "do": "sharedRefresh" }));
        let album = albums.as_array().unwrap().iter().find(|a| a["org"] == space.as_str()).unwrap_or_else(|| panic!("{who} sees no album in {name}: {albums}"))["album"].clone();
        photos(d, json!({ "do": "sharedAdd", "album": album, "ids": [picture] }));
        pushes(d, &name, who, &at.join(format!("work-{who}-{name}")));
    }
}

// a branch of `who`'s, as the `commonty://` remote sends one
fn pushes(d: &Device, owner: &str, who: &str, work: &Path) {
    std::fs::create_dir_all(work).unwrap();
    let git = |args: &[&str], input: &[u8]| {
        use std::io::Write as _;
        let who = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"].map(|k| (k, format!("{who}@example.invalid")));
        let mut c = Command::new("git").args(args).current_dir(work).env("HOME", work).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").envs(who)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input).unwrap();
        let o = c.wait_with_output().unwrap();
        assert!(o.status.success(), "git {args:?}");
        o.stdout
    };
    git(&["init", "-q", "-b", who], b"");
    std::fs::write(work.join(format!("{who}.txt")), format!("{who} sings in {owner}\n")).unwrap();
    git(&["add", "-A"], b"");
    git(&["commit", "-qm", &format!("A song from {who}")], b"");
    let tip = String::from_utf8(git(&["rev-parse", "HEAD"], b"")).unwrap().trim().to_string();
    let pack = git(&["pack-objects", "--stdout", "--revs", "-q"], format!("{tip}\n").as_bytes());
    let file = work.join("sent.pack");
    std::fs::write(&file, &pack).unwrap();
    let updates = vec![Update { src: Some(tip), dst: format!("refs/heads/{who}"), force: false }];
    let push = Request::GitPush { repo: "songs".into(), updates, listed: BTreeMap::new(), size: pack.len() as u64 };
    match d.shared_git_agent(owner, push, Some(&file), &mut |_| Ok(false)).unwrap_or_else(|e| panic!("{who} pushes to {owner}: {e}")) {
        Reply::Json(v) => assert!(v["answers"].as_array().unwrap().iter().all(|a| a[1].is_null()), "{who} pushes to {owner}: {v}"),
        _ => panic!("no answer to a push"),
    }
}

// not yet: the app has no way to order the records of a shared space's
// repositories, and refuses to make one. One for these tests, which takes
// the first record as the newest
struct Ordered;
impl commonty_git::order::Order for Ordered {
    fn current(&self, _: &[u8; 32]) -> Result<(Option<commonty_git::order::Head>, bool), String> { Ok((None, true)) }
    fn order(&self, _: &[u8; 32], seq: u64, id: &[u8; 32], public: bool) -> Result<commonty_git::order::Head, String> {
        Ok(commonty_git::order::Head { index: seq, seq, meta: *id, public, prev: [0; 32] })
    }
    fn migrated(&self) -> Result<(), String> { Ok(()) }
}

/// Every space as its screens show it: its people, files, album and repository.
/// `closed` of the photos cannot be opened: those of people no longer there
pub(super) fn sees(d: &Device, closed: usize) -> Value {
    let mut shut = Vec::new();
    let mut all = Map::new();
    let albums = photos(d, json!({ "do": "sharedRefresh" }));
    let token = photos(d, json!({ "do": "session" }))["token"].as_str().unwrap().to_string();
    for (name, space) in spaces(d) {
        let mut out = Map::new();
        let read = org(d, json!({ "do": "read", "id": space }));
        out.insert("people".into(), read["people"].as_array().unwrap().iter().map(|p| json!([p["username"], p["role"]])).collect());
        let mut files = d.shared_things(&space).unwrap();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        for f in files {
            let n = commonty_accounts_worker::content::Namespace { record: space.clone(), service: "files".into(), thing: f.namespace.clone().unwrap() };
            let bytes = d.with_shared(n, false, |c| c.get(&f.name)).unwrap();
            out.insert(f.name.clone(), json!([f.size, f.time, hash(&bytes)]));
        }
        for a in albums.as_array().unwrap().iter().filter(|a| a["org"] == space.as_str()) {
            let album = a["album"].as_str().unwrap();
            let shown = photos(d, json!({ "do": "sharedSync", "album": album }));
            for e in shown["entries"].as_array().unwrap() {
                match d.photo_bytes(&format!("/{token}/a/{album}/o/{}", e["id"].as_str().unwrap())) {
                    Ok((original, ..)) => { out.insert(format!("photo {}", e["id"]), hash(&original).into()); }
                    Err(error) => shut.push(format!("{}: {error}", e["id"])),
                }
            }
            out.insert("album".into(), shown);
        }
        let git = |a: Value| ask("Git", d.git_in(Some(&space), commonty_app_git::git::action(a.clone()).unwrap()), &a);
        let branches = git(json!({ "do": "branches", "repo": "songs" }));
        for who in PEOPLE.iter().filter(|w| branches.to_string().contains(&format!("\"{w}\""))) {
            out.insert(format!("{who}'s branch"), json!([git(json!({ "do": "blob", "repo": "songs", "ref": who, "path": format!("{who}.txt") })), git(json!({ "do": "commits", "repo": "songs", "ref": who }))]));
        }
        out.insert("branches".into(), branches);
        // once each has its copy here, with its commits counted
        out.insert("repositories".into(), git(json!({ "do": "repos" })));
        all.insert(name, out.into());
    }
    assert_eq!(shut.len(), closed, "photos that do not open: {shut:?}");
    all.into()
}

/// Ann's part, in processes of their own
pub(super) fn plays(part: &str, fleet: &Fleet, at: &Path) {
    let new = part.starts_with("new");
    let d = fleet.device(&at.join(if new { "ann-new" } else { "ann" }));
    match part {
        "signs-up" => {
            d.sign_in(&SignIn::Hold { invite: fleet.invite.clone(), name: "ann".into() }).unwrap();
            std::fs::write(at.join("recovery-key"), d.test_sign_up(pin()).unwrap().recovery.unwrap()).unwrap();
            goes_on(&d);
            known(&d, fleet);
            std::fs::write(at.join("invites.json"), json!([d.test_invite(None), d.test_invite(None)]).to_string()).unwrap();
        }
        "new" => {
            let key = Zeroizing::new(std::fs::read_to_string(at.join("recovery-key")).unwrap());
            d.sign_in(&SignIn::Recovery { name: "ann".into(), key, pin: pin() }).unwrap();
            goes_on(&d);
        }
        _ => {
            d.unlock(Some(PIN)).unwrap();
            goes_on(&d);
        }
    }
    let _ = d.shared_maintenance();
    match part {
        "founds" => found(&d, SPACES[0]),
        "agrees" => {
            agrees(&d);
            all_in(&d, SPACES[0]);
        }
        "adds" => adds(&d, "ann", 10, at),
        "new-adds" => {
            let picture = id(&d.photos_add(vec![("again.jpg".into(), jpeg(77), 1_700_000_500)]).unwrap()[0]);
            for (name, space) in spaces(&d) {
                d.shared_save_file(&space, "Recipes/again.txt", format!("ann is back in {name}").as_bytes()).unwrap();
                let albums = photos(&d, json!({ "do": "sharedRefresh" }));
                let album = albums.as_array().unwrap().iter().find(|a| a["org"] == space.as_str()).unwrap()["album"].clone();
                photos(&d, json!({ "do": "sharedAdd", "album": album, "ids": [picture] }));
            }
        }
        _ => {}
    }
    if matches!(part, "looks" | "new-looks" | "new-adds") {
        std::fs::write(at.join(format!("{part}.json")), serde_json::to_vec(&sees(&d, 0)).unwrap()).unwrap();
    }
    sent(&d);
    d.lock(Why::Asked);
}

/// What ann saw of the spaces before, what her new device shows, the same
/// once it has added to them, and what ben sees then
fn seen() -> &'static [Value; 4] {
    static SEEN: OnceLock<Result<[Value; 4], String>> = OnceLock::new();
    once(&SEEN, || {
        let _one = here();
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path();
        // two pieces and one to spare, each on a disk of its own
        let stands = stands(at, 3);
        let ann = |part: &str| play(&format!("shared-{part}"), at);
        ann("signs-up");
        let codes = read(at, "invites.json");
        let others: Vec<Arc<Device>> = PEOPLE[1..].iter().enumerate().map(|(n, name)| {
            let d = stands.fleet.device(&at.join(name));
            d.sign_in(&SignIn::Hold { invite: codes[n].as_str().unwrap().into(), name: name.to_string() }).unwrap();
            d.test_sign_up(pin()).unwrap();
            goes_on(&d);
            d
        }).collect();
        for d in &others {
            known(d, &stands.fleet);
            until("no box takes the new member's", || { d.after_unlock(); d.shared_maintenance().is_ok() });
        }
        ann("founds");
        found(&others[0], SPACES[1]);
        others.iter().for_each(|d| agrees(d));
        ann("agrees");
        all_in(&others[0], SPACES[1]);
        ann("adds");
        for (n, d) in others.iter().enumerate() {
            let _ = d.shared_maintenance();
            adds(d, PEOPLE[n + 1], 60 + 50 * n as u8, at);
        }
        ann("looks");
        others.iter().for_each(|d| { sent(d); d.lock(Why::Asked) });
        loses(at, "ann");
        ann("new");
        for d in &others {
            d.unlock(Some(PIN)).unwrap();
            goes_on(d);
            // each looks at the spaces, which lets the new device in
            spaces(d).values().for_each(|space| { d.shared_things(space).unwrap(); });
        }
        ann("new-looks");
        ann("new-adds");
        let ben = sees(&others[0], 0);
        let all = [read(at, "looks.json"), read(at, "new-looks.json"), read(at, "new-adds.json"), ben];
        others.iter().for_each(|d| d.lock(Why::Asked));
        stands.rt.shutdown_background();
        all
    })
}

#[test]
fn what_several_share_comes_back() {
    let [was, is, ..] = seen();
    for space in SPACES {
        let text = was[space].to_string();
        for who in PEOPLE {
            for holds in [format!("Recipes/{who}.txt"), format!("{who} sings in {space}"), format!("A song from {who}"), format!("\"{who}\"")] {
                assert!(text.contains(&holds), "{space} did not show {holds:?} before the loss: {text}");
            }
        }
        assert_eq!(was[space]["album"]["entries"].as_array().unwrap().len(), 3);
    }
    let mut out = Vec::new();
    differs("Shared", was, is, &mut out);
    assert!(out.is_empty(), "what is shared is not what it was:\n{}", out.join("\n"));
}

#[test]
fn the_new_device_adds_to_what_is_shared_and_the_others_see_it() {
    let [_, _, ann, ben] = seen();
    for space in SPACES {
        for of in [ann, ben] {
            assert!(!of[space]["Recipes/again.txt"].is_null(), "{space}: {}", of[space]);
            assert_eq!(of[space]["album"]["entries"].as_array().unwrap().len(), 4, "{space}");
        }
    }
}
