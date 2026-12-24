// `commonty`, the member's command (docs/design/agent.md): Git, Files,
// Mail and Photos through the Commonty app, which must be running with Developer
// settings on. Installed on PATH as `commonty` by the app.
use commonty_agent::client::Client;
use commonty_agent::proto::{Request, Service};
use serde_json::{json, Value};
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
commonty git releases <repo>
commonty git release <repo> <tag> [--name <text>] [--notes <text>] [--draft] [--prerelease] [<file>...]
commonty git release-download <repo> <tag> <file> [<to> | -]
commonty git release-delete <repo> <tag>
commonty git packages <repo>
commonty git package-publish <repo> <npm | pypi | cargo | oci> <file> [--name <image>] [--tag <tag>]
commonty git package-download <repo> <kind> <name> <version> <file> [<to> | -]
commonty git package-delete <repo> <kind> <name> <version>
commonty git caches <repo>
commonty git cache-delete <repo> [<key>]   (every cache when no key is named)
commonty git secrets <repo>   (their names, never their values)
commonty git secret-set <repo> <NAME> [--branches <a,b>] [--workflows <x.yml,y.yml>]   (the value on stdin)
commonty git secret-delete <repo> <NAME>
commonty git on-failure <repo> [finish|stop|default]   (what a failed job does to the others)
commonty git actions <repo>   (the actions its workflows use, pinned)
commonty git action-updates <repo>
commonty git action-update <repo> <owner/repo@ref> <commit>   (asked in the app first)
commonty git action-add <repo> <owner/repo@ref>
commonty pr | issue | queue ...   (issues, pull requests and the merge queue, as JSON)
commonty files list [<folder>]
commonty files get <name> [<file> | -]
commonty files put <file> [<name>]
commonty files delete <name>
commonty mail list [--unread] [--sent] [--spam] [--label <label>] [--search <text>] [--limit <n>]
commonty mail read <id>
commonty mail send --to <member> --subject <subject> [--confirm <username>]   (the text on standard input)
commonty photos list [--album <id>] [--from <date>] [--to <date>] [--search <text>] [--photos | --videos] [--favourites] [--limit <n>]
commonty photos get <id> [<file> | -] [--edited | --screen | --grid] [--force]   (never over a file unless --force)
commonty photos import <file or folder>... [--album <id>]   (Google Takeout's details beside a file are read)
commonty photos export <folder> [--album <id>] [--from <date>] [--to <date>] [--search <text>] [--all] [--edited]
commonty photos albums
commonty photos album-add <album> <id>...
commonty photos album-remove <album> <id>...
commonty photos trash <id>...   (asked in the app first)
commonty ai models   (the provider keys this device can use, as <key id>:<model> routes)
commonty ai chat <key id>:<model> <message>...   (the answer as it comes; the message from standard input when none is given)
commonty ai code <folder> <key id>:<model> [--mode ask|accept-edits|plan|auto] [--keep]   (an agent session in that folder: what you type is sent, what it does is printed; its asks are answered in the Commonty app; ask is the default; ctrl-d ends it, or with --keep leaves it running)
commonty ai attach <session>   (a session left running: its events from the start, and what you type is sent)
commonty ai stop <session>
commonty computer list
commonty computer ssh <name> [<command>...]   (your system's ssh, with this device's key in the app)
  dates are YYYY-MM-DD";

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
    let (plain, named) = flags(&args[1..], &["description", "topics", "default-branch", "name", "notes", "tag", "branches", "workflows"])?;
    let req = match what {
        "releases" => return releases(&repo_arg(&plain)?),
        "release" => return release(&plain, &named),
        "release-download" => return release_download(&plain),
        "release-delete" => match plain.as_slice() {
            [r, tag] => Request::GitReleaseDelete { repo: repo_arg(std::slice::from_ref(r))?, tag: tag.clone() },
            _ => return Err("git release-delete <repo> <tag>".into()),
        },
        "packages" => return packages(&repo_arg(&plain)?),
        "package-publish" => return package_publish(&plain, &named),
        "package-download" => return package_download(&plain),
        "package-delete" => match plain.as_slice() {
            [r, kind, name, version] => Request::GitPackageDelete {
                repo: repo_arg(std::slice::from_ref(r))?,
                kind: kind.clone(),
                name: name.clone(),
                version: version.clone(),
            },
            _ => return Err("git package-delete <repo> <kind> <name> <version>".into()),
        },
        "caches" => return caches(&repo_arg(&plain)?),
        "cache-delete" => match plain.as_slice() {
            [r] => Request::GitCacheDelete { repo: repo_arg(std::slice::from_ref(r))?, key: None },
            [r, key] => Request::GitCacheDelete { repo: repo_arg(std::slice::from_ref(r))?, key: Some(key.clone()) },
            _ => return Err("git cache-delete <repo> [<key>]".into()),
        },
        "secrets" => Request::GitSecrets { repo: repo_arg(&plain)? },
        "secret-set" => match plain.as_slice() {
            [r, name] => {
                let mut value = String::new();
                std::io::stdin().read_to_string(&mut value).map_err(|e| e.to_string())?;
                let value = value.strip_suffix('\n').map(|v| v.strip_suffix('\r').unwrap_or(v)).unwrap_or(&value).to_string();
                let list = |f: &str| named.get(f).map(|v| v.split(',').filter(|p| !p.is_empty()).map(str::to_string).collect()).unwrap_or_default();
                Request::GitSecretSet { repo: repo_arg(std::slice::from_ref(r))?, name: name.clone(), value, branches: list("branches"), workflows: list("workflows") }
            }
            _ => return Err("git secret-set <repo> <NAME>, the value on stdin".into()),
        },
        "secret-delete" => match plain.as_slice() {
            [r, name] => Request::GitSecretDelete { repo: repo_arg(std::slice::from_ref(r))?, name: name.clone() },
            _ => return Err("git secret-delete <repo> <NAME>".into()),
        },
        "on-failure" => match plain.as_slice() {
            [r] => Request::GitOnFailure { repo: repo_arg(std::slice::from_ref(r))?, choice: None },
            [r, to] => Request::GitOnFailure { repo: repo_arg(std::slice::from_ref(r))?, choice: Some(to.clone()) },
            _ => return Err("git on-failure <repo> [finish|stop|default]".into()),
        },
        "actions" => return actions(&repo_arg(&plain)?, false),
        "action-updates" => return actions(&repo_arg(&plain)?, true),
        "action-update" => match plain.as_slice() {
            [r, uses, to] => return pin(Request::GitActionUpdate { repo: repo_arg(std::slice::from_ref(r))?, uses: uses.clone(), to: to.clone() }),
            _ => return Err("git action-update <repo> <owner/repo@ref> <commit>".into()),
        },
        "action-add" => match plain.as_slice() {
            [r, uses] => return pin(Request::GitActionAdd { repo: repo_arg(std::slice::from_ref(r))?, uses: uses.clone() }),
            _ => return Err("git action-add <repo> <owner/repo@ref>".into()),
        },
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
        "checks" => {
            let [repo, commit] = plain.as_slice() else { return Err("commonty git checks REPO COMMIT".into()) };
            return checks(repo, commit);
        }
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

// a repository's releases, newest first: tag, name, then each file
fn releases(repo: &str) -> Result<(), String> {
    let req = Request::GitReleases { repo: repo.to_string() };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    for r in v.as_array().into_iter().flatten() {
        let mut marks = Vec::new();
        if r["draft"] == true {
            marks.push("draft");
        }
        if r["prerelease"] == true {
            marks.push("prerelease");
        }
        println!(
            "{}  {}  {}  {}",
            safe(r["tag"].as_str().unwrap_or("")),
            when(r["created"].as_u64().unwrap_or(0)),
            safe(r["name"].as_str().unwrap_or("")),
            marks.join(",")
        );
        for a in r["assets"].as_array().into_iter().flatten() {
            println!("    {:>12}  {}", a["size"].as_u64().unwrap_or(0), safe(a["name"].as_str().unwrap_or("")));
        }
    }
    Ok(())
}

// the files uploaded as the repository's objects, then the release naming them
fn release(plain: &[String], named: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
    use sha2::Digest;
    let [r, tag, files @ ..] = plain else {
        return Err("git release <repo> <tag> [--name <text>] [--notes <text>] [--draft] [--prerelease] [<file>...]".into());
    };
    let repo = repo_arg(std::slice::from_ref(r))?;
    let mut assets = Vec::new();
    for file in files {
        let name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut f = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
        let mut h = sha2::Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut size = 0u64;
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("{file}: {e}"))?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            size += n as u64;
        }
        let oid: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let mut f = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
        let up = Request::GitLfsUpload { repo: repo.clone(), oid: oid.clone(), size };
        up.check()?;
        Client::connect(Service::Git)?.call_with(&up, &mut f)?;
        assets.push(commonty_agent::proto::ReleaseAsset { name, oid, size });
    }
    let req = Request::GitReleasePublish {
        repo,
        tag: tag.clone(),
        name: named.get("name").cloned().unwrap_or_else(|| tag.clone()),
        notes: named.get("notes").cloned().unwrap_or_default(),
        draft: named.contains_key("draft"),
        prerelease: named.contains_key("prerelease"),
        assets,
    };
    req.check()?;
    Client::connect(Service::Git)?.call(&req)?;
    Ok(())
}

