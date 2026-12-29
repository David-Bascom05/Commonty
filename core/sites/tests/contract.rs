//! commonty-sites promises: a repository's build is found without running
//! anything of it, and its commands stay commands; what a build made is
//! published only if it is plain files a site may have; what visitors get is
//! exactly what the member signed as live, switched whole, and never goes back
//! by itself; nothing in a repository sets a cookie or leads visitors away.

use commonty_buckets::public::{checked, Answer, Body, Chunk, Chunks, Request};
use commonty_sites::build::workflow;
use commonty_sites::bundle::{Bundle, Writer};
use commonty_sites::detect::{detect, either, served, Not};
use commonty_sites::host::{bring, Host, Told};
use commonty_sites::pack::Pack;
use commonty_sites::preview;
use commonty_sites::record::{Build, Choice, Deployment, Live, Record, Server, Signed, Start, MOST_SERVER, RECENT};
use commonty_sites::rules::{Header, Redirect, Rules};
use commonty_sites::serve::{router, Sites, Taken};
use commonty_sites::way::TUNNEL;
use ed25519_dalek::SigningKey;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SITE: &str = "blog--ann";
const HOST: &str = "blog--ann.sites.example";

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

#[derive(Default)]
struct Stored(Mutex<HashMap<String, Vec<u8>>>);

impl Chunks for Stored {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        let (_, key) = chunk.key.rsplit_once('/').unwrap_or(("", &chunk.key));
        self.0.lock().unwrap().get(key).cloned()
    }
}

impl Stored {
    fn deployment(&self, files: &[(&str, &str)], rules: Rules) -> Signed {
        let mut pack = Pack::new(TUNNEL);
        for (name, text) in files {
            let mut put = |b: &[u8]| {
                let mut all = self.0.lock().unwrap();
                let k = format!("k{}", all.len());
                all.insert(k.clone(), b.to_vec());
                Ok(k)
            };
            pack.add(name, &mut text.as_bytes(), 1_000, &mut put).unwrap();
        }
        let d = Deployment {
            site: SITE.into(),
            commit: "c".repeat(40),
            branch: "main".into(),
            pull: None,
            built: 1_000,
            rules,
            files: pack.files,
            gzip: pack.gzip,
            server: None,
        };
        d.sign(&key(1))
    }
}

/// A member's device: the builds it has and what was chosen.
struct World {
    sites: Sites,
    stored: Stored,
    live: Live,
    builds: Vec<Build>,
    choice: Choice,
    /// What the box can fetch.
    given: HashMap<String, Signed>,
}

impl World {
    fn new() -> World {
        let sites = Sites::new("sites.example");
        sites.add(SITE, ANN, vec![public(1)]);
        World { sites, stored: Stored::default(), live: Live::default(), builds: Vec::new(), choice: Choice::default(), given: HashMap::new() }
    }

    fn next(&self) -> Live {
        Live::of(SITE, self.live.number + 1, &self.choice, &self.builds)
    }

    fn built(&mut self, id: &str, turn: u64, pull: Option<u32>) -> Live {
        self.builds.push(Build { id: id.into(), turn, pull });
        self.next()
    }

    fn forget(&mut self, id: &str) -> Live {
        self.builds.retain(|b| b.id != id);
        self.next()
    }

    fn back(&mut self, id: &str) -> Live {
        self.choice = Choice { production: Some(id.into()), turn: 0, held: true };
        self.next()
    }

    fn give(&mut self, d: &Signed) {
        self.given.insert(d.id(), d.clone());
    }

    fn says(&self, site: &str, live: &Signed) -> Taken {
        self.sites.switch(site, live, &mut |id| self.given.get(id).cloned())
    }

    fn switch(&mut self, live: Live) -> Taken {
        let taken = self.says(SITE, &live.sign(&key(1)));
        if taken == Taken::Yes {
            self.live = live;
        }
        taken
    }

    fn deploy(&mut self, turn: u64, files: &[(&str, &str)], rules: Rules) -> String {
        let d = self.stored.deployment(files, rules);
        self.give(&d);
        let next = self.built(&d.id(), turn, None);
        assert_eq!(self.switch(next), Taken::Yes);
        d.id()
    }

    fn ask(&self, host: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        let headers: Vec<_> = headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        self.sites.serve(&Request { method: "GET", host, path, query, headers: &headers, address: [127, 0, 0, 1].into() })
    }

    fn body(&self, a: &Answer) -> String {
        let bytes = match &a.body {
            Body::Bytes(b) => b.clone(),
            Body::Chunks(c) => c.iter().flat_map(|(c, from, to)| checked(&self.stored, c, *from, *to).unwrap()).collect(),
        };
        String::from_utf8(bytes).unwrap()
    }

    fn get(&self, path: &str) -> (u16, String) {
        let a = self.ask(HOST, path, &[]);
        (a.status, self.body(&a))
    }
}

fn header<'a>(a: &'a Answer, name: &str) -> Option<&'a str> {
    a.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

const ANN: [u8; 32] = [77; 32];

fn public(n: u8) -> [u8; 32] {
    key(n).verifying_key().to_bytes()
}

