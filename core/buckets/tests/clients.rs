//! Real S3 programs against the server on loopback: the AWS CLI, rclone and
//! restic. They must be on PATH, so these are ignored unless asked for:
//! `cargo test -p commonty-buckets --test clients -- --ignored`
//! (core/buckets/package.nix brings the programs). s3fs needs FUSE and runs on
//! the laptop.

mod common;

use commonty_buckets::http::router;
use common::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Run {
    key: Key,
    port: u16,
    dir: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
}

fn start() -> Run {
    let t = Test::new();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let key = t.everything(now);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = router(t.server.clone());
    runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });
    Run { key, port, dir: tempfile::tempdir().unwrap(), _runtime: runtime }
}

impl Run {
    fn run(&self, program: &str, args: &[&str]) -> String {
        let endpoint = format!("http://127.0.0.1:{}", self.port);
        let out = Command::new(program)
            .args(args)
            .current_dir(self.dir.path())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.dir.path())
            .env("AWS_ACCESS_KEY_ID", &self.key.id)
            .env("AWS_SECRET_ACCESS_KEY", &self.key.secret)
            .env("AWS_DEFAULT_REGION", "us-east-1")
            .env("AWS_EC2_METADATA_DISABLED", "true")
            .env("AWS_ENDPOINT_URL", &endpoint)
            .env("RCLONE_CONFIG_T_TYPE", "s3")
            .env("RCLONE_CONFIG_T_PROVIDER", "Other")
            .env("RCLONE_CONFIG_T_ENDPOINT", &endpoint)
            .env("RCLONE_CONFIG_T_ENV_AUTH", "true")
            .env("RESTIC_REPOSITORY", format!("s3:{endpoint}/docs/restic"))
            .env("RESTIC_PASSWORD", "a test password")
            .output()
            .unwrap_or_else(|e| panic!("{program} must be on PATH: {e}"));
        assert!(
            out.status.success(),
            "{program} {args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Bytes that do not repeat, so a part out of place shows.
    fn file(&self, name: &str, len: usize) -> Vec<u8> {
        let mut x = 0x2545_f491_4f6c_dd1du64 ^ len as u64;
        let data: Vec<u8> = (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &data).unwrap();
        data
    }

    fn read(&self, name: impl AsRef<Path>) -> Vec<u8> {
        std::fs::read(self.dir.path().join(name)).unwrap()
    }
}

#[test]
#[ignore = "needs the AWS CLI on PATH"]
fn the_aws_cli() {
    let r = start();
    let big = r.file("big", 20 << 20);
    r.file("tree/a b+c.txt", 100);
    r.file("tree/sub/é", 7);
    r.run("aws", &["s3", "cp", "big", "s3://docs/big"]);
    r.run("aws", &["s3", "cp", "s3://docs/big", "back"]);
    assert_eq!(r.read("back"), big, "multipart up, ranges down");
    r.run("aws", &["s3", "cp", "s3://docs/big", "s3://docs/copy"]);
    r.run("aws", &["s3", "cp", "s3://docs/copy", "back2"]);
    assert_eq!(r.read("back2"), big, "multipart copy");
    r.run("aws", &["s3", "sync", "tree", "s3://docs/tree"]);
    let listed = r.run("aws", &["s3", "ls", "--recursive", "s3://docs/tree/"]);
    assert!(listed.contains("tree/a b+c.txt") && listed.contains("tree/sub/é"), "{listed}");
    assert!(r.run("aws", &["s3", "ls"]).contains("docs"));
    r.run("aws", &["s3api", "get-object", "--bucket", "docs", "--key", "big", "--range", "bytes=5-9", "piece"]);
    assert_eq!(r.read("piece"), big[5..10]);
    r.run("aws", &["s3api", "head-object", "--bucket", "docs", "--key", "tree/sub/é"]);

    let url = r.run("aws", &["s3", "presign", "s3://docs/tree/a b+c.txt", "--expires-in", "60"]);
    let path = url.trim().split_once(&format!(":{}", r.port)).unwrap().1.to_string();
    let get = |path: &str| {
        let mut s = TcpStream::connect(("127.0.0.1", r.port)).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n", r.port).unwrap();
        let mut answer = Vec::new();
        s.read_to_end(&mut answer).unwrap();
        answer
    };
    assert!(get(&path).ends_with(&r.read("tree/a b+c.txt")), "a presigned link");
    assert!(get(&path.replace("a%20b", "x%20b")).starts_with(b"HTTP/1.1 403"), "only for what it was made for");

    r.run("aws", &["s3", "rm", "--recursive", "s3://docs/tree"]);
    // `aws s3 ls` exits 1 on an empty listing
    let left = r.run("aws", &["s3api", "list-objects-v2", "--bucket", "docs", "--prefix", "tree/"]);
    assert!(!left.contains("\"Key\""), "{left}");
}

#[test]
#[ignore = "needs rclone on PATH"]
fn rclone() {
    let r = start();
    r.file("tree/big", 12 << 20);
    for i in 0..50 {
        r.file(&format!("tree/many/{i}"), 100 + i);
    }
    r.run("rclone", &["copy", "tree", "t:docs/r", "--s3-upload-cutoff", "6M", "--s3-chunk-size", "5M"]);
    r.run("rclone", &["check", "--download", "tree", "t:docs/r"]);
    std::fs::remove_file(r.dir.path().join("tree/many/7")).unwrap();
    r.run("rclone", &["sync", "tree", "t:docs/r"]);
    r.run("rclone", &["check", "tree", "t:docs/r"]);
    r.run("rclone", &["moveto", "t:docs/r/many/8", "t:docs/r/moved"]);
    r.run("rclone", &["copyto", "t:docs/r/moved", "moved"]);
    assert_eq!(r.read("moved"), r.read("tree/many/8"));
}

#[test]
#[ignore = "needs restic on PATH"]
fn restic() {
    let r = start();
    let data = r.file("work/data", 30 << 20);
    r.file("work/small", 10);
    r.run("restic", &["init"]);
    r.run("restic", &["backup", "work"]);
    r.run("restic", &["check", "--read-data"]);
    r.run("restic", &["restore", "latest", "--target", "out"]);
    assert_eq!(r.read("out/work/data"), data);
    r.run("restic", &["forget", "--keep-last", "1", "--prune"]);
    r.run("restic", &["check"]);
}
