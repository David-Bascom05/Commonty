// Packages in storage, served to stock clients (docs/design/ci.md, Packages)
use commonty_git::record::hex;
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

struct World {
    tmp: tempfile::TempDir,
    path: String,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut path = std::env::var("PATH").unwrap_or_default();
        if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
            path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
        }
        std::fs::create_dir_all(tmp.path().join("home")).unwrap();
        std::fs::create_dir_all(tmp.path().join("anon")).unwrap();
        World { tmp, path }
    }
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    // a device, or "anon": someone with stock git and git-lfs and no account
    fn run(&self, device: &str, cwd: &Path, args: &[&str]) -> Output {
        println!("{device}: {args:?}");
        let home = if device == "anon" { self.p("anon") } else { self.p("home") };
        let mut c = Command::new(args[0]);
        c.args(&args[1..])
            .current_dir(cwd)
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org");
        if device != "anon" {
            c.env("COMMONTY_AGENT", commonty_git_testing::agent_for(&self.p(device), "ann"));
        }
        c.output().unwrap()
    }
    fn ok(&self, device: &str, cwd: &Path, args: &[&str]) -> String {
        let o = self.run(device, cwd, args);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{args:?} failed: {err}");
        String::from_utf8_lossy(&o.stdout).into_owned() + &err
    }
}

// bytes no compressor shrinks
#[allow(dead_code)]
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

// whether any file under the boxes holds `needle`
fn boxes_hold(w: &World, needle: &[u8]) -> bool {
    let mut all = Vec::new();
    for b in ["box1", "box2"] {
        files(&w.p(b), &mut all);
    }
    all.iter().any(|f| {
        let bytes = std::fs::read(f).unwrap_or_default();
        bytes.windows(needle.len()).any(|x| x == needle)
    })
}

fn place_of(path: &Path) -> u64 {
    let p = std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned();
    u64::from_le_bytes(blake3::hash(p.as_bytes()).as_bytes()[..8].try_into().unwrap())
}

fn devices(w: &World) -> [u8; 32] {
    let (mut c, _) = Client::init(&w.p("laptop"), "laptop").unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    let owner = c.owner();
    drop(c);
    let b1 = w.p("box1");
    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&b1).unwrap());
    let rec = BoxRec {
        place: place_of(&b1),
        path: std::fs::canonicalize(&b1).unwrap().to_string_lossy().into_owned(),
        region: "r0".into(),
        home: "h0".into(),
        name: "box1".into(),
    };
    let code = request_join(&w.p("desktop"), "desktop", store.clone(), &rec).unwrap();
    Client::open(&w.p("laptop")).unwrap().approve(&code).unwrap();
    let (mut c, _) = finish_join(&w.p("desktop"), store).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    Client::open(&w.p("laptop")).unwrap().sync().unwrap();
    owner
}

// the box's address first, which its answers name, then the box
fn listen() -> (std::net::TcpListener, String) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    (l, format!("http://{addr}"))
}

fn serve(l: std::net::TcpListener, shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            axum::serve(l, commonty_git_box::http::router(shared)).await.unwrap();
        });
    });
}


fn get(url: &str) -> (u16, Vec<u8>) {
    let r = ureq::get(url).config().http_status_as_error(false).build().call().unwrap();
    let code = r.status().as_u16();
    (code, r.into_body().read_to_vec().unwrap())
}

fn fresh(c: &mut Client) -> commonty_git::repo::Fresh {
    commonty_git::repo::Fresh::sync(c, 0)
}

