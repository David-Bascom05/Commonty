// Notifications (docs/design/git.md, Notifications), made on each device
// from the signed records it reads: the owner hears of their repository,
// a member of the threads they took part in and of mentions, nobody of
// what they did themselves; read up to a time; a repository ignored is quiet.
use commonty_git::app::{Action, Local};
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_storage::client::Client;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

fn git(cwd: &Path, home: &Path, storage: &Path, args: &[&str]) {
    let mut path = std::env::var("PATH").unwrap_or_default();
    if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
        path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
    }
    let o = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "ann")
        .env("GIT_AUTHOR_EMAIL", "ann@example.org")
        .env("GIT_COMMITTER_NAME", "ann")
        .env("GIT_COMMITTER_EMAIL", "ann@example.org")
        .env("COMMONTY_AGENT", commonty_git_testing::agent_for(storage, "ann"))
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn serve(shared: Arc<Shared>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            axum::serve(l, commonty_git_box::http::router(shared)).await.unwrap();
        });
    });
    format!("http://{addr}")
}

struct NamesMap(std::collections::BTreeMap<String, [u8; 32]>);

impl commonty_git::collabapp::Names for NamesMap {
    fn key_of(&self, username: &str) -> Option<[u8; 32]> {
        self.0.get(username).copied()
    }
    fn name_of(&self, key: &[u8; 32]) -> Option<String> {
        self.0.iter().find(|(_, k)| *k == key).map(|(n, _)| n.clone())
    }
}

struct Numbers(ed25519_dalek::SigningKey, std::sync::Mutex<u64>);

impl commonty_git::talk::Counter for Numbers {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        use ed25519_dalek::Signer;
        let mut g = self.1.lock().unwrap();
        *g += 1;
        Ok((*g, self.0.sign(&commonty_git_core::collab::number_message(rid, *g, subject)).to_bytes()))
    }
}

// (what, by, number) of each notification, newest first
fn heard(app: &Local, c: &mut Client) -> (u64, Vec<(String, String, u64, String)>) {
    let v = app.run(c, Action::Notifications { most: None }).unwrap();
    let items = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["what"].as_str().unwrap().to_string(), i["by"].as_str().unwrap().to_string(), i["number"].as_u64().unwrap(), i["why"].as_str().unwrap().to_string()))
        .collect();
    (v["unread"].as_u64().unwrap(), items)
}

