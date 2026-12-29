//! commonty-test-site <folder> <address> [plain]: the folder as the site
//! `page--test` under `test`, packed, signed and served by the same code as a
//! member's. `plain` leaves out the files compressed ahead, to compare.
//! `server=<archive> <settings.json>`: with a server, started where the
//! settings say, as a box's program is told (os/services/sites).
use commonty_sites::bundle::{Bundle, Writer};
use commonty_sites::pack::Pack;
use commonty_sites::record::{Build, Choice, Deployment, Live, Record, Server, Start};
use commonty_sites::rules::Rules;
use commonty_sites::serve::{router, Sites, Taken};
use commonty_sites::way::TUNNEL;
use commonty_sites_box::asked::{self, Servers};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SITE: &str = "page--test";

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { files(&p, out) } else { out.push(p) }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, address, rest @ ..] = &args[..] else { panic!("commonty-test-site <folder> <address> [plain]") };
    let bundle = std::env::temp_dir().join(format!("commonty-test-site-{}", std::process::id()));
    let mut to = Writer::new(std::fs::File::create(&bundle).unwrap());
    let (mut pack, mut all) = (Pack::new(TUNNEL), Vec::new());
    files(Path::new(folder), &mut all);
    for f in all {
        let name = f.strip_prefix(folder).unwrap().to_str().unwrap();
        pack.add(name, &mut std::fs::File::open(&f).unwrap(), 1, &mut |b| to.put(b)).unwrap();
    }
    let at = rest.iter().position(|a| a.starts_with("server="));
    let server = at.map(|n| {
        pack.add_server(&mut std::fs::File::open(&rest[n]["server=".len()..]).unwrap(), 1, &mut |b| to.put(b)).unwrap();
        let start = Start { folder: "web app".into(), command: "WORD=site npm start".into() };
        let servers: Servers = serde_json::from_slice(&std::fs::read(&rest[n + 1]).unwrap()).unwrap();
        (Server { archive: pack.server.take().unwrap(), start }, servers)
    });
    let (server, servers) = server.unzip();
    to.finish().unwrap();
    if rest.iter().any(|a| a == "plain") {
        pack.gzip.clear();
    }
    let key = ed25519_dalek::SigningKey::from_bytes(&[1; 32]);
    let rules = Rules { hashed: vec!["assets/".into()], ..Rules::default() };
    let d = Deployment { site: SITE.into(), commit: String::new(), branch: String::new(), pull: None, built: 1, rules, files: pack.files, gzip: pack.gzip, server };
    let d = d.sign(&key);
    let live = Live::of(SITE, 1, &Choice::default(), &[Build { id: d.id(), turn: 1, pull: None }]);
    let sites = Sites::new("test");
    sites.add(SITE, [1; 32], vec![key.verifying_key().to_bytes()]);
    assert_eq!(sites.switch(SITE, &live.sign(&key), &mut |_| Some(d.clone())), Taken::Yes);
    let (sites, chunks) = (Arc::new(sites), Arc::new(Bundle::open(&bundle).unwrap()));
    let app = match servers {
        Some(s) => asked::router(sites, chunks, s),
        None => router(sites, chunks),
    };
    std::fs::remove_file(&bundle).unwrap();
    let listener = tokio::net::TcpListener::bind(address).await.unwrap();
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
}

#[test]
fn its_site_has_a_name_a_site_may_have() {
    assert!(commonty_sites::record::site_ok(SITE));
}