// a stock client, as anyone runs it: no account, its own home
fn stock(w: &World, cwd: &Path, args: &[&str]) -> String {
    println!("stock: {args:?}");
    let home = w.p("anon");
    let rustup = std::env::var_os("RUSTUP_HOME").map_or_else(|| Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".rustup"), Into::into);
    let o = Command::new(args[0])
        .args(&args[1..])
        .current_dir(cwd)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env("CARGO_HOME", home.join(".cargo"))
        .env("npm_config_cache", home.join(".npm"))
        .env("npm_config_update_notifier", "false")
        .env("PIP_NO_CACHE_DIR", "1")
        // skopeo's logins in its own home, never the machine's
        // (/run/containers/<uid>/auth.json, unreadable on a CI runner)
        .env("REGISTRY_AUTH_FILE", home.join("auth.json"))
        .env("PIP_DISABLE_PIP_VERSION_CHECK", "1")
        .env("RUSTUP_TOOLCHAIN", std::env::var("RUSTUP_TOOLCHAIN").unwrap_or_default())
        // the machine's toolchain: with none in sight rustup downloads one into
        // this home, and pip, which gives `rustc --version` half a second, kills
        // it halfway
        .env("RUSTUP_HOME", rustup)
        .output()
        .unwrap_or_else(|e| panic!("{}: {e}", args[0]));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{args:?} failed: {}\n{err}", String::from_utf8_lossy(&o.stdout));
    assert!(!home.join(".rustup").exists(), "{args:?} downloaded a toolchain");
    String::from_utf8_lossy(&o.stdout).into_owned() + &err
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn sha(b: &[u8]) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(b))
}

// an OCI image layout as a tar, as `skopeo copy ... oci-archive:` writes
// one: a layer holding /hello.txt, its config, its manifest, tagged
fn image(at: &Path, tag: &str, text: &[u8]) -> String {
    let mut layer = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(text.len() as u64);
    h.set_mode(0o644);
    h.set_cksum();
    layer.append_data(&mut h, "hello.txt", text).unwrap();
    let layer = layer.into_inner().unwrap();
    let config = br#"{"architecture":"amd64","os":"linux","rootfs":{"type":"layers","diff_ids":["sha256:LAYER"]},"config":{}}"#
        .to_vec();
    let config = String::from_utf8(config).unwrap().replace("LAYER", &sha(&layer)).into_bytes();
    let manifest = serde_json::json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "config": { "mediaType": "application/vnd.oci.image.config.v1+json", "digest": format!("sha256:{}", sha(&config)), "size": config.len() },
        "layers": [{ "mediaType": "application/vnd.oci.image.layer.v1.tar", "digest": format!("sha256:{}", sha(&layer)), "size": layer.len() }],
    })
    .to_string()
    .into_bytes();
    let index = serde_json::json!({
        "schemaVersion": 2,
        "manifests": [{ "mediaType": "application/vnd.oci.image.manifest.v1+json", "digest": format!("sha256:{}", sha(&manifest)),
            "size": manifest.len(), "annotations": { "org.opencontainers.image.ref.name": tag } }],
    })
    .to_string();
    let mut t = tar::Builder::new(std::fs::File::create(at).unwrap());
    let mut add = |name: &str, b: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_size(b.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        t.append_data(&mut h, name, b).unwrap();
    };
    add("oci-layout", br#"{"imageLayoutVersion":"1.0.0"}"#);
    add("index.json", index.as_bytes());
    for b in [&layer, &config, &manifest] {
        add(&format!("blobs/sha256/{}", sha(b)), b);
    }
    t.finish().unwrap();
    format!("sha256:{}", sha(&manifest))
}