// a repository's packages, newest first: kind, name, version, then each file
fn packages(repo: &str) -> Result<(), String> {
    let req = Request::GitPackages { repo: repo.to_string() };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    for p in v.as_array().into_iter().flatten() {
        println!(
            "{}  {}  {}  {}",
            safe(p["kind"].as_str().unwrap_or("")),
            safe(p["name"].as_str().unwrap_or("")),
            safe(p["version"].as_str().unwrap_or("")),
            when(p["published"].as_u64().unwrap_or(0)),
        );
        for f in p["files"].as_array().into_iter().flatten() {
            println!("    {:>12}  {}", f["size"].as_u64().unwrap_or(0), safe(f["name"].as_str().unwrap_or("")));
        }
    }
    Ok(())
}

// the file's bytes follow the request; the app works out what it is
fn package_publish(plain: &[String], named: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
    let [r, kind, file] = plain else {
        return Err("git package-publish <repo> <npm | pypi | cargo | oci> <file> [--name <image>] [--tag <tag>]".into());
    };
    let mut f = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
    let size = f.metadata().map_err(|e| format!("{file}: {e}"))?.len();
    let req = Request::GitPackagePublish {
        repo: repo_arg(std::slice::from_ref(r))?,
        kind: kind.clone(),
        file: std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        size,
        name: named.get("name").cloned(),
        tag: named.get("tag").cloned(),
    };
    req.check()?;
    let v = Client::connect(Service::Git)?.call_with(&req, &mut f)?;
    println!("{} {} {}", safe(v["kind"].as_str().unwrap_or("")), safe(v["name"].as_str().unwrap_or("")), safe(v["version"].as_str().unwrap_or("")));
    Ok(())
}

fn package_download(plain: &[String]) -> Result<(), String> {
    let (r, kind, name, version, file, to) = match plain {
        [r, k, n, v, f] => (r, k, n, v, f, f.clone()),
        [r, k, n, v, f, to] => (r, k, n, v, f, to.clone()),
        _ => return Err("git package-download <repo> <kind> <name> <version> <file> [<to> | -]".into()),
    };
    let req = Request::GitPackageDownload {
        repo: repo_arg(std::slice::from_ref(r))?,
        kind: kind.clone(),
        name: name.clone(),
        version: version.clone(),
        file: file.clone(),
    };
    save(req, &to)
}

fn release_download(plain: &[String]) -> Result<(), String> {
    let (r, tag, name, to) = match plain {
        [r, tag, name] => (r, tag, name, name.clone()),
        [r, tag, name, to] => (r, tag, name, to.clone()),
        _ => return Err("git release-download <repo> <tag> <file> [<to> | -]".into()),
    };
    let req = Request::GitReleaseDownload { repo: repo_arg(std::slice::from_ref(r))?, tag: tag.clone(), name: name.clone() };
    save(req, &to)
}

// a file the app answers with, to `to` (whole or not at all) or standard output
fn save(req: Request, to: &str) -> Result<(), String> {
    let to = to.to_string();
    req.check()?;
    let mut c = Client::connect(Service::Git)?;
    let v = c.call(&req)?;
    let size = v["size"].as_u64().unwrap_or(0);
    if to == "-" {
        let mut out = std::io::stdout().lock();
        if c.take(&mut out, size)? != size {
            return Err("the file came short".into());
        }
        return out.flush().map_err(|e| e.to_string());
    }
    let tmp = format!("{to}.commonty-part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{tmp}: {e}"))?;
    let got = c.take(&mut f, size);
    drop(f);
    if got.as_ref().is_ok_and(|&n| n == size) {
        std::fs::rename(&tmp, &to).map_err(|e| format!("{to}: {e}"))
    } else {
        let _ = std::fs::remove_file(&tmp);
        Err(got.err().unwrap_or("the file came short".into()))
    }
}

// a repository's pinned actions: uses, commit, where its code is; or the
// updates: uses, pinned commit, the commit its ref names now
fn actions(repo: &str, updates: bool) -> Result<(), String> {
    let req = if updates { Request::GitActionUpdates { repo: repo.to_string() } } else { Request::GitActions { repo: repo.to_string() } };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    let pins = if updates { v.as_array() } else { v["pins"].as_array() };
    for p in pins.into_iter().flatten() {
        let s = |k: &str| safe(p[k].as_str().unwrap_or(""));
        if updates {
            println!("{}  {} -> {}", s("uses"), s("commit"), s("latest"));
        } else {
            println!("{}  {}  {}  {}", s("uses"), s("commit"), s("source"), s("at"));
        }
    }
    Ok(())
}

