//! put, get, list and delete by age against an S3 address
//! (commonty_buckets::client). The address and the key come from the
//! environment, as other S3 programs take them, never from the command line.

use commonty_buckets::client::{Remote, Want};
use std::path::Path;
use std::time::Duration;

const USAGE: &str = "usage:
  commonty-s3 put <bucket/name> <file>
  commonty-s3 get <bucket/name> <file> [--sha256 HEX] [--connect SECONDS]
                  [--floor BYTES_A_SECOND] [--max SECONDS]
  commonty-s3 list <bucket[/prefix]>
  commonty-s3 delete <bucket[/prefix]> [--older-days N] [--keep-bytes N]
AWS_ENDPOINT_URL names the address; AWS_ACCESS_KEY_ID and
AWS_SECRET_ACCESS_KEY the key (without them requests are not signed).";

fn flag(args: &mut Vec<String>, name: &str) -> Result<Option<String>, String> {
    let Some(at) = args.iter().position(|a| a == name) else { return Ok(None) };
    if at + 1 >= args.len() {
        return Err(format!("{name} needs a value"));
    }
    let value = args.remove(at + 1);
    args.remove(at);
    Ok(Some(value))
}

fn number(args: &mut Vec<String>, name: &str) -> Result<Option<u64>, String> {
    flag(args, name)?.map(|v| v.parse().map_err(|_| format!("{name} takes a number"))).transpose()
}

fn run(mut args: Vec<String>) -> Result<(), String> {
    let mut want = Want { sha256: flag(&mut args, "--sha256")?, ..Want::default() };
    if let Some(s) = number(&mut args, "--connect")? {
        want.connect = Duration::from_secs(s);
    }
    if let Some(b) = number(&mut args, "--floor")? {
        want.floor = b;
    }
    if let Some(s) = number(&mut args, "--max")? {
        want.max = Duration::from_secs(s);
    }
    let older = number(&mut args, "--older-days")?.map(|d| Duration::from_secs(d * 86_400));
    let keep = number(&mut args, "--keep-bytes")?;

    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let endpoint = set("AWS_ENDPOINT_URL").ok_or("AWS_ENDPOINT_URL is not set")?;
    let key = set("AWS_ACCESS_KEY_ID").zip(set("AWS_SECRET_ACCESS_KEY"));
    let remote = Remote::new(&endpoint, key)?;

    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let name = |at: &str| at.split_once('/').filter(|(b, n)| !b.is_empty() && !n.is_empty()).map(|(b, n)| (b.to_string(), n.to_string())).ok_or("name a file as bucket/name");
    let under = |at: &str| {
        let (b, p) = at.split_once('/').unwrap_or((at, ""));
        (b.to_string(), p.to_string())
    };
    match words.as_slice() {
        ["put", at, file] => {
            let (bucket, key) = name(at)?;
            remote.put(&bucket, &key, Path::new(file))
        }
        ["get", at, file] => {
            let (bucket, key) = name(at)?;
            remote.get(&bucket, &key, Path::new(file), &want).map(drop)
        }
        ["list", at] => {
            let (bucket, prefix) = under(at);
            for one in remote.list(&bucket, &prefix)? {
                println!("{}\t{}\t{}", one.size, commonty_buckets::sigv4::amz_date(one.modified), one.key);
            }
            Ok(())
        }
        ["delete", at] => {
            // naming neither would empty the bucket
            if older.is_none() && keep.is_none() {
                return Err("say --older-days or --keep-bytes".into());
            }
            let (bucket, prefix) = under(at);
            for key in remote.prune(&bucket, &prefix, older, keep)? {
                println!("deleted {key}");
            }
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() {
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