// Each kind published from the device into a public repository, its files
// on every box and served there to stock npm, pip, cargo and skopeo; a
// version once published stays as it is; deleted, its files leave the
// boxes; private, encrypted and following the repository, renamed too.
#[test]
fn packages_in_storage() {
    use commonty_git::packages::{self, Options};
    let w = World::new();
    let owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();

    // made by the stock tools: npm pack, a wheel, cargo package
    let npm_dir = w.p("npm");
    write(&npm_dir.join("package.json"), r#"{"name":"@ann/hello","version":"1.0.0","main":"index.js"}"#);
    write(&npm_dir.join("index.js"), "module.exports = 'hello from npm';\n");
    stock(&w, &npm_dir, &["npm", "pack", "--silent"]);
    let tgz = npm_dir.join("ann-hello-1.0.0.tgz");
    let wheel = w.p("hello_py-1.0-py3-none-any.whl");
    let script = format!(
        "import zipfile\nz = zipfile.ZipFile({:?}, 'w')\nz.writestr('hello_py/__init__.py', 'GREETING = \"hello from pip\"\\n')\nz.writestr('hello_py-1.0.dist-info/METADATA', 'Metadata-Version: 2.1\\nName: hello-py\\nVersion: 1.0\\n')\nz.writestr('hello_py-1.0.dist-info/WHEEL', 'Wheel-Version: 1.0\\nGenerator: test\\nRoot-Is-Purelib: true\\nTag: py3-none-any\\n')\nz.writestr('hello_py-1.0.dist-info/RECORD', '')\nz.close()\n",
        wheel.to_str().unwrap()
    );
    stock(&w, w.tmp.path(), &["python3", "-c", &script]);
    let crate_dir = w.p("hello-crate");
    write(
        &crate_dir.join("Cargo.toml"),
        "[package]\nname = \"hello-crate\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlicense = \"MIT\"\ndescription = \"hi\"\n\n[features]\nloud = []\n",
    );
    write(&crate_dir.join("src/lib.rs"), "pub const GREETING: &str = \"hello from cargo\";\n");
    stock(&w, &crate_dir, &["cargo", "package", "--no-verify", "--allow-dirty", "--offline"]);
    let krate = crate_dir.join("target/package/hello-crate-0.1.0.crate");
    let archive = w.p("image.tar");
    let manifest_digest = image(&archive, "1.0", b"hello from an image\n");

    let mut c = Client::open(&w.p("laptop")).unwrap();
    let none = Options::default();
    let f = fresh(&mut c);
    let p = packages::publish(&mut c, "tool", "npm", &tgz, &none, 100, &f).unwrap();
    assert_eq!((p.name.as_str(), p.version.as_str()), ("@ann/hello", "1.0.0"));
    let f = fresh(&mut c);
    assert!(packages::publish(&mut c, "tool", "npm", &tgz, &none, 101, &f).is_err(), "a version never changes");
    let f = fresh(&mut c);
    let p = packages::publish(&mut c, "tool", "pypi", &wheel, &none, 102, &f).unwrap();
    assert_eq!(p.name, "hello-py");
    let f = fresh(&mut c);
    let p = packages::publish(&mut c, "tool", "cargo", &krate, &none, 103, &f).unwrap();
    assert_eq!(p.meta["features"]["loud"], serde_json::json!([]));
    let img = Options { name: Some("hello".into()), ..Options::default() };
    let f = fresh(&mut c);
    let p = packages::publish(&mut c, "tool", "oci", &archive, &img, 104, &f).unwrap();
    assert_eq!(p.version, "1.0");
    assert_eq!(packages::list(&mut c, "tool").unwrap().len(), 4);
    let back = w.p("back.bin");
    packages::file(&mut c, "tool", "cargo", "hello-crate", "0.1.0", "hello-crate-0.1.0.crate", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), std::fs::read(&krate).unwrap());
    drop(c);

    // a box serves them to anyone
    let names = w.p("names");
    std::fs::write(&names, format!("ann {}\n", hex(&owner))).unwrap();
    let (l, site) = listen();
    let shared = Arc::new(Shared::new(&w.p("state"), &site));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    serve(l, shared.clone());
    let (code, b) = get(&format!("{site}/api/v1/repos/ann/tool/packages"));
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(v["packages"].as_array().unwrap().len(), 4, "{v}");

    let use_npm = w.p("use-npm");
    write(&use_npm.join(".npmrc"), &format!("@ann:registry={site}/api/packages/ann/tool/npm/\n"));
    write(&use_npm.join("package.json"), r#"{"name":"use","version":"0.0.0","private":true}"#);
    stock(&w, &use_npm, &["npm", "install", "--no-audit", "--no-fund", "@ann/hello@1.0.0"]);
    assert!(std::fs::read_to_string(use_npm.join("node_modules/@ann/hello/index.js")).unwrap().contains("hello from npm"));

    let use_pip = w.p("use-pip");
    let host = site.trim_start_matches("http://").split(':').next().unwrap().to_string();
    stock(&w, w.tmp.path(), &[
        "python3", "-m", "pip", "install", "--no-deps", "--target", use_pip.to_str().unwrap(),
        "--index-url", &format!("{site}/api/packages/ann/tool/pypi/simple/"), "--trusted-host", &host, "hello-py==1.0",
    ]);
    assert!(std::fs::read_to_string(use_pip.join("hello_py/__init__.py")).unwrap().contains("hello from pip"));

    let use_cargo = w.p("use-cargo");
    write(&use_cargo.join("Cargo.toml"), "[package]\nname = \"use\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nhello-crate = { version = \"0.1\", registry = \"ann\" }\n");
    write(&use_cargo.join("src/lib.rs"), "");
    write(&use_cargo.join(".cargo/config.toml"), &format!("[registries.ann]\nindex = \"sparse+{site}/api/packages/ann/tool/cargo/\"\n"));
    stock(&w, &use_cargo, &["cargo", "fetch"]);
    let lock = std::fs::read_to_string(use_cargo.join("Cargo.lock")).unwrap();
    assert!(lock.contains("hello-crate"), "{lock}");

    let port = site.rsplit(':').next().unwrap();
    let pulled = w.p("pulled");
    stock(&w, w.tmp.path(), &[
        "skopeo", "--insecure-policy", "copy", "--preserve-digests", "--src-tls-verify=false",
        &format!("docker://127.0.0.1:{port}/ann/tool/hello:1.0"), &format!("oci:{}:1.0", pulled.display()),
    ]);
    let idx = std::fs::read_to_string(pulled.join("index.json")).unwrap();
    assert!(idx.contains(&manifest_digest), "{idx}");
    let (code, _) = get(&format!("{site}/v2/ann/tool/hello/manifests/{manifest_digest}"));
    assert_eq!(code, 200);
    assert_eq!(get(&format!("{site}/v2/ann/tool/nothing/manifests/1.0")).0, 404);

    // deleted: the version's file leaves the boxes, the others stay
    let payload = std::fs::read(&krate).unwrap();
    assert!(boxes_hold(&w, &payload[payload.len() - 64..]));
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    packages::delete(&mut c, "tool", "cargo", "hello-crate", "0.1.0", &f).unwrap();
    assert!(!boxes_hold(&w, &payload[payload.len() - 64..]));
    assert_eq!(packages::list(&mut c, "tool").unwrap().len(), 3);
    drop(c);
    s.scan();
    assert_eq!(get(&format!("{site}/api/packages/ann/tool/cargo/he/ll/hello-crate")).0, 404);

    // private: they go with the repository, encrypted, and are no longer served
    let npm_bytes = std::fs::read(&tgz).unwrap();
    assert!(boxes_hold(&w, &npm_bytes[npm_bytes.len() - 64..]));
    commonty_git_testing::command(&w.p("laptop"), "ann", &["private", "tool"]).unwrap();
    assert!(!boxes_hold(&w, &npm_bytes[npm_bytes.len() - 64..]));
    s.scan();
    assert_eq!(get(&format!("{site}/api/packages/ann/tool/npm/@ann%2fhello")).0, 404);
    let mut c = Client::open(&w.p("laptop")).unwrap();
    packages::file(&mut c, "tool", "npm", "@ann/hello", "1.0.0", "hello-1.0.0.tgz", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), npm_bytes);

    // renamed: they follow under the new name
    let f = fresh(&mut c);
    commonty_git::repo::rename(&mut c, "tool", "tools", &f).unwrap();
    assert_eq!(packages::list(&mut c, "tools").unwrap().len(), 3);
    packages::file(&mut c, "tools", "pypi", "hello-py", "1.0", "hello_py-1.0-py3-none-any.whl", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), std::fs::read(&wheel).unwrap());
}
