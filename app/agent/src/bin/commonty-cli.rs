// `commonty`, the member's command (docs/design/agent.md): Git, Files and
// Mail through the Commonty app, which must be running with Developer
// settings on. Installed on PATH as `commonty` by the app.
use commonty_agent::client::Client;
use commonty_agent::proto::{Request, Service};
use serde_json::Value;
use std::io::{Read, Write};
use std::process::ExitCode;

const USAGE: &str = "commonty git list
commonty git public <repo>
commonty git private <repo> [--lose-missing]
commonty git describe <repo> [--description <text>] [--topics a,b] [--default-branch <branch>]
commonty git delete <repo>
commonty git runs <repo>
commonty git run-output <repo> <run> [<output>]   (the log, unless named; to standard output)
commonty git run-delete <repo> <run>
commonty files list [<folder>]
commonty files get <name> [<file> | -]
commonty files put <file> [<name>]
commonty files delete <name>
commonty mail list [--unread] [--sent] [--spam] [--label <label>] [--search <text>] [--limit <n>]
commonty mail read <id>
commonty mail send --to <member> --subject <subject> [--confirm <username>]   (the text on standard input)";

// what another member wrote, made safe for a terminal: no escape sequences
// or other control characters, which could rewrite the screen or the
// clipboard (tabs and line ends kept)
fn safe(s: &str) -> String {
    s.chars()
        .map(|c| if (c.is_control() && c != '\n' && c != '\t') || commonty_agent::proto::hidden(c) { '\u{fffd}' } else { c })
        .collect()
}

fn when(secs: u64) -> String {
    // days since 1970 to a date, without a calendar library
    let days = (secs / 86400) as i64;
    let (z, doe) = (days + 719_468, (days + 719_468).rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + (z - doe) / 146_097 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", secs % 86400 / 3600, secs % 3600 / 60)
}

fn flags(args: &[String], with_value: &[&str]) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    let mut plain = Vec::new();
    let mut named = std::collections::BTreeMap::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(f) = a.strip_prefix("--") {
            if with_value.contains(&f) {
                named.insert(f.to_string(), it.next().cloned().ok_or(format!("{a} needs a value"))?);
            } else {
                named.insert(f.to_string(), String::new());
            }
        } else {
            plain.push(a.clone());
        }
    }
    Ok((plain, named))
}

fn repo_arg(plain: &[String]) -> Result<String, String> {
    let r = plain.first().ok_or("which repository?")?;
    Ok(r.rsplit('/').next().unwrap_or(r).to_string())
}

fn show_repo(m: &Value) -> String {
    let topics: Vec<&str> = m["topics"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    format!(
        "{}/{}  {}  {}{}",
        m["owner"].as_str().unwrap_or(""),
        m["name"].as_str().unwrap_or(""),
        if m["public"].as_bool() == Some(true) { "public" } else { "private" },
        m["description"].as_str().unwrap_or(""),
        if topics.is_empty() { String::new() } else { format!("  [{}]", topics.join(", ")) }
    )
}

fn git(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).ok_or(USAGE)?;
    let (plain, named) = flags(&args[1..], &["description", "topics", "default-branch"])?;
    let req = match what {
        "list" => Request::GitRepos,
        "public" => Request::GitPublic { repo: repo_arg(&plain)? },
        "private" => Request::GitPrivate { repo: repo_arg(&plain)?, lose_missing: named.contains_key("lose-missing") },
        "describe" => Request::GitDescribe {
            repo: repo_arg(&plain)?,
            description: named.get("description").cloned(),
            topics: named
                .get("topics")
                .map(|t| t.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()),
            default_branch: named.get("default-branch").cloned(),
        },
        "delete" => Request::GitDelete { repo: repo_arg(&plain)? },
        "runs" => return runs(&repo_arg(&plain)?),
        "run-output" => {
            let (repo, run, name) = match plain.as_slice() {
                [r, run] => (r, run.clone(), "log".to_string()),
                [r, run, name] => (r, run.clone(), name.clone()),
                _ => return Err("git run-output <repo> <run> [<output>]".into()),
            };
            let req = Request::GitRunOutput { repo: repo_arg(std::slice::from_ref(repo))?, run, name };
            req.check()?;
            let mut c = Client::connect(Service::Git)?;
            let v = c.call(&req)?;
            let size = v["size"].as_u64().unwrap_or(0);
            let mut out = std::io::stdout().lock();
            if c.take(&mut out, size)? != size {
                return Err("the output ended early".into());
            }
            return out.flush().map_err(|e| e.to_string());
        }
        "run-delete" => match plain.as_slice() {
            [r, run] => Request::GitRunDelete { repo: repo_arg(std::slice::from_ref(r))?, run: run.clone() },
            _ => return Err("git run-delete <repo> <run>".into()),
        },
        _ => return Err(USAGE.into()),
    };
    req.check()?;
    let mut c = Client::connect(Service::Git)?;
    let v = c.call(&req)?;
    match v.as_array() {
        Some(list) => list.iter().for_each(|m| println!("{}", show_repo(m))),
        None if v.is_object() => println!("{}", show_repo(&v)),
        None => {}
    }
    Ok(())
}

// a repository's CI runs, newest first: id, conclusion, workflow and job,
// then each output
fn runs(repo: &str) -> Result<(), String> {
    let req = Request::GitRuns { repo: repo.to_string() };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    let mut list: Vec<&Value> = v.as_array().into_iter().flatten().collect();
    list.sort_by_key(|r| std::cmp::Reverse(r["started"].as_u64().unwrap_or(0)));
    for r in list {
        println!(
            "{}  {}  {}  {}",
            r["run"].as_str().unwrap_or(""),
            r["conclusion"].as_str().unwrap_or(""),
            r["workflow"].as_str().unwrap_or(""),
            r["job"].as_str().unwrap_or("")
        );
        for o in r["outputs"].as_array().into_iter().flatten() {
            println!("    {:>12}  {}", o["size"].as_u64().unwrap_or(0), o["name"].as_str().unwrap_or(""));
        }
    }
    Ok(())
}