// one pin made or moved: uses, commit, where its code is
fn pin(req: Request) -> Result<(), String> {
    req.check()?;
    let p = Client::connect(Service::Git)?.call(&req)?;
    let s = |k: &str| safe(p[k].as_str().unwrap_or(""));
    println!("{}  {}  {}  {}", s("uses"), s("commit"), s("source"), s("at"));
    Ok(())
}

// a repository's CI caches, newest first: scope, key, size
fn caches(repo: &str) -> Result<(), String> {
    let req = Request::GitCaches { repo: repo.to_string() };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    for e in v.as_array().into_iter().flatten() {
        println!(
            "{:>12}  {}  {}  {}",
            e["size"].as_u64().unwrap_or(0),
            when(e["created"].as_u64().unwrap_or(0)),
            safe(e["scope"].as_str().unwrap_or("")),
            safe(e["key"].as_str().unwrap_or(""))
        );
    }
    Ok(())
}

// one commit's checks (each run's, signed by its runner) and what branch
// protection's required checks read of them
fn checks(repo: &str, commit: &str) -> Result<(), String> {
    let req = Request::GitChecks { repo: repo.to_string(), commit: commit.to_string() };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    for c in v["checks"].as_array().into_iter().flatten() {
        println!(
            "{}  {}  {}  run {} attempt {}  runner {}",
            c["conclusion"].as_str().unwrap_or(""),
            c["workflow"].as_str().unwrap_or(""),
            c["name"].as_str().unwrap_or(""),
            c["run"],
            c["attempt"],
            c["runner"].as_str().unwrap_or("").get(..16).unwrap_or("")
        );
    }
    for r in v["required"].as_array().into_iter().flatten() {
        println!(
            "required check {}: {}",
            r["name"].as_str().unwrap_or(""),
            if r["passed"] == true { "passes" } else { "does not pass" }
        );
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

// "YYYY-MM-DD" (UTC midnight) to seconds since 1970
fn date(s: &str) -> Result<i64, String> {
    let bad = || format!("{s}: a date is YYYY-MM-DD");
    let mut p = s.splitn(3, '-').map(|x| x.parse::<i64>());
    let (Some(Ok(y)), Some(Ok(m)), Some(Ok(d))) = (p.next(), p.next(), p.next()) else { return Err(bad()) };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1970..=9999).contains(&y) {
        return Err(bad());
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Ok((era * 146_097 + doe - 719_468) * 86400)
}

// what Google Takeout keeps beside a photo: when it was taken, where, its words
fn takeout(file: &std::path::Path) -> (Option<i64>, Option<String>, Option<String>) {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = file.parent().unwrap_or(std::path::Path::new("."));
    for side in [format!("{name}.json"), format!("{name}.supplemental-metadata.json")] {
        let Ok(bytes) = std::fs::read(dir.join(&side)) else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let taken = v["photoTakenTime"]["timestamp"].as_str().and_then(|t| t.parse().ok());
        let (lat, lon) = (v["geoData"]["latitude"].as_f64().unwrap_or(0.0), v["geoData"]["longitude"].as_f64().unwrap_or(0.0));
        let place = (lat != 0.0 || lon != 0.0).then(|| format!("{lat},{lon}"));
        let caption = v["description"].as_str().filter(|d| !d.trim().is_empty()).map(|d| d.chars().filter(|c| !c.is_control()).take(500).collect());
        return (taken, place, caption);
    }
    (None, None, None)
}

const PICTURES: &[&str] = &["jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "tif", "tiff", "dng", "nef", "cr2", "cr3", "arw", "raf", "orf", "rw2",
    "mp4", "mov", "m4v", "3gp", "avi", "mkv", "webm"];

// every photo or video under these files and folders, in name order
fn pictures(paths: &[String]) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut todo: Vec<std::path::PathBuf> = paths.iter().map(std::path::PathBuf::from).collect();
    while let Some(p) = todo.pop() {
        if p.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                todo.extend(rd.flatten().map(|e| e.path()));
            }
        } else if p.extension().is_some_and(|e| PICTURES.contains(&e.to_string_lossy().to_lowercase().as_str())) {
            out.push(p);
        }
    }
    out.sort();
    out
}

// A file name for a photo from what its details say (another member or
// program may have written them): its own name only, letters, digits and a
// few marks, never hidden (a leading dot), never a name the system keeps
// for itself, with a picture's or video's extension
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if PICTURES.contains(&e.to_ascii_lowercase().as_str()) => (s, e.to_ascii_lowercase()),
        _ => (base, "jpg".to_string()),
    };
    let mut stem: String = stem.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.')).take(100).collect();
    stem = stem.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']).to_string();
    let reserved = ["con", "prn", "aux", "nul"].contains(&stem.to_ascii_lowercase().as_str())
        || (stem.len() == 4 && ["com", "lpt"].contains(&stem[..3].to_ascii_lowercase().as_str()) && stem.as_bytes()[3].is_ascii_digit());
    if stem.is_empty() || reserved {
        stem = format!("photo{}", if stem.is_empty() { String::new() } else { format!("-{stem}") });
    }
    format!("{stem}.{ext}")
}

// A new file at `dest`, never one already there unless `overwrite`
fn create(dest: &std::path::Path, overwrite: bool) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true);
    if overwrite { o.create(true).truncate(true) } else { o.create_new(true) };
    o.open(dest)
}

// one photo's bytes into `dest` whole, or nothing left there
fn take_to(c: &mut Client, size: u64, dest: &std::path::Path, overwrite: bool) -> Result<(), String> {
    let mut f = create(dest, overwrite).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{}: already there (--force to replace it)", dest.display()),
        _ => format!("{}: {e}", dest.display()),
    })?;
    let got = c.take(&mut f, size);
    drop(f);
    if got.as_ref().is_ok_and(|&n| n == size) {
        Ok(())
    } else {
        let _ = std::fs::remove_file(dest);
        Err(got.err().unwrap_or("the photo came short".into()))
    }
}

