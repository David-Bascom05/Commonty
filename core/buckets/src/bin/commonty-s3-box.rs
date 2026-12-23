//! A box's own bucket (commonty_buckets::kept): `key` makes the limited key a
//! writer signs with, `keys` lists them, `stop` ends one, `serve` serves on
//! loopback, behind the box's tunnel. After `key` or `stop`, start the
//! service again: a running one holds the keys it started with.

use commonty_buckets::kept::{self, id_of, Open};
use commonty_buckets::local::May;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage:
  commonty-s3-box key <state-dir> <bucket> <name> <days> <most-bytes>
  commonty-s3-box keys <state-dir>
  commonty-s3-box stop <state-dir> <key-id>
  commonty-s3-box serve <state-dir> <port> [<open-bucket> <month-bytes>]";

/// Downloads of the open bucket under way at once.
const AT_ONCE: usize = 32;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn number<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("{s} is not a number"))
}

fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["key", dir, bucket, name, days, most] => {
            let kept = kept::open(Path::new(dir))?;
            let local = &kept.local;
            if !local.buckets().iter().any(|(n, _)| n == bucket) {
                local.add_bucket(bucket, id_of(bucket))?;
            }
            let made = local.make_key(name, bucket, "", May::Everything, number::<u64>(days)?.saturating_mul(86_400), number(most)?, now())?;
            // the one time the secret is shown: to the person who sets it
            println!("AWS_ACCESS_KEY_ID={}\nAWS_SECRET_ACCESS_KEY={}", made.id, made.secret);
            Ok(())
        }
        ["keys", dir] => {
            for key in kept::open(Path::new(dir))?.local.keys() {
                println!("{}\t{}\t{}\tends {}", key.id, key.name, key.bucket.unwrap_or_default(), commonty_buckets::sigv4::amz_date(key.ends));
            }
            Ok(())
        }
        ["stop", dir, id] => kept::open(Path::new(dir))?.local.stop_key(id, now()),
        ["serve", dir, port, rest @ ..] => {
            let open = match rest {
                [] => None,
                [bucket, month] => Some(Open { bucket: bucket.to_string(), month_bytes: number(month)?, at_once: AT_ONCE }),
                _ => return Err(USAGE.into()),
            };
            let app = kept::open(Path::new(dir))?.router(open);
            let said = |e: std::io::Error| e.to_string();
            let runtime = tokio::runtime::Builder::new_multi_thread().enable_io().build().map_err(said)?;
            runtime.block_on(async {
                let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, number(port)?)).await.map_err(said)?;
                axum::serve(listener, app).await.map_err(said)
            })
        }
        _ => Err(USAGE.into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