#[test]
fn members_hear_of_what_concerns_them() {
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let ann_storage = p("ann");
    let (mut c, _) = Client::init(&ann_storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let ann = c.owner();
    drop(c);
    git(t.path(), &p("home"), &ann_storage, &["init", "-q", "-b", "main", "w"]);
    std::fs::write(p("w").join("README.md"), "# Garden\n").unwrap();
    git(&p("w"), &p("home"), &ann_storage, &["add", "-A"]);
    git(&p("w"), &p("home"), &ann_storage, &["commit", "-q", "-m", "First"]);
    git(&p("w"), &p("home"), &ann_storage, &["push", "-q", "commonty://ann/Garden", "main"]);
    commonty_git_testing::command(&ann_storage, "ann", &["public", "Garden"]).unwrap();

    let member = |name: &str| {
        let (mut mc, _) = Client::init(&p(name), "phone").unwrap();
        let space = p("box").join("o").join(commonty_git::record::hex(&mc.owner()));
        std::fs::create_dir_all(&space).unwrap();
        mc.add_box(&space, "r", "h", "box").unwrap();
        mc.sync().unwrap();
        let k = mc.owner();
        drop(mc);
        k
    };
    let (bob, carl) = (member("bob"), member("carl"));
    let names = p("names");
    std::fs::write(&names, [("ann", ann), ("bob", bob), ("carl", carl)].iter().map(|(n, k)| format!("{n} {}\n", commonty_git::record::hex(k))).collect::<String>()).unwrap();
    let shared = Arc::new(Shared::new(&p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(names))).unwrap();
    let url = serve(shared);
    let log = || Arc::new(NamesMap([("ann".to_string(), ann), ("bob".to_string(), bob), ("carl".to_string(), carl)].into()));
    let key = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let numbers = Arc::new(Numbers(key.clone(), std::sync::Mutex::new(0)));
    let nk = Some(key.verifying_key().to_bytes());
    let app = |name: &str| Local::new(&p(&format!("{name}-git")), name).with_site(&url).with_names(log()).with_counter(numbers.clone(), nk);
    let (ann_app, bob_app, carl_app) = (app("ann"), app("bob"), app("carl"));
    let open = |name: &str| Client::open(&p(name)).unwrap();
    let ann_s = || Some("ann".to_string());

    // ann opens #1; bob answers, mentioning her; carl opens #2
    ann_app.run(&mut open("ann"), Action::NewIssue { owner: None, repo: "Garden".into(), title: "Frost dates".into(), body: "When?".into() }).unwrap();
    s.scan();
    bob_app.run(&mut open("bob"), Action::Comment { owner: ann_s(), repo: "Garden".into(), number: 1, text: "Mid May, @ann.".into() }).unwrap();
    carl_app.run(&mut open("carl"), Action::NewIssue { owner: ann_s(), repo: "Garden".into(), title: "Beans".into(), body: "Which kind?".into() }).unwrap();
    s.scan();

    // ann hears of bob (a mention) and carl (her repository), not herself
    let (unread, items) = heard(&ann_app, &mut open("ann"));
    assert_eq!(unread, 2, "{items:?}");
    assert!(items.contains(&("commented".into(), "bob".into(), 1, "yours".into())), "{items:?}");
    assert!(items.contains(&("opened".into(), "carl".into(), 2, "watching".into())), "{items:?}");
    assert!(items.iter().all(|i| i.1 != "ann"));

    // ann answers in #1: bob hears it (he took part), not carl's #2
    ann_app.run(&mut open("ann"), Action::Comment { owner: None, repo: "Garden".into(), number: 1, text: "Thanks!".into() }).unwrap();
    s.scan();
    let (_, items) = heard(&bob_app, &mut open("bob"));
    assert!(items.contains(&("commented".into(), "ann".into(), 1, "participating".into())), "{items:?}");
    assert!(items.iter().all(|i| i.2 == 1), "bob heard of a thread he is not in: {items:?}");

    // read: nothing unread; carl's mention of bob later is heard anywhere
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    ann_app.run(&mut open("ann"), Action::NotificationsRead { upto: now }).unwrap();
    assert_eq!(heard(&ann_app, &mut open("ann")).0, 0);
    carl_app.run(&mut open("carl"), Action::Comment { owner: ann_s(), repo: "Garden".into(), number: 2, text: "@bob knows beans".into() }).unwrap();
    s.scan();
    let (_, items) = heard(&bob_app, &mut open("bob"));
    assert!(items.contains(&("commented".into(), "carl".into(), 2, "mention".into())), "{items:?}");

    // ignored, the repository is quiet; watched again, it speaks
    let level = |a: &Local, l: Option<&str>| a.run(&mut open("ann"), Action::Watch { owner: None, repo: "Garden".into(), level: l.map(String::from) }).unwrap()["level"].clone();
    assert_eq!(level(&ann_app, None), "all");
    assert_eq!(level(&ann_app, Some("ignore")), "ignore");
    assert!(heard(&ann_app, &mut open("ann")).1.is_empty());
    level(&ann_app, Some("all"));
    assert!(!heard(&ann_app, &mut open("ann")).1.is_empty());

    // ann blocks bob, by name: he is told, carl still posts, and what bob
    // wrote before stays. Then no one but her posts; then everyone again
    let posting = |everyone: Option<bool>, member: Option<&str>, blocked: bool| {
        ann_app.run(&mut open("ann"), Action::Posting { repo: "Garden".into(), everyone, member: member.map(String::from), blocked }).unwrap()
    };
    let says = |a: &Local, who: &str| a.run(&mut open(who), Action::Comment { owner: ann_s(), repo: "Garden".into(), number: 1, text: "And peas?".into() });
    let sees = |a: &Local, who: &str| a.run(&mut open(who), Action::Issue { owner: ann_s(), repo: "Garden".into(), number: 1 }).unwrap();
    assert_eq!(posting(None, None, false), serde_json::json!({ "everyone": true, "blocked": [] }));
    assert_eq!(posting(None, Some("bob"), true)["blocked"], serde_json::json!([{ "key": commonty_git::record::hex(&bob), "name": "bob" }]));
    assert!(ann_app.run(&mut open("ann"), Action::Posting { repo: "Garden".into(), everyone: None, member: Some("ann".into()), blocked: true }).is_err());
    s.scan();
    assert!(says(&bob_app, "bob").unwrap_err().contains("takes no posts from you"));
    let v = sees(&bob_app, "bob");
    assert_eq!((&v["mayPost"], v["comments"].as_array().unwrap().len()), (&serde_json::json!(false), 2), "{v}");
    says(&carl_app, "carl").unwrap();
    posting(Some(false), None, false);
    s.scan();
    assert!(says(&carl_app, "carl").is_err());
    ann_app.run(&mut open("ann"), Action::Comment { owner: None, repo: "Garden".into(), number: 1, text: "Closed for winter".into() }).unwrap();
    posting(Some(true), None, false);
    assert_eq!(posting(None, Some(&commonty_git::record::hex(&bob)), false), serde_json::json!({ "everyone": true, "blocked": [] }));
    s.scan();
    says(&bob_app, "bob").unwrap();
    says(&carl_app, "carl").unwrap();
}