fn photos(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).ok_or(USAGE)?;
    let (plain, named) = flags(&args[1..], &["album", "from", "to", "search", "limit"])?;
    let opt_date = |k: &str| named.get(k).map(|d| date(d)).transpose();
    let to_end = |t: Option<i64>| t.map(|t| t + 86_399);
    match what {
        "list" => {
            let req = Request::PhotosList {
                view: named.contains_key("favourites").then(|| "favourites".into()),
                album: named.get("album").cloned(),
                from: opt_date("from")?,
                to: to_end(opt_date("to")?),
                text: named.get("search").cloned(),
                kind: if named.contains_key("videos") { Some("video".into()) } else if named.contains_key("photos") { Some("photo".into()) } else { None },
                limit: named.get("limit").map(|l| l.parse().map_err(|_| "a limit is a number")).transpose()?,
                after: None,
            };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            for p in v["photos"].as_array().into_iter().flatten() {
                println!("{}  {}  {:5}  {}", p["id"].as_str().unwrap_or(""), when(p["taken"].as_i64().unwrap_or(0).max(0) as u64),
                    p["media"].as_str().unwrap_or(""), safe(p["name"].as_str().unwrap_or("")));
            }
            if v["more"] == true {
                eprintln!("(more: narrow it, or raise --limit)");
            }
            Ok(())
        }
        "get" => {
            let id = plain.first().ok_or("which photo?")?.clone();
            let kind = ["edited", "screen", "grid"].into_iter().find(|k| named.contains_key(*k)).unwrap_or("original");
            let req = Request::PhotosGet { id, what: kind.into() };
            req.check()?;
            let mut c = Client::connect(Service::Photos)?;
            let v = c.call(&req)?;
            let size = v["size"].as_u64().unwrap_or(0);
            let dest = plain.get(1).cloned().unwrap_or_else(|| safe_name(v["name"].as_str().unwrap_or("")));
            if dest == "-" {
                let mut out = std::io::stdout().lock();
                c.take(&mut out, size)?;
                return out.flush().map_err(|e| e.to_string());
            }
            take_to(&mut c, size, std::path::Path::new(&dest), named.contains_key("force"))
        }
        "import" => {
            let files = pictures(&plain);
            if files.is_empty() {
                return Err("no photos or videos there".into());
            }
            let mut c = Client::connect(Service::Photos)?;
            let (mut added, mut already, mut failed) = (0, 0, 0);
            for file in &files {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut f = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
                let size = f.metadata().map_err(|e| e.to_string())?.len();
                let (taken, place, caption) = takeout(file);
                let req = Request::PhotosImport { name, size, taken, place, caption, album: named.get("album").cloned() };
                if let Err(e) = req.check() {
                    eprintln!("{}: {e}", file.display());
                    failed += 1;
                    continue;
                }
                match c.call_with(&req, &mut f) {
                    Ok(v) if v["already"] == true => already += 1,
                    Ok(_) => added += 1,
                    Err(e) => {
                        eprintln!("{}: {e}", file.display());
                        failed += 1;
                    }
                }
            }
            println!("{added} added, {already} already there, of {}", files.len());
            if failed > 0 { Err(format!("{failed} not imported")) } else { Ok(()) }
        }
        "export" => {
            let folder = std::path::PathBuf::from(plain.first().ok_or("into which folder?")?);
            std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            let req = Request::PhotosExport {
                album: named.get("album").cloned(),
                from: opt_date("from")?,
                to: to_end(opt_date("to")?),
                text: named.get("search").cloned(),
                all: named.contains_key("all"),
            };
            req.check()?;
            let mut c = Client::connect(Service::Photos)?;
            let ids: Vec<String> = c.call(&req)?["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect();
            let kind = if named.contains_key("edited") { "edited" } else { "original" };
            for (n, id) in ids.iter().enumerate() {
                let v = c.call(&Request::PhotosGet { id: id.clone(), what: kind.into() })?;
                let name = safe_name(v["name"].as_str().unwrap_or(""));
                // never over a file there: a name taken is numbered, the file
                // made new each time so two exports never meet
                let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, "jpg"));
                let mut k = 1;
                let dest = loop {
                    let dest = folder.join(if k == 1 { name.clone() } else { format!("{stem}-{k}.{ext}") });
                    match create(&dest, false) {
                        Ok(_) => break dest,
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && k < 10_000 => k += 1,
                        Err(e) => return Err(format!("{}: {e}", dest.display())),
                    }
                };
                take_to(&mut c, v["size"].as_u64().unwrap_or(0), &dest, true)?;
                eprint!("\r{} of {}", n + 1, ids.len());
            }
            eprintln!();
            println!("{} exported to {}", ids.len(), folder.display());
            Ok(())
        }
        "albums" => {
            let v = Client::connect(Service::Photos)?.call(&Request::PhotosAlbums)?;
            for a in v.as_array().into_iter().flatten() {
                println!("{}  {:>6}  {}", a["id"].as_str().unwrap_or(""), a["count"].as_u64().unwrap_or(0), safe(a["name"].as_str().unwrap_or("")));
            }
            Ok(())
        }
        "album-add" | "album-remove" => {
            let album = plain.first().ok_or("which album?")?.clone();
            let ids = plain[1..].to_vec();
            let req = if what == "album-add" { Request::PhotosAlbumAdd { album, ids } } else { Request::PhotosAlbumRemove { album, ids } };
            req.check()?;
            Client::connect(Service::Photos)?.call(&req)?;
            Ok(())
        }
        "trash" => {
            let req = Request::PhotosTrash { ids: plain.clone() };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            println!("{} moved to Trash", v["trashed"].as_u64().unwrap_or(0));
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

/// The text of a streamed chat, printed as its lines arrive: a line is one JSON event
struct Said {
    pending: Vec<u8>,
    errored: Option<String>,
}

impl Write for Said {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.pending.extend_from_slice(b);
        while let Some(at) = self.pending.iter().position(|c| *c == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=at).collect();
            let Ok(ev) = serde_json::from_slice::<Value>(&line) else { continue };
            match ev["type"].as_str() {
                Some("text") => {
                    print!("{}", safe(ev["text"].as_str().unwrap_or("")));
                    let _ = std::io::stdout().flush();
                }
                Some("error") => self.errored = Some(safe(ev["error"].as_str().unwrap_or("the model failed"))),
                _ => {}
            }
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What one event of an agent session looks like in a terminal, and whether the turn is over
fn show(ev: &Value) -> (Option<String>, bool) {
    let said = |k: &str| safe(ev[k].as_str().unwrap_or(""));
    match ev["type"].as_str() {
        Some("text") => (Some(said("text")), false),
        Some("tool_call") => (Some(format!("  [{} {}]", said("name"), said("arguments"))), false),
        Some("tool_result") => (Some(format!("  -> {}", said("result").lines().next().unwrap_or(""))), false),
        Some("ask") => (Some(format!("  waiting for your answer in the Commonty app: {}", said("summary"))), false),
        Some("waiting") => (None, false),
        Some("done") => (None, true),
        Some("error") => (Some(format!("error: {}", said("error"))), true),
        Some("stopped") => (None, true),
        _ => (None, false),
    }
}

/// `--mode` of `commonty ai code`: what a session may do without asking (docs/design/ai.md, Permission
/// modes). Full access is for cloud sessions, whose VM is the boundary: never here
fn session_mode(name: &str) -> Result<&'static str, String> {
    match name {
        "ask" => Ok("ask"),
        "accept-edits" => Ok("acceptEdits"),
        "plan" => Ok("plan"),
        "auto" => Ok("auto"),
        "full" => Err("full access is for cloud sessions, not for one on this computer".into()),
        _ => Err("--mode is ask, accept-edits, plan or auto".into()),
    }
}

/// The folder, the route and the mode of `commonty ai code`'s arguments
fn session_args(args: &[String]) -> Result<(&String, &String, &'static str, bool), String> {
    const USAGE: &str = "commonty ai code <folder> <key id>:<model> [--mode ask|accept-edits|plan|auto] [--keep]";
    let (mut mode, mut keep, mut rest) = ("ask", false, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--mode" {
            mode = session_mode(it.next().ok_or(USAGE)?)?;
        } else if a == "--keep" {
            keep = true;
        } else if a.starts_with("--") {
            return Err(USAGE.into());
        } else {
            rest.push(a);
        }
    }
    match rest.as_slice() {
        [f, r] => Ok((f, r, mode, keep)),
        _ => Err(USAGE.into()),
    }
}