fn ids(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

// ---- finding the build

#[test]
fn a_repository_is_built_as_its_framework_and_package_manager_say() {
    let find = |files: &[&str], package: &str, config: &str| {
        detect(files, |n| Some(if n == "package.json" { package.to_string() } else { config.to_string() }))
    };
    let p = find(&["package.json", "pnpm-lock.yaml"], r#"{"scripts":{"build":"vite build"},"devDependencies":{"vite":"7"}}"#, "").unwrap();
    assert_eq!((p.framework, p.build.as_deref(), p.output.as_str()), (Some("Vite"), Some("pnpm run build"), "dist"));
    assert!(p.install.unwrap().contains("pnpm install --frozen-lockfile"));
    assert_eq!(p.rules.fallback.as_deref(), Some("index.html"));
    // Astro uses Vite too, and may name it
    let p = find(&["package.json", "package-lock.json"], r#"{"dependencies":{"vite":"7","astro":"5"}}"#, "").unwrap();
    assert_eq!((p.framework, p.build.as_deref(), p.install.as_deref()), (Some("Astro"), Some("npx astro build"), Some("npm ci")));
    assert_eq!(p.rules.hashed, ["_astro/"]);
    // the package manager named wins over a lock file left behind
    let p = find(&["package.json", "package-lock.json"], r#"{"packageManager":"yarn@4.1.0","scripts":{"build":"x"}}"#, "").unwrap();
    assert_eq!((p.framework, p.build.as_deref()), (None, Some("yarn run build")));
    let p = detect(&["index.html", "style.css"], |_| None).unwrap();
    assert_eq!((p.build, p.output.as_str()), (None, "."));
    assert_eq!(detect(&["hugo.toml", "content"], |_| None).unwrap().output, "public");
    assert_eq!(detect(&["README.md"], |_| None), Err(Not::Unknown));
    assert_eq!(find(&["package.json"], "not json", ""), Err(Not::Unknown));
}

#[test]
fn a_wrong_answer_is_laid_to_a_box_only_when_another_gave_the_right_one() {
    use commonty_sites::checks::{who, By};
    let by = |by: &str, door: &str| By { by: by.into(), door: door.into() };
    assert_eq!(who(&by("a", "a"), &[]), [""; 0], "everyone's is wrong: changed on the way");
    assert_eq!(who(&by("a", "a"), &[by("a", "d")]), [""; 0], "right from itself only");
    assert_eq!(who(&by("a", "a"), &[by("b", "a")]), ["a"]);
    assert_eq!(who(&by("a", "d"), &[by("b", "d")]), ["a"], "the door passes on right ones");
    assert_eq!(who(&by("a", "d"), &[by("b", "e")]), ["a", "d"], "either may have changed it");
    assert_eq!(who(&by("a", "b"), &[by("b", "e")]), ["a"], "the one that answers rightly stays");
}

#[test]
fn a_site_that_needs_a_server_is_said_to_and_not_built_wrong() {
    let next = |config: &str| {
        detect(&["package.json", "next.config.mjs"], |n| {
            Some(if n == "package.json" { r#"{"scripts":{"build":"next build"},"dependencies":{"next":"16"}}"#.into() } else { config.to_string() })
        })
    };
    assert!(matches!(next("export default {}"), Err(Not::NeedsServer("Next.js", _))));
    assert!(matches!(next("export default {\n  // output: 'export'\n}"), Err(Not::NeedsServer(..))));
    assert_eq!(next("export default { output: 'export' }").unwrap().output, "out");
}

#[test]
fn a_site_with_a_server_is_built_and_started_as_its_framework_does() {
    let of = |package: &str, config: Option<(&str, &str)>| {
        let mut names = vec!["package.json"];
        names.extend(config.map(|(n, _)| n));
        served(&names, |n| config.filter(|(c, _)| *c == n).map(|(_, t)| t.to_string()).or_else(|| (n == "package.json").then(|| package.to_string())))
    };
    let start = |p: &Option<commonty_sites::detect::Plan>| p.as_ref().and_then(|p| p.server.clone()).map(|s| (s.alone, s.start.command));
    let next = of(r#"{"scripts":{"build":"next build"},"dependencies":{"next":"16"}}"#, None);
    assert_eq!(start(&next), Some((Some(".next/standalone".into()), "HOSTNAME=0.0.0.0 node server.js".into())));
    let w = workflow(&next.unwrap(), "main").unwrap();
    assert!(w.contains("NEXT_PRIVATE_STANDALONE=true npm run build") && w.contains("name: commonty-site-server\n") && w.contains("name: commonty-site\n"), "{w}");
    let nuxt = of(r#"{"dependencies":{"nuxt":"3"}}"#, None);
    assert_eq!(start(&nuxt), Some((Some(".output".into()), "node server/index.mjs".into())));

    // only with the part that makes a server of its own
    let astro = r#"{"dependencies":{"astro":"7","@astrojs/node":"9"}}"#;
    assert!(of(astro, Some(("astro.config.mjs", "adapter: node({ mode: 'standalone' })"))).is_some());
    assert!(of(astro, Some(("astro.config.mjs", "adapter: node({ mode: 'middleware' })"))).is_none());
    assert!(of(r#"{"devDependencies":{"@sveltejs/kit":"2","@sveltejs/adapter-node":"5"}}"#, None).is_some());
    assert!(of(r#"{"devDependencies":{"@sveltejs/kit":"2"}}"#, None).is_none());

    // any other says itself how it starts, and may have no files beside it
    let own = of(r#"{"scripts":{"start":"node index.js"},"dependencies":{"express":"5"}}"#, None);
    assert_eq!(start(&own), Some((None, "npm start".into())));
    let w = workflow(&own.unwrap(), "main").unwrap();
    assert!(w.contains("name: commonty-site-server\n") && !w.contains("name: commonty-site\n"), "{w}");
    assert!(of(r#"{"dependencies":{"express":"5"}}"#, None).is_none());
    assert!(of(r#"{"scripts":{"start":"vite"},"devDependencies":{"vite":"7"}}"#, None).is_none(), "a development server");
}

#[test]
fn a_server_is_proposed_only_where_files_are_not_enough() {
    let of = |files: &[&str], package: &str, packages: bool| either(files, packages, |n| (n == "package.json").then(|| package.to_string()));
    let start = |package: &str| of(&["package.json"], package, false).unwrap().server.map(|s| s.start.command);
    assert_eq!(start(r#"{"dependencies":{"next":"16"}}"#).as_deref(), Some("HOSTNAME=0.0.0.0 node server.js"));
    assert_eq!(start(r#"{"dependencies":{"nuxt":"4"},"scripts":{"build":"nuxt build"}}"#).as_deref(), Some("node server/index.mjs"));
    assert_eq!(start(r#"{"dependencies":{"nuxt":"4"},"scripts":{"build":"nuxt generate"}}"#), None);
    assert_eq!(start(r#"{"devDependencies":{"vite":"7"},"scripts":{"start":"vite","build":"vite build"}}"#), None);
    assert_eq!(start(r#"{"scripts":{"start":"webpack serve","build":"webpack"}}"#), None);
    let express = r#"{"scripts":{"start":"node index.js"}}"#;
    assert!(of(&["package.json", "public"], express, false).unwrap().server.is_some());
    assert!(of(&["package.json", "index.html"], express, false).unwrap().server.is_none());
    // what is missing for a server, not what would make files of it
    let svelte = of(&["package.json"], r#"{"devDependencies":{"@sveltejs/kit":"2"}}"#, false);
    assert_eq!(svelte, Err(Not::NeedsServer("SvelteKit", "use @sveltejs/adapter-node")));
    // a workspace's package takes all of the workspace with it
    let of_many = of(&["package.json"], r#"{"dependencies":{"next":"16"},"scripts":{"build":"next build"}}"#, true).unwrap();
    assert_eq!((of_many.build.as_deref(), of_many.output.as_str()), (Some("npm run build"), ""));
    let s = of_many.server.clone().unwrap();
    assert_eq!((s.gather, s.alone, s.start.command.as_str()), (None, None, "npx next start -H 0.0.0.0"));
    assert!(!workflow(&of_many, "main").unwrap().contains("name: commonty-site\n"));
}

#[test]
fn a_servers_folder_cannot_leave_the_repository_or_its_quotes() {
    let mut p = served(&["package.json"], |_| Some(r#"{"dependencies":{"nuxt":"3"}}"#.into())).unwrap();
    p.folder = "it's; evil".into();
    let w = workflow(&p, "main").unwrap();
    assert!(w.contains(r"--directory './it'\\''s; evil/.output' ."), "{w}");
    for out in ["../..", "/etc", ""] {
        p.server.as_mut().unwrap().alone = Some(out.into());
        assert!(workflow(&p, "main").is_err(), "{out}");
    }
}

#[test]
fn a_command_or_branch_cannot_become_another_part_of_the_workflow() {
    let mut p = detect(&["index.html"], |_| None).unwrap();
    p.build = Some("make\n      - run: evil\"".into());
    let w = workflow(&p, "main\"]\npermissions: write-all").unwrap();
    assert!(w.contains(r#"run: "make\n      - run: evil\"""#));
    assert!(!w.lines().any(|l| l.trim_start().starts_with("- run: evil") || l.starts_with("permissions: write-all")));
    p.build = Some("echo ${{ secrets.KEY }}".into());
    assert!(workflow(&p, "main").is_err());
    p.build = None;
    for out in ["../..", "/etc", "a/../b", ""] {
        p.output = out.into();
        assert!(workflow(&p, "main").is_err(), "{out}");
    }
    p.output = ".".into();
    for folder in ["../..", "/etc", "a/../b", "a\nb"] {
        p.folder = folder.into();
        assert!(workflow(&p, "main").is_err(), "{folder}");
    }
}

#[test]
fn a_site_in_a_folder_is_built_there() {
    let package = r#"{"scripts":{"build":"vite build"},"devDependencies":{"vite":"7"}}"#;
    let mut p = detect(&["package.json", "package-lock.json"], |_| Some(package.into())).unwrap();
    assert!(!workflow(&p, "main").unwrap().contains("working-directory"));
    p.folder = "apps/web".into();
    let w = workflow(&p, "main").unwrap();
    assert_eq!(w.matches("        working-directory: \"apps/web\"\n").count(), 2, "{w}");
    assert!(w.contains("path: \"apps/web/dist\"") && w.contains("hashFiles('**/package-lock.json')"), "{w}");
    p.output = ".".into();
    assert!(workflow(&p, "main").unwrap().contains("path: \"apps/web\""));
}

// ---- taking what a build made

#[test]
fn only_plain_files_a_site_may_have_are_published() {
    let mut p = Pack::new(TUNNEL);
    let mut add = |name: &str, bytes: &[u8]| p.add(name, &mut &bytes[..], 1, &mut |_| Ok("k".into()));
    for bad in ["../up", "/abs", "a//b", "a/./b", "a\\b", "new\nline", ""] {
        assert!(add(bad, b"x").is_err(), "{bad:?}");
    }
    assert!(add("film.mp4", b"x").unwrap_err().contains("video"));
    assert!(add("picture.png", b"\0\0\0\x18ftypisom....").unwrap_err().contains("video"), "a film by another name");
    add("picture.avif", b"\0\0\0\x18ftypavif....").unwrap();
    add("main.ts", b"let a = 1").unwrap();
    add("./index.html", b"x").unwrap();
    assert!(add("index.html", b"y").is_err(), "twice");
    assert!(add("large.bin", &vec![0; (25 << 20) + 1]).unwrap_err().contains("25 MiB"));
    add("exact.bin", &vec![0; 25 << 20]).unwrap();
    for secret in [".env", ".git/config", "sub/.htpasswd"] {
        add(secret, b"s").unwrap();
    }
    add(".well-known/security.txt", b"x").unwrap();
    assert_eq!(p.left_out, [".env", ".git/config", "sub/.htpasswd"]);
    assert!(!p.files.keys().any(|n| n.contains("env") || n.contains("git")));
    assert_eq!(p.files["exact.bin"].chunks.len(), 7);
}

#[test]
fn a_server_is_one_archive_kept_apart_from_the_files() {
    let mut p = Pack::new(TUNNEL);
    let bytes = vec![7; (4 << 20) + 1];
    p.add_server(&mut &bytes[..], 1, &mut |_| Ok("k".into())).unwrap();
    let f = p.server.clone().unwrap();
    assert_eq!((f.size, f.chunks.len()), (bytes.len() as u64, 2));
    assert!(p.files.is_empty());
    assert!(p.add_server(&mut &bytes[..], 1, &mut |_| Ok("k".into())).unwrap_err().contains("two servers"));
    let mut p = Pack::new(TUNNEL);
    let without_end = &mut std::io::Read::take(std::io::repeat(0), MOST_SERVER + 1);
    assert!(p.add_server(without_end, 1, &mut |_| Ok("k".into())).unwrap_err().contains("256 MiB"));
}

#[test]
fn a_site_is_mostly_pages_and_the_member_is_told_what_to_do_with_the_rest() {
    let mut p = Pack::new(TUNNEL);
    let mut add = |name: &str, len: usize| p.add(name, &mut &vec![0; len][..], 1, &mut |_| Ok("k".into()));
    for n in 0..8 {
        add(&format!("{n}.jpg"), 25 << 20).unwrap();
    }
    let e = add("more.mp3", 1).unwrap_err();
    assert!(e.contains("200 MiB") && e.contains("link to it"), "{e}");
    add("page.html", 25 << 20).unwrap();
}

#[test]
fn a_bundle_holds_each_chunk_once_and_gives_it_back() {
    let path = std::env::temp_dir().join(format!("commonty-bundle-{}", std::process::id()));
    let mut w = Writer::new(std::fs::File::create(&path).unwrap());
    let mut p = Pack::new(TUNNEL);
    let page = "<p>hello</p>".repeat(500);
    for (name, text) in [("index.html", page.as_str()), ("b.txt", "b"), ("a.txt", "a"), ("copy.html", &page)] {
        p.add(name, &mut text.as_bytes(), 1, &mut |b| w.put(b)).unwrap();
    }
    w.finish().unwrap();
    let small = p.gzip["index.html"].size;
    assert!(small < 200 && !p.gzip.contains_key("a.txt"));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), page.len() as u64 + small + 2);
    let b = Bundle::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    for (name, text) in [("copy.html", page.as_str()), ("a.txt", "a")] {
        let c = &p.files[name].chunks[0];
        assert_eq!(checked(&b, c, 0, c.len).unwrap(), text.as_bytes());
    }
}

// ---- what is live

fn pushes(turns: impl IntoIterator<Item = u8>) -> Vec<Build> {
    turns.into_iter().map(|n| Build { id: ids(n), turn: n.into(), pull: None }).collect()
}

fn chose(n: u8, turn: u64, held: bool) -> Choice {
    Choice { production: Some(ids(n)), turn, held }
}

#[test]
fn the_newest_push_is_live_in_whatever_order_builds_end_and_devices_hear_of_them() {
    let l = Live::of(SITE, 1, &Choice::default(), &pushes([2, 1, 3]));
    assert_eq!((l.production.clone(), l.recent.clone()), (Some(ids(3)), vec![ids(3), ids(2), ids(1)]));
    assert_eq!(Live::of(SITE, 1, &Choice::default(), &pushes([3, 1, 2])), l);
    assert_eq!(Live::of(SITE, 1, &Choice::default(), &[]).production, None);
}

#[test]
fn a_rollback_holds_until_someone_puts_a_deployment_live() {
    let live = |c: &Choice, last| Live::of(SITE, 1, c, &pushes(1..=last)).production;
    assert_eq!(live(&chose(1, 2, true), 3), Some(ids(1)), "a push does not end a rollback");
    assert_eq!(live(&chose(2, 3, false), 3), Some(ids(2)), "an older one put live stays");
    assert_eq!(live(&chose(2, 3, false), 4), Some(ids(4)), "until the next push");
    assert_eq!(live(&chose(9, 9, true), 3), Some(ids(3)), "one that is gone is not shown");
}

#[test]
fn the_live_deployment_is_kept_however_many_follow() {
    let l = Live::of(SITE, 1, &chose(1, 2, true), &pushes(1..30));
    assert!(l.ok() && l.recent.len() == RECENT && l.recent.contains(&ids(1)));
}

#[test]
fn a_pull_request_shows_its_newest_build_and_is_never_live() {
    let of = |id, turn, pull| Build { id: ids(id), turn, pull: Some(pull) };
    let l = Live::of(SITE, 1, &Choice::default(), &[of(5, 5, 7), of(4, 4, 7), of(6, 6, 8)]);
    assert_eq!((l.production, l.previews), (None, [(7, ids(5)), (8, ids(6))].into()));
}

// ---- serving

#[test]
fn a_switch_is_whole_and_a_rollback_needs_nothing_sent_again() {
    let mut w = World::new();
    let first = w.deploy(1, &[("index.html", "one"), ("only-in-one.txt", "1")], Rules::default());
    assert_eq!(w.get("/"), (200, "one".into()));
    // a record naming a deployment that is not here changes nothing
    let next = w.stored.deployment(&[("index.html", "two")], Rules::default());
    let live = w.built(&next.id(), 2, None);
    assert_eq!(w.switch(live.clone()), Taken::Missing(next.id()));
    assert_eq!(w.get("/"), (200, "one".into()));
    w.give(&next);
    assert_eq!(w.switch(live), Taken::Yes);
    assert_eq!(w.get("/"), (200, "two".into()));
    assert_eq!(w.get("/only-in-one.txt").0, 404);
    let back = w.back(&first);
    assert_eq!(w.switch(back), Taken::Yes);
    assert_eq!(w.get("/"), (200, "one".into()));
}

#[test]
fn a_file_is_answered_first_and_a_server_not_running_is_said_to() {
    let mut w = World::new();
    let files = w.stored.deployment(&[("index.html", "one"), ("404.html", "none")], Rules::default());
    let mut d: Deployment = files.open(SITE, &public(1)).unwrap();
    assert!(!String::from_utf8_lossy(&files.to_file()).contains("server"), "files alone are signed as before");
    let archive = d.files["index.html"].clone();
    d.server = Some(Server { archive, start: Start { folder: String::new(), command: "npm start".into() } });
    assert!(d.ok());
    for (folder, command) in [("../up", "x"), ("", " "), ("", "a\nb")] {
        let start = Start { folder: folder.into(), command: command.into() };
        assert!(!Deployment { server: d.server.clone().map(|s| Server { start, ..s }), ..d.clone() }.ok(), "{folder:?} {command:?}");
    }
    let d = d.sign(&key(1));
    w.give(&d);
    let live = w.built(&d.id(), 1, None);
    assert_eq!(w.switch(live), Taken::Yes);
    assert_eq!(w.get("/"), (200, "one".into()));
    let none = w.ask(HOST, "/api/list", &[]);
    assert_eq!((none.status, header(&none, "cache-control")), (503, Some("no-store")));
    let post = Request { method: "POST", host: HOST, path: "/", query: "", headers: &[], address: [127, 0, 0, 1].into() };
    assert_eq!(w.sites.serve(&post).status, 503);
}

#[test]
fn an_older_record_a_strangers_or_another_sites_is_never_served() {
    let mut w = World::new();
    w.deploy(1, &[("index.html", "one")], Rules::default());
    let old = w.live.sign(&key(1));
    w.deploy(2, &[("index.html", "two")], Rules::default());
    assert_eq!(w.says(SITE, &old), Taken::No);
    let next = w.next();
    assert_eq!(w.says(SITE, &next.sign(&key(2))), Taken::No, "another key");
    // two records with one number: the first stays
    let fork = Live { recent: w.live.recent[..1].to_vec(), ..w.live.clone() };
    assert_eq!(w.says(SITE, &fork.sign(&key(1))), Taken::No);
    w.sites.add("shop--ann", ANN, vec![public(1)]);
    assert_eq!(w.says("shop--ann", &next.sign(&key(1))), Taken::No, "the member's own other site");
    // a deployment's signature is not one on a record of what is live
    let d = w.stored.deployment(&[("index.html", "x")], Rules::default());
    let live = next.sign(&key(1));
    let named = w.built(&d.id(), 9, None);
    for not in [live.clone(), Signed { signature: live.signature, ..d.clone() }, d.clone()] {
        let real = not == d;
        w.given.insert(d.id(), not);
        assert_eq!(w.sites.switch(SITE, &named.sign(&key(1)), &mut |_| if real { None } else { w.given.get(&d.id()).cloned() }), Taken::Missing(d.id()));
    }
    assert_eq!(w.get("/"), (200, "two".into()));
}

#[test]
fn any_device_of_the_member_deploys_and_a_lost_one_no_longer() {
    let mut w = World::new();
    w.deploy(1, &[("index.html", "one")], Rules::default());
    let next = w.next().sign(&key(2));
    w.sites.add(SITE, ANN, vec![public(1), public(2)]);
    assert_eq!(w.says(SITE, &next), Taken::Yes);
    w.sites.add(SITE, ANN, vec![public(1)]);
    let later = Live { number: 9, ..w.next() };
    assert_eq!(w.says(SITE, &later.sign(&key(2))), Taken::No, "a device taken off the account");
    assert_eq!(w.get("/"), (200, "one".into()));
    w.sites.add(SITE, [78; 32], vec![public(1)]);
    assert_eq!(w.get("/").0, 404, "another account's now");
}

#[test]
fn a_withdrawn_site_is_gone_and_its_old_records_do_not_bring_it_back() {
    let mut w = World::new();
    w.deploy(1, &[("index.html", "one")], Rules::default());
    let last = w.live.sign(&key(1));
    w.sites.withdraw(SITE, w.live.number - 1);
    assert_eq!(w.get("/").0, 200, "an older word");
    w.sites.withdraw(SITE, w.live.number + 1);
    assert_eq!(w.get("/").0, 404);
    assert_eq!(w.says(SITE, &last), Taken::No);
}

#[test]
fn paths_find_their_page_and_a_missing_script_is_not_a_page() {
    let mut w = World::new();
    let app = Rules { fallback: Some("index.html".into()), ..Rules::default() };
    w.deploy(1, &[("index.html", "home"), ("about.html", "about"), ("docs/index.html", "docs"), ("a b.txt", "space")], app);
    for (path, body) in [("/", "home"), ("/about", "about"), ("/about.html", "about"), ("/docs/", "docs"), ("/a%20b.txt", "space"), ("/some/route", "home")] {
        assert_eq!(w.get(path), (200, body.into()), "{path}");
    }
    let a = w.ask(HOST, "/docs?q=1", &[]);
    assert_eq!((a.status, header(&a, "location")), (308, Some("/docs/?q=1")));
    assert_eq!(w.get("/assets/gone.js").0, 404);
    for bad in ["/../index.html", "/%2e%2e/index.html", "//index.html", "/%2Fevil.example", "/a%00b", "/%ff"] {
        assert!(w.ask(HOST, bad, &[]).headers.iter().all(|(n, _)| n != "location"), "{bad}");
    }
    let mut w = World::new();
    w.deploy(1, &[("404.html", "lost")], Rules::default());
    assert_eq!(w.get("/x"), (404, "lost".into()));
}

#[test]
fn a_browser_asks_again_for_pages_and_keeps_hashed_files() {
    let mut w = World::new();
    let hashed = || Rules { hashed: vec!["_astro/".into()], ..Rules::default() };
    w.deploy(1, &[("index.html", "one"), ("_astro/a.1f.js", "old"), ("_astro/latest.json", "{}")], hashed());
    let a = w.ask(HOST, "/", &[]);
    assert_eq!(header(&a, "cache-control"), Some("public, max-age=0, must-revalidate"));
    let tag = header(&a, "etag").unwrap().to_string();
    assert_eq!(w.ask(HOST, "/", &[("if-none-match", &tag)]).status, 304);
    assert!(header(&w.ask(HOST, "/_astro/a.1f.js", &[]), "cache-control").unwrap().contains("immutable"));
    assert!(!header(&w.ask(HOST, "/_astro/latest.json", &[]), "cache-control").unwrap().contains("immutable"));
    // built again at another time with the same bytes: still the same
    let first = w.deploy(2, &[("index.html", "one"), ("_astro/b.2e.js", "new")], hashed());
    assert_eq!(w.ask(HOST, "/", &[("if-none-match", &tag)]).status, 304);
    // a page opened before the switch still finds its script
    assert_eq!(w.get("/_astro/a.1f.js"), (200, "old".into()));
    let gone = w.live.recent.iter().find(|d| **d != first).unwrap().clone();
    let forgotten = w.forget(&gone);
    assert_eq!(w.switch(forgotten), Taken::Yes);
    assert_eq!(w.get("/_astro/a.1f.js").0, 404, "unless it was forgotten");
}

#[test]
fn a_compressed_file_is_sent_only_to_who_reads_it() {
    let mut w = World::new();
    let page = "<p>hello</p>".repeat(500);
    w.deploy(1, &[("index.html", &page), ("a.txt", "short")], Rules::default());
    let small = |accept: &str, more: &[(&str, &str)]| {
        let a = w.ask(HOST, "/", &[&[("accept-encoding", accept)], more].concat());
        assert_eq!(header(&a, "vary"), Some("accept-encoding"));
        let len: usize = header(&a, "content-length").unwrap().parse().unwrap();
        (header(&a, "content-encoding").is_some(), len)
    };
    let (z, len) = small("br, gzip", &[]);
    assert!(z && len < 200);
    for accept in ["br", "gzip;q=0", ""] {
        assert_eq!(small(accept, &[]), (false, page.len()), "{accept}");
    }
    assert_eq!(small("gzip", &[("range", "bytes=0-9")]), (false, 10), "a part is of the plain file");
    let a = w.ask(HOST, "/a.txt", &[("accept-encoding", "gzip")]);
    assert_eq!((header(&a, "content-encoding"), header(&a, "vary")), (None, None));
}

struct Box1(World, std::cell::RefCell<Vec<Signed>>);

impl Host for Box1 {
    fn give(&self, _: &str, d: &Signed, _: &std::path::Path) -> Result<(), String> {
        self.1.borrow_mut().push(d.clone());
        Ok(())
    }
    fn show(&self, site: &str, live: &Signed) -> Result<Told, String> {
        Ok(match self.0.sites.switch(site, live, &mut |id| self.1.borrow().iter().find(|d| d.id() == id).cloned()) {
            Taken::Yes => Told::Yes,
            Taken::Missing(d) => Told::Missing(d),
            Taken::No => Told::No,
        })
    }
}

#[test]
fn a_host_is_given_only_what_it_lacks_and_an_older_word_ends() {
    let mut w = World::new();
    let old = w.deploy(1, &[("index.html", "one")], Rules::default());
    let new = w.stored.deployment(&[("index.html", "two")], Rules::default());
    let live = w.built(&new.id(), 2, None);
    let b = Box1(w, Default::default());
    let mut fetch = |id: &str| if id == new.id() { Ok((new.clone(), "".into())) } else { Err(format!("asked for {id}")) };
    for _ in 0..2 {
        bring(&b, &live, &live.sign(&key(1)), &mut fetch).unwrap();
    }
    assert_eq!(b.1.borrow().as_slice(), std::slice::from_ref(&new));
    assert_eq!(b.0.get("/"), (200, "two".into()));
    let before = Live { number: 1, production: Some(old), ..live };
    assert!(bring(&b, &before, &before.sign(&key(1)), &mut fetch).is_err());
}

#[test]
fn a_preview_has_its_own_address_and_is_not_searched() {
    let mut w = World::new();
    w.deploy(1, &[("index.html", "live")], Rules::default());
    let d = w.stored.deployment(&[("index.html", "proposed")], Rules::default());
    let shown = w.built(&d.id(), 2, Some(7));
    assert_eq!(w.switch(shown.clone()), Taken::Missing(d.id()));
    w.give(&d);
    assert_eq!(w.switch(shown), Taken::Yes);
    let a = w.ask("PR-7--blog--ann.sites.example:443", "/", &[]);
    assert_eq!((w.body(&a).as_str(), header(&a, "x-robots-tag")), ("proposed", Some("noindex")));
    assert_eq!(w.get("/"), (200, "live".into()));
    for other in ["pr-8--blog--ann.sites.example", "shop--ann.sites.example", "blog--ann.evil.example", "blog--ann.xsites.example", "sites.example"] {
        assert_eq!(w.ask(other, "/", &[]).status, 404, "{other}");
    }
    let closed = w.forget(&d.id());
    assert_eq!(w.switch(closed), Taken::Yes);
    assert_eq!(w.ask("pr-7--blog--ann.sites.example", "/", &[]).status, 404);
}

#[test]
fn a_box_with_nothing_yet_takes_a_site_of_many_previews_at_once() {
    let mut w = World::new();
    w.deploy(1, &[("index.html", "live")], Rules::default());
    for n in 2..30 {
        let d = w.stored.deployment(&[("index.html", &format!("page {n}"))], Rules::default());
        w.give(&d);
        w.built(&d.id(), n, Some(n as u32));
    }
    let next = w.next();
    assert_eq!(w.switch(next), Taken::Yes);
    assert_eq!(w.body(&w.ask("pr-29--blog--ann.sites.example", "/", &[])), "page 29");
    w.sites.keep_only(&["shop--ann".to_string()].into());
    assert_eq!(w.get("/").0, 404, "no longer given to this box");
}

#[test]
fn a_repository_sets_no_cookie_and_ends_no_header() {
    let h = |name: &str, value: &str| Rules { headers: vec![Header { on: "/*".into(), name: name.into(), value: value.into() }], ..Rules::default() };
    for (n, v) in [("Set-Cookie", "a=1; Domain=sites.example"), ("Clear-Site-Data", "\"cookies\""), ("alt-svc", "h3=\"evil:443\""), ("Refresh", "0;url=//evil"), ("x", "a\r\nset-cookie: b=1"), ("a b", "x"), ("", "x"), ("transfer-encoding", "chunked")] {
        assert!(!h(n, v).ok(), "{n}: {v}");
        let mut w = World::new();
        let d = w.stored.deployment(&[("index.html", "x")], h(n, v));
        w.give(&d);
        let next = w.built(&d.id(), 1, None);
        assert_eq!(w.switch(next), Taken::Missing(d.id()), "a box takes no such deployment, signed or not");
    }
    let mut w = World::new();
    w.deploy(1, &[("index.html", "x")], h("Cache-Control", "public, max-age=10"));
    let a = w.ask(HOST, "/", &[]);
    assert_eq!(a.headers.iter().filter(|(n, _)| n == "cache-control").count(), 1);
    assert_eq!(header(&a, "cache-control"), Some("public, max-age=10"));
    assert_eq!(header(&a, "cloudflare-cdn-cache-control"), None);
}

#[test]
fn the_edge_asks_again_within_seconds_whatever_a_site_says() {
    let twenty = Some("public, max-age=20");
    let none = Some("public, max-age=0");
    for (said, edge) in [
        ("public, max-age=31536000", twenty),
        ("max-age=1, S-MaxAge=\"9000\"", twenty),
        ("max-age=3600", twenty),
        // an old copy while it asks, or when no box answers
        ("max-age=5, stale-while-revalidate=86400", Some("public, max-age=5")),
        ("max-age=0, Stale-If-Error=86400", none),
        // no age: the edge would choose one
        ("public", none),
        ("max-age=soon", none),
        ("max-age=20", None),
        ("no-store", None),
        ("private, max-age=9000", None),
    ] {
        let mut w = World::new();
        w.deploy(1, &[("a.png", "x")], Rules { headers: vec![Header { on: "/*".into(), name: "Cache-Control".into(), value: said.into() }], ..Rules::default() });
        let a = w.ask(HOST, "/a.png", &[]);
        assert_eq!(header(&a, "cloudflare-cdn-cache-control"), edge, "{said}");
    }
    let hashed = Rules { hashed: vec!["_astro/".into()], ..Rules::default() };
    let mut w = World::new();
    w.deploy(1, &[("_astro/a.1f.js", "x"), ("index.html", "x")], hashed);
    let a = w.ask(HOST, "/_astro/a.1f.js", &[]);
    assert_eq!(header(&a, "cloudflare-cdn-cache-control"), twenty);
    assert_eq!(header(&w.ask(HOST, "/", &[]), "cloudflare-cdn-cache-control"), None, "a page is asked for each time");
    // the edge asks by the file's hash: a suspended site is never "unchanged"
    let tag = header(&a, "etag").unwrap().to_string();
    assert_eq!(w.ask(HOST, "/_astro/a.1f.js", &[("if-none-match", &tag)]).status, 304);
    w.sites.suspend([SITE.to_string()].into(), [].into());
    let gone = w.ask(HOST, "/_astro/a.1f.js", &[("if-none-match", &tag)]);
    assert_eq!((gone.status, header(&gone, "cache-control")), (451, Some("no-store")));
}

/// A member signs their own records: nothing in one may cost the box far more
/// than what it sends.
#[test]
fn a_file_in_needless_many_chunks_is_no_deployment() {
    let w = World::new();
    let d = w.stored.deployment(&[("index.html", &"x".repeat(1_000))], Rules::default());
    let mut d: Deployment = d.open(SITE, &public(1)).unwrap();
    let f = d.files.get_mut("index.html").unwrap();
    let one = Chunk { len: 1, ..f.chunks[0].clone() };
    f.chunks = vec![one; 1_000];
    assert!(!d.ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn over_http_a_byte_of_a_large_chunk_counts_as_the_chunk() {
    let mut w = World::new();
    w.deploy(1, &[("large.txt", &"0123456789abcdef".repeat(1 << 18))], Rules::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let app = router(Arc::new(w.sites), Arc::new(w.stored)).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await });
    // 4 MiB each: 32 are a visitor's share; twice that and one, as a window may end meanwhile
    let one = format!("GET /large.txt HTTP/1.1\r\nhost: {HOST}\r\nrange: bytes=0-0\r\n");
    let all = format!("{one}\r\n").repeat(64) + &one + "connection: close\r\n\r\n";
    let mut s = tokio::net::TcpStream::connect(at).await.unwrap();
    s.write_all(all.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    assert!(out.contains("HTTP/1.1 206") && out.contains("HTTP/1.1 429"), "a byte is not cheap for the box");
}

#[test]
fn a_redirect_leads_only_where_the_member_wrote() {
    let r = |from: &str, to: &str| Rules { redirects: vec![Redirect { from: from.into(), to: to.into(), permanent: false }], ..Rules::default() };
    for to in ["//evil.example", "/\\evil.example", "http://a.example/", "javascript:alert(1)", "https://good.example*", "https://", "https://a@evil.example/", "/a*b", "/a\r\nx: y"] {
        assert!(!r("/x/*", to).ok(), "{to}");
    }
    let mut w = World::new();
    w.deploy(1, &[("index.html", "x")], r("/old/*", "/*"));
    let to = |w: &World, p: &str| header(&w.ask(HOST, p, &[]), "location").map(String::from);
    assert_eq!(to(&w, "/old/a/b?c=1").as_deref(), Some("/a/b?c=1"));
    assert_eq!(to(&w, "/old//evil.example").as_deref(), Some("/evil.example"), "not to another host");
    assert_eq!(to(&w, "/old/\\evil.example").as_deref(), Some("/evil.example"));
    assert_eq!(to(&w, "/older"), None);
}

#[test]
fn a_suspended_site_or_file_is_not_served_and_is_again_once_it_no_longer_is() {
    let mut w = World::new();
    w.deploy(1, &[("index.html", "x"), ("kit.js", "phish")], Rules::default());
    let Body::Chunks(c) = w.ask(HOST, "/kit.js", &[]).body else { panic!() };
    w.sites.suspend([].into(), [c[0].0.hash.clone()].into());
    assert_eq!((w.get("/kit.js").0, w.get("/").0), (451, 200));
    w.sites.suspend([SITE.to_string()].into(), [].into());
    assert_eq!(w.get("/").0, 451);
    w.sites.suspend([].into(), [].into());
    assert_eq!((w.get("/kit.js").0, w.get("/").0), (200, 200));
}

#[test]
fn a_site_with_no_word_from_anyone_goes_on_being_served() {
    // nothing here has a time it runs out: an outage of Cloudflare's Workers
    // or of the member's devices takes no site down
    let mut w = World::new();
    w.deploy(1, &[("index.html", "one")], Rules::default());
    w.sites.add(SITE, ANN, vec![public(1)]);
    assert_eq!(w.get("/"), (200, "one".into()), "told of the site again");
}

#[tokio::test(flavor = "multi_thread")]
async fn over_http_an_altered_file_is_cut_off_and_never_sent() {
    let mut w = World::new();
    w.deploy(1, &[("index.html", "hello"), ("bad.txt", "right")], Rules::default());
    for v in w.stored.0.lock().unwrap().values_mut().filter(|v| **v == b"right") {
        *v = b"wrong".to_vec();
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let app = router(Arc::new(w.sites), Arc::new(w.stored)).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await });
    let get = |path: &'static str| async move {
        let mut s = tokio::net::TcpStream::connect(at).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nhost: {HOST}\r\nconnection: close\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out).await;
        String::from_utf8(out).unwrap()
    };
    let good = get("/").await;
    assert!(good.starts_with("HTTP/1.1 200") && good.ends_with("hello"), "{good}");
    assert!(!get("/bad.txt").await.contains("wrong"));
}

#[tokio::test(flavor = "multi_thread")]
async fn over_http_a_visitor_past_their_share_waits_and_the_next_one_does_not() {
    use commonty_sites::limits::VISITOR_REQUESTS;
    let mut w = World::new();
    w.deploy(1, &[("index.html", "hello")], Rules::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let app = router(Arc::new(w.sites), Arc::new(w.stored)).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await });
    // twice the share, so that a window ending meanwhile changes nothing
    let ask = |ip: &'static str, times: usize| async move {
        let one = format!("GET / HTTP/1.1\r\nhost: {HOST}\r\ncf-connecting-ip: {ip}\r\n\r\n").repeat(times - 1);
        let last = format!("GET / HTTP/1.1\r\nhost: {HOST}\r\ncf-connecting-ip: {ip}\r\nconnection: close\r\n\r\n");
        let mut s = tokio::net::TcpStream::connect(at).await.unwrap();
        let (mut r, mut t) = s.split();
        let mut out = Vec::new();
        let all = one + &last;
        let (sent, _) = tokio::join!(t.write_all(all.as_bytes()), r.read_to_end(&mut out));
        sent.unwrap();
        String::from_utf8(out).unwrap()
    };
    let many = ask("192.0.2.1", 2 * VISITOR_REQUESTS as usize + 1).await;
    assert!(many.starts_with("HTTP/1.1 200") && many.contains("HTTP/1.1 429") && many.contains("retry-after: 10"));
    assert!(ask("192.0.2.2", 1).await.starts_with("HTTP/1.1 200"));
}

#[test]
fn redirects_and_headers_are_read_from_the_built_folder_and_not_served() {
    let mut p = Pack::new(TUNNEL);
    let add = |p: &mut Pack, name: &str, text: &str| p.add(name, &mut text.as_bytes(), 1, &mut |_| Ok("k".into()));
    add(&mut p, "_redirects", "# moved\n/old/*  /new/:splat 301\n/shop https://shop.example/ # away\n\n/* /index.html 200\n").unwrap();
    add(&mut p, "_headers", "/fonts/*\n  Access-Control-Allow-Origin: *\n/a\n\tX-One: 1: 2\n").unwrap();
    assert!(p.files.is_empty());
    let site = Rules { fallback: Some("200.html".into()), hashed: vec!["assets/".into()], ..Rules::default() };
    let r = p.rules.clone().over(&site);
    assert!(r.ok() && r.never_changes("assets/a.js"));
    assert_eq!(r.fallback.as_deref(), Some("index.html"), "the repository's word before the framework's");
    assert_eq!(r.redirect("/old/a/b"), Some((308, "/new/a/b".into())));
    assert_eq!(r.redirect("/old//evil.example"), Some((308, "/new/evil.example".into())));
    assert_eq!(r.redirect("/shop"), Some((307, "https://shop.example/".into())));
    assert_eq!(r.headers("/fonts/x.woff2").collect::<Vec<_>>(), [("access-control-allow-origin".to_string(), "*".to_string())]);
    assert_eq!(r.headers("/a").collect::<Vec<_>>(), [("x-one".to_string(), "1: 2".to_string())]);

    for (name, text) in [
        ("_redirects", "/a /b\n/a //evil.example"),
        ("_redirects", "/a /b\n/x http://plain.example/"),
        ("_redirects", "/a /b\n/a/:id /b/:id"),
        ("_redirects", "/a /b\n/a /b 404"),
        ("_redirects", "/a /b\n/api/* https://api.example/:splat 200"),
        ("_redirects", "/a /b\n/only"),
        ("_headers", "/a\n  Set-Cookie: a=b"),
        ("_headers", "/a\n  no colon"),
        ("_headers", "/a\nhttps://x.example/y"),
    ] {
        let e = add(&mut Pack::new(TUNNEL), name, text).unwrap_err();
        assert!(e.starts_with(&format!("{name}, line 2: ")), "{text:?}: {e}");
    }
    assert!(add(&mut Pack::new(TUNNEL), "_headers", "  X-One: 1").is_err(), "a header of no path");
}

// a deployment opened on the member's device (preview.rs)

fn preview_asked(address: &str, host: &str, path: &str) -> Option<String> {
    use std::io::{Read, Write};
    let port: u16 = address.trim_end_matches('/').rsplit(':').next()?.parse().ok()?;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    write!(s, "GET {path} HTTP/1.1\r\nhost: {host}:{port}\r\nconnection: close\r\n\r\n").ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

fn previewed(unused: std::time::Duration, stands: Arc<std::sync::atomic::AtomicBool>) -> String {
    let stored = Stored::default();
    let cors = Header { on: "/*".into(), name: "Access-Control-Allow-Origin".into(), value: "*".into() };
    let rules = Rules { hashed: vec!["assets/".into()], headers: vec![cors], ..Rules::default() };
    let d = stored.deployment(&[("index.html", "a draft"), ("assets/a.js", "1")], rules);
    let d: Deployment = serde_json::from_slice(&d.bytes).unwrap();
    preview::open(d, Arc::new(stored), &[5; 32], unused, move || stands.load(std::sync::atomic::Ordering::Relaxed)).unwrap()
}

fn closes(address: &str, host: &str) {
    let began = std::time::Instant::now();
    while preview_asked(address, host, "/").is_some_and(|a| !a.is_empty()) {
        assert!(began.elapsed().as_secs() < 30, "still open");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn a_preview_answers_only_who_has_its_address_and_closes_when_the_app_locks() {
    let on = Arc::new(true.into());
    let address = previewed(preview::UNUSED, Arc::clone(&on));
    let host = address.strip_prefix("http://").unwrap().split(':').next().unwrap().to_string();
    assert!(host.starts_with("blog--ann.") && host.ends_with(".localhost") && host.len() == "blog--ann..localhost".len() + 32, "{host}");
    let a = preview_asked(&address, &host, "/").unwrap();
    assert!(a.starts_with("HTTP/1.1 200") && a.ends_with("a draft"), "{a}");
    // what the browser would keep, tell others or let them read
    for path in ["/", "/assets/a.js"] {
        let a = preview_asked(&address, &host, path).unwrap().to_ascii_lowercase();
        assert!(a.contains("cache-control: no-store") && !a.contains("immutable"), "{a}");
        assert!(a.contains("referrer-policy: same-origin") && a.contains("cross-origin-resource-policy: same-origin"), "{a}");
        assert!(!a.contains("access-control-"), "{a}");
    }
    // who only found the port
    for guess in ["127.0.0.1", "localhost", "blog--ann.localhost", "blog--ann.sites.example", &format!("blog--ann.{}.localhost", "0".repeat(32))] {
        let a = preview_asked(&address, guess, "/").unwrap();
        assert!(a.starts_with("HTTP/1.1 404") && !a.contains("a draft"), "{guess}: {a}");
    }
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    closes(&address, &host);
}

#[test]
fn a_preview_nobody_looks_at_closes() {
    closes(&previewed(std::time::Duration::from_millis(1), Arc::new(true.into())), "nobody");
}

#[test]
fn a_site_is_built_again_as_often_as_said_and_the_rest_of_its_workflow_stays() {
    use commonty_sites::build::{self, Every};
    let plan = commonty_sites::detect::detect(&["index.html"], |_| None).unwrap();
    let first = build::workflow(&plan, "main").unwrap();
    let day = Every::Day.cron("blog--ann").unwrap();
    let two = build::with_schedule(&first, Some(&day)).unwrap();
    assert!(two.contains(&format!("on:\n  # Built again without a push, kept by the Site tab\n  schedule:\n    - cron: '{day}'\n")), "{two}");
    let hour = Every::Hour.cron("blog--ann").unwrap();
    let three = build::with_schedule(&two.replace("name: ", "# mine\nname: "), Some(&hour)).unwrap();
    assert!(three.contains("# mine") && three.contains(&hour) && !three.contains(&day), "{three}");
    assert_eq!(build::with_schedule(&two, None).unwrap(), first);
    assert_eq!(build::with_schedule("jobs: {}\n", Some(&day)), None);
    assert_eq!(Every::Never.cron("blog--ann"), None);
    assert_ne!(Every::Day.cron("blog--ann"), Every::Day.cron("shop--ann"), "not all in one minute");
}