fn files(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).ok_or(USAGE)?;
    let (plain, _) = flags(&args[1..], &[])?;
    match what {
        "list" => {
            let req = Request::FilesList { prefix: plain.first().cloned() };
            req.check()?;
            let v = Client::connect(Service::Files)?.call(&req)?;
            for f in v.as_array().into_iter().flatten() {
                println!(
                    "{:>12}  {}  {}",
                    f["size"].as_u64().unwrap_or(0),
                    when(f["time"].as_u64().unwrap_or(0)),
                    safe(f["name"].as_str().unwrap_or(""))
                );
            }
            Ok(())
        }
        "get" => {
            let name = plain.first().ok_or("which file?")?.clone();
            let req = Request::FilesGet { name: name.clone() };
            req.check()?;
            let mut c = Client::connect(Service::Files)?;
            let v = c.call(&req)?;
            let size = v["size"].as_u64().unwrap_or(0);
            let dest = plain.get(1).cloned().unwrap_or_else(|| name.rsplit('/').next().unwrap_or(&name).to_string());
            if dest == "-" {
                let mut out = std::io::stdout().lock();
                c.take(&mut out, size)?;
                out.flush().map_err(|e| e.to_string())
            } else {
                let tmp = format!("{dest}.commonty-part");
                let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{tmp}: {e}"))?;
                let got = c.take(&mut f, size);
                if got.as_ref().is_ok_and(|&n| n == size) {
                    drop(f);
                    std::fs::rename(&tmp, &dest).map_err(|e| format!("{dest}: {e}"))
                } else {
                    drop(f);
                    let _ = std::fs::remove_file(&tmp);
                    Err(got.err().unwrap_or("the file came short".into()))
                }
            }
        }
        "put" => {
            let file = plain.first().ok_or("which file?")?;
            let name = plain.get(1).cloned().unwrap_or_else(|| {
                std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            });
            let mut f = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
            let size = f.metadata().map_err(|e| e.to_string())?.len();
            let req = Request::FilesPut { name, size };
            req.check()?;
            Client::connect(Service::Files)?.call_with(&req, &mut f)?;
            Ok(())
        }
        "delete" => {
            let req = Request::FilesDelete { name: plain.first().ok_or("which file?")?.clone() };
            req.check()?;
            Client::connect(Service::Files)?.call(&req)?;
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn mail(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).ok_or(USAGE)?;
    let (plain, named) = flags(&args[1..], &["label", "search", "limit", "to", "subject", "confirm"])?;
    match what {
        "list" => {
            let req = Request::MailList {
                unread: named.contains_key("unread"),
                sent: named.contains_key("sent"),
                spam: named.contains_key("spam"),
                label: named.get("label").cloned(),
                text: named.get("search").cloned(),
                limit: named.get("limit").map(|l| l.parse().map_err(|_| "--limit is a number")).transpose()?,
            };
            req.check()?;
            let v = Client::connect(Service::Mail)?.call(&req)?;
            for m in v["entries"].as_array().into_iter().flatten() {
                println!(
                    "{} {}  {}  {:<24}  {}",
                    if m["read"].as_bool() == Some(false) { "*" } else { " " },
                    safe(m["id"].as_str().unwrap_or("")),
                    when(m["received"].as_u64().unwrap_or(0)),
                    safe(m["from"].as_str().unwrap_or("")).replace('\n', " "),
                    safe(m["subject"].as_str().unwrap_or("")).replace('\n', " ")
                );
            }
            Ok(())
        }
        "read" => {
            let req = Request::MailRead { id: plain.first().ok_or("which message?")?.clone() };
            req.check()?;
            let v = Client::connect(Service::Mail)?.call(&req)?;
            let e = &v["entry"];
            let one = |v: &Value| safe(v.as_str().unwrap_or("")).replace('\n', " ");
            println!("From: {}", one(if e["fromAddress"].is_string() { &e["fromAddress"] } else { &e["from"] }));
            println!("To: {}", one(&e["to"]));
            println!("Date: {}", one(&e["date"]));
            println!("Subject: {}\n", one(&e["subject"]));
            println!("{}", safe(v["text"].as_str().unwrap_or("")));
            for a in v["attachments"].as_array().into_iter().flatten() {
                println!("[attached: {}]", one(&a["name"]));
            }
            Ok(())
        }
        "send" => {
            let mut body = String::new();
            std::io::stdin().read_to_string(&mut body).map_err(|e| e.to_string())?;
            let req = Request::MailSend {
                to: named.get("to").cloned().ok_or("--to <member>")?,
                subject: named.get("subject").cloned().ok_or("--subject <subject>")?,
                body,
                confirm: named.get("confirm").cloned(),
            };
            req.check()?;
            let v = Client::connect(Service::Mail)?.call(&req)?;
            if let Some(who) = v["aliasOf"].as_str() {
                return Err(format!("that alias reaches {who}: send again with --confirm {who}"));
            }
            if let Some(why) = v["notKept"].as_str() {
                eprintln!("commonty: sent; your copy was not kept: {why}");
            }
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    commonty_agent::mark();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("git") => git(&args[1..]),
        Some("files") => files(&args[1..]),
        Some("mail") => mail(&args[1..]),
        _ => Err(USAGE.into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty: {e}");
            ExitCode::FAILURE
        }
    }
}