fn ai_session(args: &[String]) -> Result<(), String> {
    let (folder, route, mode, keep) = session_args(args)?;
    let folder = std::fs::canonicalize(folder).map_err(|e| format!("that folder is not there: {e}"))?;
    let mut c = Client::connect(Service::Ai)?;
    let v = c.call(&Request::AiSessionStart { where_: "local".into(), folder: Some(folder.display().to_string()), repo: None, route: Some(route.clone()), mode: mode.into() })?;
    let session = v["session"].as_str().ok_or("the app did not start a session")?.to_string();
    // where no command can run (macOS, Windows until their sandboxes are built) it is said at once
    if let Some(n) = v["note"].as_str() {
        eprintln!("commonty: {}", safe(n));
    }
    eprintln!("commonty: a session in {} (ctrl-d {})", folder.display(), if keep { "leaves it running" } else { "ends it" });
    converse(&mut c, &session, false, keep)
}

/// What is typed is sent to the session, and what it does is printed, from this client's own place in
/// its events, so several clients read one session (`replay`: show what it did first). At the end the session is stopped, unless
/// it is to be kept for another client (never when something went wrong with it)
fn converse(c: &mut Client, session: &str, replay: bool, keep: bool) -> Result<(), String> {
    let mut at = 0;
    let mut line = String::new();
    // a client that comes to a session at work first shows what it did
    let mut first = replay;
    let result = loop {
        if !std::mem::take(&mut first) {
            line.clear();
            eprint!("> ");
            match std::io::stdin().read_line(&mut line) {
                Ok(0) => break Ok(()),
                Ok(_) => {}
                Err(e) => break Err(e.to_string()),
            }
            if line.trim().is_empty() {
                continue;
            }
            if let Err(e) = c.call(&Request::AiSessionSend { session: session.to_string(), message: line.trim().to_string() }) {
                break Err(e);
            }
        }
        // events come in as the session works; an ask is answered in the app, and the turn goes on after it
        loop {
            let got = match c.call(&Request::AiSessionEvents { session: session.to_string(), from: Some(at) }) {
                Ok(v) => v,
                // a session this client began is ended whatever went wrong; one it only joined is left to
                // the others
                Err(e) => {
                    if !keep {
                        let _ = c.call(&Request::AiSessionStop { session: session.to_string() });
                    }
                    return Err(e);
                }
            };
            let mut over = false;
            for ev in got["events"].as_array().into_iter().flatten() {
                let (out, end) = show(ev);
                if let Some(o) = out {
                    println!("{o}");
                }
                over |= end;
            }
            at = got["next"].as_u64().map_or(at, |n| n as usize);
            if over {
                break;
            }
        }
    };
    if keep && result.is_ok() {
        eprintln!("commonty: session {session} is left running: commonty ai attach {session}; commonty ai stop {session}");
    } else {
        let _ = c.call(&Request::AiSessionStop { session: session.to_string() });
    }
    result
}

fn ai(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("models") => {
            let v = Client::connect(Service::Ai)?.call(&Request::AiModels { task: None })?;
            for m in v["models"].as_array().into_iter().flatten() {
                println!("{:<40} {} ({})", safe(m["route"].as_str().unwrap_or("")), safe(m["name"].as_str().unwrap_or("")), safe(m["provider"].as_str().unwrap_or("")));
            }
            if let Some(n) = v["note"].as_str() {
                eprintln!("{}", safe(n));
            }
            Ok(())
        }
        Some("code") => ai_session(&args[1..]),
        // a session left running: this client reads it from its start and takes part; ending is by ctrl-d
        // (which leaves it again) and `stop`
        Some("attach") => {
            let session = args.get(1).filter(|_| args.len() == 2).ok_or("commonty ai attach <session>")?;
            let mut c = Client::connect(Service::Ai)?;
            // events from the start; a session that is not there answers with an error
            c.call(&Request::AiSessionEvents { session: session.clone(), from: Some(0) })?;
            converse(&mut c, session, true, true)
        }
        Some("stop") => {
            let session = args.get(1).filter(|_| args.len() == 2).ok_or("commonty ai stop <session>")?;
            Client::connect(Service::Ai)?.call(&Request::AiSessionStop { session: session.clone() })?;
            Ok(())
        }
        Some("chat") => {
            let route = args.get(1).ok_or("commonty ai chat <key id>:<model> <message>...")?;
            let mut message = args[2..].join(" ");
            if args.len() == 2 {
                std::io::stdin().take(1 << 20).read_to_string(&mut message).map_err(|e| e.to_string())?;
            }
            if message.trim().is_empty() {
                return Err("say something: commonty ai chat <key id>:<model> <message>...".into());
            }
            let req = Request::AiChat { messages: vec![json!({ "role": "user", "parts": [{ "type": "text", "text": message }] })], task: None, route: Some(route.clone()), tools: vec![], stream: true };
            let mut c = Client::connect(Service::Ai)?;
            c.call(&req)?;
            let mut said = Said { pending: vec![], errored: None };
            c.take(&mut said, 64 << 20)?;
            println!();
            match said.errored {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
        _ => Err(USAGE.into()),
    }
}

fn computer(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            let v = Client::connect(Service::Computers)?.call(&Request::ComputersList)?;
            for c in v.as_array().into_iter().flatten() {
                println!("{:<20} {:<9} {}@{}", safe(c["name"].as_str().unwrap_or("")), safe(c["state"].as_str().unwrap_or("")),
                    safe(c["user"].as_str().unwrap_or("")), safe(c["address"].as_str().unwrap_or("")));
            }
            Ok(())
        }
        Some("ssh") => ssh(args.get(1).ok_or("which computer?")?, &args[2..]),
        // ssh's ProxyCommand: this command's own connection to the app,
        // carried on to the computer's SSH; nothing listens anywhere
        Some("connect") => connect(args.get(1).ok_or("connect <name>")?),
        _ => Err(USAGE.into()),
    }
}

// standard input to the app and the app to standard output, with plain
// reads and writes: never io::copy, whose splice between a socket and
// ssh's pipes held what came until more came, so a login stalled
fn connect(name: &str) -> Result<(), String> {
    let req = Request::ComputersConnect { name: name.to_string() };
    req.check()?;
    let mut client = Client::connect(Service::Computers)?;
    client.call(&req)?;
    let (mut from, mut into) = client.into_halves()?;
    std::thread::spawn(move || {
        let mut b = vec![0u8; 16384];
        let mut stdin = std::io::stdin().lock();
        while let Ok(n) = stdin.read(&mut b) {
            if n == 0 || into.write_all(&b[..n]).is_err() {
                break;
            }
        }
        // dropping the writer tells the app this side is done
    });
    let mut b = vec![0u8; 16384];
    let mut out = std::io::stdout().lock();
    loop {
        let n = from.read(&mut b).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        out.write_all(&b[..n]).and_then(|_| out.flush()).map_err(|e| e.to_string())?;
    }
}

/// `commonty computer ssh <name>`: the system's ssh to the computer, with a
/// one-off ssh-agent this command serves, each login signed in the app; to
/// its `.internal` name when the device is on the network through the
/// system, otherwise through the app's own network stack (this command
/// again as ssh's ProxyCommand, its connection to the app carried on)
#[cfg(unix)]
fn ssh(name: &str, rest: &[String]) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    let req = Request::ComputersReach { name: name.to_string() };
    req.check()?;
    let mut client = Client::connect(Service::Computers)?;
    let reach = client.call(&req)?;
    let key = client.call(&Request::ComputersKey)?;
    let raw = key["raw"].as_str().ok_or("the app named no key")?;
    let mut pk = [0u8; 32];
    if raw.len() != 64 {
        return Err("the app's key does not read".into());
    }
    for (i, b) in pk.iter_mut().enumerate() {
        *b = u8::from_str_radix(&raw[i * 2..i * 2 + 2], 16).map_err(|_| "the app's key does not read")?;
    }
    let host = reach["host"].as_str().ok_or("the app named no address")?.to_string();
    let user = reach["user"].as_str().ok_or("the app named no login")?.to_string();
    let ok = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
    if !ok(&host) || !ok(&user) {
        return Err("the app's address does not read".into());
    }
    // the agent's socket, in a folder only this user reaches
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = base.join(format!("commonty-ssh-{}-{nonce}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let sock = dir.join("agent.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).map_err(|e| e.to_string())?;
    let client = std::sync::Arc::new(std::sync::Mutex::new(client));
    let c = client.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { continue };
            let c = c.clone();
            std::thread::spawn(move || {
                let mut sign = |data: &[u8]| -> Result<[u8; 64], String> {
                    let data: String = data.iter().map(|b| format!("{b:02x}")).collect();
                    let v = c.lock().unwrap_or_else(|p| p.into_inner()).call(&Request::ComputersSign { data })?;
                    let h = v["signature"].as_str().filter(|h| h.len() == 128).ok_or("the app's signature does not read")?;
                    let mut sig = [0u8; 64];
                    for (i, b) in sig.iter_mut().enumerate() {
                        *b = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).map_err(|_| "the app's signature does not read")?;
                    }
                    Ok(sig)
                };
                commonty_agent::sshagent::serve(&mut conn, &pk, &mut sign);
            });
        }
    });
    let mut cmd = std::process::Command::new("ssh");
    cmd.arg("-o").arg(format!("IdentityAgent={}", sock.display()))
        .arg("-o").arg("StrictHostKeyChecking=accept-new");
    if reach["proxy"].as_bool() == Some(true) {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        cmd.arg("-o").arg(format!("ProxyCommand={} computer connect {name}", me.display()))
            .arg("-o").arg(format!("HostKeyAlias={host}"));
    }
    cmd.arg(format!("{user}@{host}")).args(rest);
    let status = cmd.status().map_err(|e| format!("ssh: {e}"));
    let _ = std::fs::remove_dir_all(&dir);
    let status = status?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

#[cfg(not(unix))]
fn ssh(_name: &str, _rest: &[String]) -> Result<(), String> {
    Err("SSH through the app is not on Windows yet; use Linux or a Mac".into())
}

// a repository as `name` or `owner/name`: whose, when said
fn owned(r: &str) -> (Option<String>, String) {
    match r.split_once('/') {
        Some((o, r)) => (Some(o.to_string()), r.to_string()),
        None => (None, r.to_string()),
    }
}

const TALK_USAGE: &str = "commonty pr list <repo> [--state open|closed]
commonty pr view <repo> <number>
commonty pr create <repo> --title <text> --head <branch> [--base <branch>] [--body <text>] [--draft]
commonty pr list|issue list also take --search <text>, --label <name>, --author <name>
commonty pr comment <repo> <number> --body <text> [--path <file> --line <n> [--start <n>] [--old] | --reply <comment id>]
commonty pr resolve <repo> <number> <comment id>
commonty pr diff <repo> <number>
commonty pr review <repo> <number> approve | changes | comment [--body <text>]
commonty pr edit <repo> <number> [--title <text>] [--body <text>] [--add-label <name>] [--remove-label <name>] [--state open|done|notPlanned]
commonty pr merge <repo> <number> [--method merge|squash|rebase]   (asked in the app)
commonty pr queue | unqueue <repo> <number>
commonty issue list | view | create | comment | edit <repo> ...
commonty queue <repo> [run | on --checks a,b [--depth <n>] | off]";

// The actions a `pr`, `issue` or `queue` command asks the app for, in order
fn talk_actions(what: &str, args: &[String]) -> Result<Vec<Value>, String> {
    let (plain, named) = flags(args, &["state", "title", "head", "base", "body", "add-label", "remove-label", "method", "checks", "depth", "path", "line", "start", "reply", "label", "author", "search"])?;
    let named_or = |k: &str, or: &str| named.get(k).cloned().unwrap_or_else(|| or.to_string());
    let need = |k: &str| named.get(k).cloned().ok_or(format!("--{k} is needed"));
    let number = |s: &String| s.trim_start_matches('#').parse::<u64>().map_err(|_| format!("{s}: not a number"));
    if what == "queue" {
        let repo = plain.first().ok_or(TALK_USAGE)?;
        return Ok(vec![match plain.get(1).map(String::as_str) {
            None | Some("run") => json!({ "do": "queuePass", "repo": repo }),
            Some("on") => {
                let depth: u8 = named_or("depth", "1").parse().map_err(|_| "--depth is a number".to_string())?;
                let checks: Vec<String> = need("checks")?.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                json!({ "do": "queueSetting", "repo": repo, "depth": depth, "checks": checks })
            }
            Some("off") => json!({ "do": "queueSetting", "repo": repo }),
            _ => return Err(TALK_USAGE.into()),
        }]);
    }
    let pull = what == "pr";
    let verb = plain.first().map(String::as_str).ok_or(TALK_USAGE)?;
    let (owner, repo) = owned(plain.get(1).ok_or(TALK_USAGE)?);
    let at = |mut v: Value| {
        if let Some(o) = &owner {
            v["owner"] = json!(o);
        }
        v
    };
    let n = || number(plain.get(2).ok_or("which number?")?);
    Ok(match verb {
        "list" => vec![at(json!({ "do": "issues", "repo": repo, "kind": if pull { "pull" } else { "issue" }, "state": named_or("state", "open") }))],
        "view" => vec![at(json!({ "do": "issue", "repo": repo, "number": n()? }))],
        // the app refuses `owner` here: a pull request opens in one's own
        "create" if pull => vec![at(json!({ "do": "newPull", "repo": repo, "title": need("title")?, "head": need("head")?, "base": named_or("base", "main"), "body": named_or("body", ""), "draft": named.contains_key("draft") }))],
        "create" => vec![at(json!({ "do": "newIssue", "repo": repo, "title": need("title")?, "body": named_or("body", "") }))],
        "comment" if pull && (named.contains_key("path") || named.contains_key("reply")) => {
            let mut v = json!({ "do": "lineComment", "repo": repo, "number": n()?, "text": need("body")?, "old": named.contains_key("old") });
            match named.get("reply") {
                Some(id) => v["reply"] = json!(id),
                None => {
                    v["path"] = json!(need("path")?);
                    v["line"] = json!(number(&need("line")?)?);
                    if let Some(s) = named.get("start") {
                        v["start"] = json!(number(s)?);
                    }
                }
            }
            vec![at(v)]
        }
        "resolve" if pull => vec![at(json!({ "do": "setIssue", "repo": repo, "number": n()?, "field": "resolve", "key": plain.get(3).ok_or("which comment?")?, "value": "on" }))],
        "diff" if pull => vec![at(json!({ "do": "pullDiff", "repo": repo, "number": n()? }))],
        "comment" => vec![at(json!({ "do": "comment", "repo": repo, "number": n()?, "text": need("body")? }))],
        "review" if pull => {
            let verdict = plain.get(3).ok_or("approve, changes or comment?")?;
            vec![at(json!({ "do": "review", "repo": repo, "number": n()?, "verdict": verdict, "text": named_or("body", "") }))]
        }
        "edit" => {
            let n = n()?;
            let set = |field: &str, key: &str, value: &str| at(json!({ "do": "setIssue", "repo": repo, "number": n, "field": field, "key": key, "value": value }));
            let mut all = Vec::new();
            for f in ["title", "body", "state"] {
                if let Some(v) = named.get(f) {
                    all.push(set(f, "", v));
                }
            }
            if let Some(l) = named.get("add-label") {
                all.push(set("label", l, "on"));
            }
            if let Some(l) = named.get("remove-label") {
                all.push(set("label", l, "off"));
            }
            if all.is_empty() {
                return Err("nothing to change".into());
            }
            all
        }
        "merge" if pull => vec![at(json!({ "do": "merge", "repo": repo, "number": n()?, "method": named_or("method", "merge") }))],
        "queue" | "unqueue" if pull => vec![at(json!({ "do": "queue", "repo": repo, "number": n()?, "on": verb == "queue" }))],
        _ => return Err(TALK_USAGE.into()),
    })
}

/// A failure's code (git.md, Programs): stable, whatever the words say
fn code(message: &str) -> &'static str {
    let has = |all: &[&str]| all.iter().any(|w| message.contains(w));
    if has(&["is locked", "stayed locked", "Unlock Commonty"]) {
        "locked"
    } else if has(&["you said no", "may not use", "may only read", "authorization ended", "off for programs", "off in the Commonty app"]) {
        "denied"
    } else if has(&["no such", "is gone"]) {
        "not_found"
    } else if has(&["protected branch", "merge queue", "must merge first", "conflicts"]) {
        "refused"
    } else {
        "failed"
    }
}

// A list narrowed on this side: its items with `--search` in their title,
// with `--label`, by `--author`
fn narrow(mut list: Value, args: &[String]) -> Value {
    let Ok((_, named)) = flags(args, &["search", "label", "author", "state"]) else { return list };
    let Some(items) = list.get_mut("items").and_then(Value::as_array_mut) else { return list };
    items.retain(|i| {
        named.get("search").is_none_or(|s| i["title"].as_str().is_some_and(|t| t.to_lowercase().contains(&s.to_lowercase())))
            && named.get("label").is_none_or(|l| i["labels"].as_array().is_some_and(|ls| ls.iter().any(|x| x == l.as_str())))
            && named.get("author").is_none_or(|a| i["author"] == a.as_str())
    });
    list
}

// `pr`, `issue` and `queue`: each action's answer as JSON, a failure as
// `{"error":{"code","message"}}`
fn talk(what: &str, args: &[String]) -> ExitCode {
    let run = || -> Result<(), String> {
        for action in talk_actions(what, args)? {
            let req = Request::GitTalk { action };
            req.check()?;
            let v = Client::connect(Service::Git)?.call(&req)?;
            println!("{}", safe(&narrow(v, args).to_string()));
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", safe(&json!({ "error": { "code": code(&e), "message": e } }).to_string()));
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    commonty_agent::mark();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("git") => git(&args[1..]),
        Some(what @ ("pr" | "issue" | "queue")) => return talk(what, &args[1..]),
        Some("files") => files(&args[1..]),
        Some("mail") => mail(&args[1..]),
        Some("photos") => photos(&args[1..]),
        Some("computer") => computer(&args[1..]),
        Some("ai") => ai(&args[1..]),
        _ => Err(USAGE.into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty: {e}");
            // a service switched off has its own code (cli.md), so a script
            // tells it from a no or a lock
            if e.contains("off for programs on this computer") || e.contains("off in the Commonty app: Settings, Apps") {
                ExitCode::from(3)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_string).collect()
    }

    // the modes a person may name for a session on this computer: the app's own words for them, and no
    // full access
    #[test]
    fn an_agent_session_names_its_mode_and_never_full_access() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ok = |v: &[&str]| session_args(&a(v)).map(|(f, r, m, _)| (f.clone(), r.clone(), m));
        assert!(session_args(&a(&["p", "k:m", "--keep"])).unwrap().3 && !session_args(&a(&["p", "k:m"])).unwrap().3);
        assert_eq!(ok(&["p", "k:m"]), Ok(("p".into(), "k:m".into(), "ask")));
        assert_eq!(ok(&["p", "k:m", "--mode", "accept-edits"]).unwrap().2, "acceptEdits");
        assert_eq!(ok(&["--mode", "plan", "p", "k:m"]).unwrap().2, "plan");
        assert_eq!(ok(&["p", "k:m", "--mode", "auto"]).unwrap().2, "auto");
        assert!(ok(&["p", "k:m", "--mode", "full"]).unwrap_err().contains("cloud"));
        assert!(ok(&["p", "k:m", "--mode", "yolo"]).is_err() && ok(&["p", "k:m", "--mode"]).is_err());
        assert!(ok(&["p"]).is_err() && ok(&["p", "k:m", "x"]).is_err() && ok(&["p", "k:m", "--cloud"]).is_err());
    }

    // every command's actions are ones the protocol takes, and the dangerous
    // ones are asked about
    #[test]
    fn pr_and_queue_commands_are_the_apps_actions() {
        let cases = [
            ("pr", "list tool", false),
            ("pr", "view bo/tool 4", false),
            ("pr", "create tool --title T --head fix", false),
            ("pr", "comment tool #4 --body hi", false),
            ("pr", "review tool 4 approve", false),
            ("pr", "comment tool 4 --path src/a.rs --line 3 --body why", false),
            ("pr", "comment tool 4 --reply 00 --body because", false),
            ("pr", "resolve tool 4 00", false),
            ("pr", "diff tool 4", false),
            ("pr", "edit tool 4 --title T --add-label bug", false),
            ("pr", "merge tool 4", true),
            ("pr", "queue tool 4", true),
            ("pr", "unqueue tool 4", false),
            ("issue", "create tool --title T", false),
            ("queue", "tool", false),
            ("queue", "tool on --checks test --depth 2", true),
            ("queue", "tool off", true),
        ];
        for (what, line, asked) in cases {
            for action in talk_actions(what, &words(line)).unwrap() {
                let req = Request::GitTalk { action };
                req.check().unwrap_or_else(|e| panic!("{what} {line}: {e}"));
                assert_eq!(req.risk().is_some(), asked, "{what} {line}");
            }
        }
        // another member's repository is never merged, queued or set by name
        for (what, line) in [("pr", "merge bo/tool 4"), ("pr", "queue bo/tool 4")] {
            let action = talk_actions(what, &words(line)).unwrap().remove(0);
            assert!(Request::GitTalk { action }.check().is_err(), "{line}");
        }
        assert!(talk_actions("issue", &words("merge tool 4")).is_err());
        assert!(Request::GitTalk { action: json!({ "do": "delete", "repo": "tool" }) }.check().is_err());
        assert!(Request::GitTalk { action: json!({ "do": "comment", "repo": "../x" }) }.check().is_err());
    }

    #[test]
    fn a_list_is_narrowed_by_title_label_and_author() {
        let list = || json!({ "items": [{ "title": "Plant Beans", "labels": ["pest"], "author": "ann" }, { "title": "Water", "labels": [], "author": "bo" }] });
        for (args, left) in [("list t", 2), ("list t --search beans", 1), ("list t --label pest", 1), ("list t --author bo", 1), ("list t --author bo --label pest", 0)] {
            assert_eq!(narrow(list(), &words(args))["items"].as_array().unwrap().len(), left, "{args}");
        }
    }

    #[test]
    fn failures_have_stable_codes() {
        for (words, want) in [
            (commonty_agent::server::LOCKED, "locked"),
            ("not done: you said no in the Commonty app", "denied"),
            ("no such pull request", "not_found"),
            ("protected branch hook declined", "refused"),
            ("anything else", "failed"),
        ] {
            assert_eq!(code(words), want, "{words}");
        }
    }

    // a name from a photo's details never leaves the folder, hides, or takes
    // a name the system keeps
    #[test]
    fn names_from_details_are_safe() {
        assert_eq!(safe_name("IMG_0001.JPG"), "IMG_0001.jpg");
        assert_eq!(safe_name(".bashrc"), "bashrc.jpg");
        assert_eq!(safe_name(".."), "photo.jpg");
        assert_eq!(safe_name("../../etc/passwd"), "passwd.jpg");
        assert_eq!(safe_name("a\\b\\c.mov"), "c.mov");
        assert_eq!(safe_name("CON.jpg"), "photo-CON.jpg");
        assert_eq!(safe_name("com1.png"), "photo-com1.png");
        assert_eq!(safe_name("shell.sh"), "shell.sh.jpg");
        assert_eq!(safe_name(""), "photo.jpg");
        assert_eq!(safe_name("x\u{202e}gpj.exe"), "xgpj.exe.jpg");
        assert!(!safe_name(&"a".repeat(500)).starts_with('.'));
    }

    // a chat's events arrive in pieces cut anywhere; an error line is kept, other lines are ignored
    #[test]
    fn a_streamed_chat_is_read_across_cuts_and_an_error_is_kept() {
        let mut said = Said { pending: vec![], errored: None };
        let lines = b"{\"type\":\"text\",\"text\":\"hi\"}\n{\"type\":\"error\",\"error\":\"the \\u001b[2Jmodel failed\"}\n{\"type\":\"done\"}\n";
        for cut in lines.chunks(7) {
            said.write_all(cut).unwrap();
        }
        assert!(said.pending.is_empty());
        let e = said.errored.unwrap();
        assert!(!e.contains('\u{1b}'), "{e:?}");
        assert!(e.ends_with("model failed"));
    }

    // a session's events as a terminal shows them: control characters never reach it, a turn ends on done or error
    #[test]
    fn a_sessions_events_are_shown_safely_and_end_the_turn_on_done() {
        let t = |v: Value| show(&v);
        assert_eq!(t(json!({ "type": "text", "text": "hi\u{1b}[2J" })), (Some("hi\u{fffd}[2J".to_string()), false));
        assert_eq!(t(json!({ "type": "tool_result", "id": "1", "result": "line one\nline two" })), (Some("  -> line one".to_string()), false));
        assert!(t(json!({ "type": "ask", "ask": "a", "summary": "Edit x" })).0.unwrap().contains("Commonty app"));
        assert_eq!(t(json!({ "type": "done" })), (None, true));
        assert!(t(json!({ "type": "error", "error": "boom" })).1);
        assert_eq!(t(json!({ "type": "waiting", "call": "c1" })), (None, false), "a pause is not the end: the app answers and it goes on");
    }

    #[test]
    fn a_file_there_is_never_replaced_unless_asked() {
        let dir = std::env::temp_dir().join(format!("commonty-cli-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.jpg");
        std::fs::write(&f, b"mine").unwrap();
        assert_eq!(create(&f, false).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&f).unwrap(), b"mine");
        assert!(create(&f, true).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
