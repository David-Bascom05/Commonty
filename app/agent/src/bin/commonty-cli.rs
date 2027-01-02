// `commonty`, the member's command (docs/design/agent.md): Git, Files,
// Mail and Photos through the Commonty app, which must be running with Developer
// settings on. Installed on PATH as `commonty` by the app.
use commonty_agent::client::Client;
use commonty_agent::commands;
use commonty_agent::proto::{LookChange, PhotosCollage, PhotosCutout, PhotosEdit, PhotosSelect, Request, Service, FOUND_IN};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::process::ExitCode;

// One line on standard output. When whoever read it has gone (`| head -n 1`)
// the rest goes unsaid, and the command still finishes what it was doing
macro_rules! say {
    ($($a:tt)*) => { said(writeln!(std::io::stdout().lock(), $($a)*)) };
}

fn said(r: std::io::Result<()>) {
    match r {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            eprintln!("commonty: standard output: {e}");
            std::process::exit(1);
        }
        _ => {}
    }
}

// Standard output for a file's bytes: when whoever read it has gone there is
// nothing left to do, and the command ends quietly
struct Bytes(std::io::StdoutLock<'static>);

impl Bytes {
    fn new() -> Bytes {
        Bytes(std::io::stdout().lock())
    }
    fn gone<T>(r: std::io::Result<T>) -> std::io::Result<T> {
        if r.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) {
            std::process::exit(0);
        }
        r
    }
}

impl Write for Bytes {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        Bytes::gone(self.0.write(b))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Bytes::gone(self.0.flush())
    }
}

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

type Named = std::collections::BTreeMap<String, String>;

// "2.5-10": from there to there in seconds, either left out
fn trim_asked(v: &str) -> Result<Value, String> {
    let n = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0).ok_or("--trim takes seconds, such as 2.5-10");
    let (from, to) = v.split_once('-').filter(|t| *t != ("", "")).ok_or("--trim takes seconds, such as 2.5-10")?;
    let mut out = json!({});
    for (k, s) in [("from", from), ("to", to)] { if !s.is_empty() { out[k] = n(s)?.into(); } }
    Ok(out)
}

// The words and options that follow a command. An option its row in the
// table does not name is refused, before the command does anything; `--`
// ends the options, for a name that starts with a dash
fn flags(args: &[String], of: &commands::Command) -> Result<(Vec<String>, Named), String> {
    let mut plain = Vec::new();
    let mut named = Named::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            plain.extend(it.cloned());
            break;
        }
        if a == "-" || !a.starts_with('-') {
            plain.push(a.clone());
            continue;
        }
        let o = a.strip_prefix("--").and_then(|f| of.opt(f)).ok_or_else(|| format!("no option {a} here, so nothing was done: {}", of.line()))?;
        let value = if o.value.is_empty() { String::new() } else { it.next().cloned().ok_or(format!("{a} needs a value"))? };
        // one that may be said more than once keeps each, a line for each
        match named.get_mut(o.name).filter(|_| o.value.ends_with("...")) {
            Some(all) => { all.push('\n'); all.push_str(&value); }
            None => { named.insert(o.name.to_string(), value); }
        }
    }
    Ok((plain, named))
}

// Whether a command is asked for its help: `--help` or `-h` where an option
// may be, so not as another's value, nor after `--`
fn wants_help(args: &[String], of: &commands::Command) -> bool {
    let mut it = args.iter().take_while(|a| *a != "--");
    while let Some(a) = it.next() {
        if a == "--help" || a == "-h" {
            return true;
        }
        if a.strip_prefix("--").and_then(|f| of.opt(f)).is_some_and(|o| !o.value.is_empty()) {
            it.next();
        }
    }
    false
}

// The help these words ask for, if they do: everything's, a group's or a
// command's
fn help(args: &[String]) -> Option<String> {
    let asks = |a: &String| a == "--help" || a == "-h";
    let group = args.first()?;
    if asks(group) || (group == "help" && args.len() == 1) {
        return Some(commands::usage());
    }
    let verb = args.get(1)?;
    if asks(verb) && group == "translate" {
        return commands::find(group, "").map(|c| c.help());
    }
    if asks(verb) {
        let help = commands::help(&[group]);
        return (!help.is_empty()).then_some(help);
    }
    let c = commands::find(group, verb)?;
    // what follows the name is ssh's own
    let own = if (c.group, c.verb) == ("computer", "ssh") { args.get(2..3).unwrap_or(&[]) } else { args.get(2..).unwrap_or(&[]) };
    wants_help(own, c).then(|| c.help())
}

// the row of `group` that these words name; the help when there is none
fn row(group: &str, args: &[String]) -> Result<&'static commands::Command, String> {
    args.first().and_then(|v| commands::find(group, v)).ok_or_else(commands::usage)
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
    let what = args.first().map(String::as_str).ok_or_else(commands::usage)?;
    let (plain, named) = flags(&args[1..], row("git", args)?)?;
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
        "wait" => {
            let number = |key: &str| named.get(key).map(|v| v.parse::<u64>().map_err(|_| format!("--{key} is a number"))).transpose();
            let seconds = number("seconds")?.map_or(Ok(60), u32::try_from).map_err(|_| "--seconds is too large")?;
            let req = Request::GitWait { since: number("since")?, seconds };
            req.check()?;
            say!("{}", Client::connect(Service::Git)?.call(&req)?);
            return Ok(());
        }
        "rerun" => {
            let [repo, commit] = plain.as_slice() else { return Err("git rerun <repo> <commit> [--all]".into()) };
            let req = Request::GitRerun { repo: repo_arg(std::slice::from_ref(repo))?, commit: commit.clone(), all: named.contains_key("all") };
            req.check()?;
            say!("{}", Client::connect(Service::Git)?.call(&req)?);
            return Ok(());
        }
        "workflows" => {
            let req = Request::GitWorkflows { repo: repo_arg(&plain)?, at: named.get("ref").cloned() };
            req.check()?;
            say!("{}", Client::connect(Service::Git)?.call(&req)?);
            return Ok(());
        }
        "run-workflow" => {
            let [repo, workflow, given @ ..] = plain.as_slice() else { return Err("git run-workflow <repo> <workflow> [name=value ...] [--ref <branch or tag>]".into()) };
            let inputs = given.iter().map(|g| g.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())).ok_or(format!("{g}: an input is name=value"))).collect::<Result<_, _>>()?;
            let req = Request::GitRunWorkflow { repo: repo_arg(std::slice::from_ref(repo))?, workflow: workflow.clone(), at: named.get("ref").cloned(), inputs };
            req.check()?;
            say!("{}", Client::connect(Service::Git)?.call(&req)?);
            return Ok(());
        }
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
            let mut out = Bytes::new();
            if c.take(&mut out, size)? != size {
                return Err("the output ended early".into());
            }
            return out.flush().map_err(|e| e.to_string());
        }
        "run-delete" => match plain.as_slice() {
            [r, run] => Request::GitRunDelete { repo: repo_arg(std::slice::from_ref(r))?, run: run.clone() },
            _ => return Err("git run-delete <repo> <run>".into()),
        },
        _ => return Err(commands::usage()),
    };
    req.check()?;
    let mut c = Client::connect(Service::Git)?;
    let v = c.call(&req)?;
    match v.as_array() {
        Some(list) if what == "secrets" => list.iter().for_each(|k| say!("{}", safe(k["name"].as_str().unwrap_or("")))),
        // none is Commonty's own choice
        _ if what == "on-failure" => say!("{}", v["onFailure"].as_str().unwrap_or("default")),
        _ if v["waiting"].is_number() => {
            let (waiting, boxes) = (v["waiting"].as_u64().unwrap_or(0), v["boxes"].as_u64().unwrap_or(0));
            if waiting > 0 {
                say!("No longer listed. {waiting} of {boxes} boxes have not answered yet: each removes it when it does.");
            }
            if v["finished"] == false {
                say!("No longer listed. Removing it is not finished: it goes on at your next look.");
            }
        }
        Some(list) => list.iter().for_each(|m| say!("{}", show_repo(m))),
        None if v.is_object() => say!("{}", show_repo(&v)),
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
        say!(
            "{}  {}  {}  {}",
            safe(r["tag"].as_str().unwrap_or("")),
            when(r["created"].as_u64().unwrap_or(0)),
            safe(r["name"].as_str().unwrap_or("")),
            marks.join(",")
        );
        for a in r["assets"].as_array().into_iter().flatten() {
            say!("    {:>12}  {}", a["size"].as_u64().unwrap_or(0), safe(a["name"].as_str().unwrap_or("")));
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
        let up = Request::GitLfsUpload { repo: repo.clone(), oid: oid.clone(), size, draft: named.contains_key("draft") };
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
        say!(
            "{}  {}  {}  {}",
            safe(p["kind"].as_str().unwrap_or("")),
            safe(p["name"].as_str().unwrap_or("")),
            safe(p["version"].as_str().unwrap_or("")),
            when(p["published"].as_u64().unwrap_or(0)),
        );
        for f in p["files"].as_array().into_iter().flatten() {
            say!("    {:>12}  {}", f["size"].as_u64().unwrap_or(0), safe(f["name"].as_str().unwrap_or("")));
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
    say!("{} {} {}", safe(v["kind"].as_str().unwrap_or("")), safe(v["name"].as_str().unwrap_or("")), safe(v["version"].as_str().unwrap_or("")));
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
        let mut out = Bytes::new();
        if c.take(&mut out, size)? != size {
            return Err("the file came short".into());
        }
        return out.flush().map_err(|e| e.to_string());
    }
    whole(&mut c, size, &to)
}

// a file's bytes to `to`, whole or not at all, over one already there
fn whole(c: &mut Client, size: u64, to: &str) -> Result<(), String> {
    let tmp = format!("{to}.commonty-part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{tmp}: {e}"))?;
    let got = c.take(&mut f, size);
    drop(f);
    if got.as_ref().is_ok_and(|&n| n == size) {
        std::fs::rename(&tmp, to).map_err(|e| format!("{to}: {e}"))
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
            say!("{}  {} -> {}", s("uses"), s("commit"), s("latest"));
        } else {
            say!("{}  {}  {}  {}", s("uses"), s("commit"), s("source"), s("at"));
        }
    }
    Ok(())
}

// one pin made or moved: uses, commit, where its code is
fn pin(req: Request) -> Result<(), String> {
    req.check()?;
    let p = Client::connect(Service::Git)?.call(&req)?;
    let s = |k: &str| safe(p[k].as_str().unwrap_or(""));
    say!("{}  {}  {}  {}", s("uses"), s("commit"), s("source"), s("at"));
    Ok(())
}

// a repository's CI caches, newest first: scope, key, size
fn caches(repo: &str) -> Result<(), String> {
    let req = Request::GitCaches { repo: repo.to_string() };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    for e in v.as_array().into_iter().flatten() {
        say!(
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
        say!(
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
        say!(
            "required check {}: {}",
            r["name"].as_str().unwrap_or(""),
            if r["passed"] == true { "passes" } else { "does not pass" }
        );
    }
    Ok(())
}

// one run of the list, a line; `-` where it has no id: a run still going, or
// a workflow file that could not start, whose line says why
fn run_line(r: &Value) -> String {
    let s = |k: &str| safe(r[k].as_str().unwrap_or(""));
    let id = r["run"].as_str().unwrap_or("-");
    let last = if r["why"].is_string() { s("why").replace('\n', " ") } else { s("job") };
    format!("{id}  {}  {}  {last}", s("conclusion"), s("workflow"))
}

// a repository's CI runs, newest first: id, conclusion, workflow and job,
// then each output
fn runs(repo: &str) -> Result<(), String> {
    let req = Request::GitRuns { repo: repo.to_string() };
    req.check()?;
    let v = Client::connect(Service::Git)?.call(&req)?;
    let mut list: Vec<&Value> = v.as_array().into_iter().flatten().collect();
    // what has no record yet comes first, in the app's order
    list.sort_by_key(|r| std::cmp::Reverse(r["started"].as_u64().unwrap_or(if r["live"] == true { u64::MAX } else { 0 })));
    for r in list {
        say!("{}", run_line(r));
        for o in r["outputs"].as_array().into_iter().flatten() {
            say!("    {:>12}  {}", o["size"].as_u64().unwrap_or(0), o["name"].as_str().unwrap_or(""));
        }
    }
    Ok(())
}

fn files(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).ok_or_else(commands::usage)?;
    let (plain, named) = flags(&args[1..], row("files", args)?)?;
    match what {
        "list" => {
            let req = Request::FilesList { prefix: plain.first().cloned() };
            req.check()?;
            let v = Client::connect(Service::Files)?.call(&req)?;
            for f in v.as_array().into_iter().flatten() {
                say!(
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
            let dest = plain.get(1).cloned().unwrap_or_else(|| name.rsplit('/').next().unwrap_or(&name).to_string());
            let force = named.contains_key("force");
            let req = Request::FilesGet { name };
            req.check()?;
            if dest != "-" && !force && std::path::Path::new(&dest).symlink_metadata().is_ok() {
                return Err(there(std::path::Path::new(&dest)));
            }
            let mut c = Client::connect(Service::Files)?;
            let size = c.call(&req)?["size"].as_u64().unwrap_or(0);
            if dest == "-" {
                let mut out = Bytes::new();
                c.take(&mut out, size)?;
                out.flush().map_err(|e| e.to_string())
            } else if force {
                whole(&mut c, size, &dest)
            } else {
                take_to(&mut c, size, std::path::Path::new(&dest), false)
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
            let name = plain.first().ok_or("which file?")?.clone();
            let req = Request::FilesDelete { name: name.clone() };
            req.check()?;
            if named.contains_key("dry-run") {
                let v = Client::connect(Service::Files)?.call(&Request::FilesList { prefix: Some(name.clone()) })?;
                let file = v.as_array().into_iter().flatten().find(|f| f["name"] == name.as_str()).ok_or(format!("{name}: no such file"))?;
                say!("would delete {} ({} bytes)", safe(&name), file["size"].as_u64().unwrap_or(0));
                return Ok(());
            }
            Client::connect(Service::Files)?.call(&req)?;
            Ok(())
        }
        _ => Err(commands::usage()),
    }
}

fn mail(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).ok_or_else(commands::usage)?;
    let (plain, named) = flags(&args[1..], row("mail", args)?)?;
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
                say!(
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
            say!("From: {}", one(if e["fromAddress"].is_string() { &e["fromAddress"] } else { &e["from"] }));
            say!("To: {}", one(&e["to"]));
            say!("Date: {}", one(&e["date"]));
            say!("Subject: {}\n", one(&e["subject"]));
            say!("{}", safe(v["text"].as_str().unwrap_or("")));
            for a in v["attachments"].as_array().into_iter().flatten() {
                say!("[attached: {}]", one(&a["name"]));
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
        _ => Err(commands::usage()),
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

const PICTURES: &[&str] = &["jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "avif", "jxl", "tif", "tiff", "dng", "nef", "cr2", "cr3", "arw", "raf", "orf", "rw2",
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

fn there(dest: &std::path::Path) -> String {
    format!("{}: already there (--force to replace it)", dest.display())
}

// one file's bytes into `dest` whole, or nothing left there
fn take_to(c: &mut Client, size: u64, dest: &std::path::Path, overwrite: bool) -> Result<(), String> {
    let mut f = create(dest, overwrite).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => there(dest),
        _ => format!("{}: {e}", dest.display()),
    })?;
    let got = c.take(&mut f, size);
    drop(f);
    if got.as_ref().is_ok_and(|&n| n == size) {
        Ok(())
    } else {
        let _ = std::fs::remove_file(dest);
        Err(got.err().unwrap_or("the file came short".into()))
    }
}

// how a Live Photo's film plays; none of it where nothing is said
fn motion(named: &Named) -> Result<Option<Value>, String> {
    let mut m = serde_json::Map::new();
    if let Some(e) = named.get("effect") { m.insert("effect".into(), if e == "none" { Value::Null } else { json!(e) }); }
    if named.get("trim").is_some_and(|t| t == "none") { m.insert("trim".into(), Value::Null); }
    if let Some(s) = named.get("sound") { m.insert("sound".into(), json!(match s.as_str() { "on" => true, "off" => false, _ => return Err("--sound is on or off".into()) })); }
    Ok((!m.is_empty()).then_some(Value::Object(m)))
}

// `photos edit`: each option that is a number, and the tool of photos.edit it
// belongs to, with its name there
const EDITS: &[(&str, &str, &str)] = &[
    ("exposure", "adjust", "exposure"),
    ("auto", "adjust", "auto"),
    ("contrast", "adjust", "contrast"),
    ("highlights", "adjust", "highlights"),
    ("shadows", "adjust", "shadows"),
    ("whites", "adjust", "whites"),
    ("blacks", "adjust", "blacks"),
    ("temperature", "adjust", "temperature"),
    ("tint", "adjust", "tint"),
    ("vibrance", "adjust", "vibrance"),
    ("saturation", "adjust", "saturation"),
    ("clarity", "adjust", "clarity"),
    ("dehaze", "adjust", "dehaze"),
    ("sharpen", "adjust", "sharpen"),
    ("noise", "adjust", "noise"),
    ("vertical", "crop", "vertical"), ("horizontal", "crop", "horizontal"), ("turns", "crop", "turns"),
    ("vignette", "vignette", "amount"), ("vignette-size", "vignette", "size"), ("vignette-soft", "vignette", "soft"), ("grain", "grain", "amount"), ("grain-size", "grain", "size"),
    ("auto", "adjust", "auto"), ("contrast", "adjust", "contrast"), ("highlights", "adjust", "highlights"), ("shadows", "adjust", "shadows"), ("whites", "adjust", "whites"), ("blacks", "adjust", "blacks"), ("temperature", "adjust", "temperature"), ("tint", "adjust", "tint"), ("vibrance", "adjust", "vibrance"), ("saturation", "adjust", "saturation"), ("clarity", "adjust", "clarity"), ("dehaze", "adjust", "dehaze"), ("sharpen", "adjust", "sharpen"), ("noise", "adjust", "noise"),
];
// those that are more than a number, as JSON
const SHAPES: &[(&str, &str)] = &[("curves", "adjust"), ("mixer", "adjust"), ("masks", "adjust")];

// numbers with commas between, as many as are wanted
fn numbers<const N: usize>(s: &str) -> Option<[f64; N]> {
    let v = s.split(',').map(|n| n.trim().parse().ok().filter(|n: &f64| n.is_finite())).collect::<Option<Vec<f64>>>()?;
    v.try_into().ok()
}

// and what of Crop is no plain number (photos-render, crop.rs)
fn crop_asked(named: &Named) -> Result<serde_json::Map<String, Value>, String> {
    let (mut to, mut auto) = (serde_json::Map::new(), Vec::new());
    match named.get("straighten").map(String::as_str) {
        Some("auto") => auto.push("straighten"),
        Some(v) => { let [n] = numbers(v).ok_or("--straighten takes degrees, or auto")?; to.insert("straighten".into(), n.into()); }
        None => {}
    }
    if named.contains_key("perspective") { auto.push("perspective"); }
    if !auto.is_empty() { to.insert("auto".into(), json!(auto)); }
    if let Some(v) = named.get("flip") {
        to.insert("flip".into(), match v.as_str() { "on" => true, "off" => false, _ => return Err("--flip takes on or off".into()) }.into());
    }
    if let Some(v) = named.get("shape") { to.insert("shape".into(), v.as_str().into()); }
    if let Some(v) = named.get("frame") {
        to.insert("frame".into(), if v == "off" { Value::Null } else { let [x, y, w, h] = numbers(v).ok_or("--frame takes x,y,width,height from 0 to 1, or off")?; json!({ "x": x, "y": y, "w": w, "h": h }) });
    }
    if let Some(all) = named.get("guide") {
        let line = |s: &str| {
            let (kind, at) = s.split_once(':').map_or((None, s), |(k, at)| (Some(k), at));
            let [a, b, c, d] = numbers(at)?;
            let mut g = json!({ "from": [a, b], "to": [c, d] });
            if let Some(k) = kind { g["kind"] = k.into(); }
            Some(g)
        };
        let list = if all == "off" { Vec::new() } else { all.lines().map(line).collect::<Option<Vec<_>>>().ok_or("--guide takes a line as x,y,x,y from 0 to 1, with upright: or level: before it, or off")? };
        to.insert("guides".into(), list.into());
    }
    Ok(to)
}

// "x,y,..." as places
fn places(v: &str) -> Result<Vec<serde_json::Value>, String> {
    let n = v.split(',').map(|n| n.trim().parse::<f64>().ok().filter(|n| n.is_finite())).collect::<Option<Vec<_>>>().filter(|n| n.len() % 2 == 0).ok_or("places are numbers in twos, x,y")?;
    Ok(n.chunks(2).map(|p| serde_json::json!({ "x": p[0], "y": p[1] })).collect())
}
fn place(v: &str) -> Result<serde_json::Value, String> { let mut p = places(v)?; if p.len() == 1 { Ok(p.remove(0)) } else { Err("one place is x,y".into()) } }

// a picture that came with an answer, to a file or standard output
fn picture(c: &mut Client, size: u64, dest: &str, overwrite: bool) -> Result<(), String> {
    if dest != "-" { return take_to(c, size, std::path::Path::new(dest), overwrite); }
    let mut out = Bytes::new();
    c.take(&mut out, size)?;
    out.flush().map_err(|e| e.to_string())
}

// and Filters': a look or another photo's colours, at one strength
fn filters_asked(named: &Named) -> Result<serde_json::Map<String, Value>, String> {
    let mut to = serde_json::Map::new();
    let mut set = |tool: &str, key: &str, v: &String| -> Result<(), String> {
        let mut o = json!({ key: v });
        if let Some(s) = named.get("strength") { let [s] = numbers(s).ok_or("--strength takes a number from 0 to 200")?; o["strength"] = s.into(); }
        to.insert(tool.into(), o);
        Ok(())
    };
    match (named.get("look"), named.get("match")) {
        (Some(_), Some(_)) => return Err("--look or --match, not both".into()),
        (Some(l), None) if l == "off" => { to.insert("look".into(), Value::Null); }
        (Some(l), None) => set("look", "name", l)?,
        (None, Some(id)) => set("match", "id", id)?,
        (None, None) => if let Some(s) = named.get("strength") { let [s] = numbers(s).ok_or("--strength takes a number from 0 to 200")?; to.insert("look".into(), json!({ "strength": s })); }
    }
    Ok(to)
}

// "4GB", "500 MB", "none"
fn zip_size(s: &str) -> Result<u64, String> {
    let s = s.trim().to_uppercase();
    if s == "NONE" { return Ok(0); }
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let each = match s[end..].trim() { "MB" | "M" => 1e6, "GB" | "G" => 1e9, _ => return Err("a size like 4GB or 500MB, or none for one zip".into()) };
    s[..end].parse::<f64>().ok().filter(|n| *n * each >= 1e8 && *n * each <= 1e15).map(|n| (n * each) as u64).ok_or_else(|| "a zip is at least 100MB".into())
}

// the app writes the zips and goes on without this command: it only tells how far it is
fn export_zips(named: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
    for o in ["from", "until", "search", "edited", "developed", "format", "size"] {
        if named.contains_key(o) { return Err(format!("--{o} is not for zips: leave out --to")); }
    }
    let (album, year) = (named.get("album").cloned(), named.get("year").map(|y| y.parse::<i32>().map_err(|_| "a year like 2026")).transpose()?);
    if !named.contains_key("all") && album.is_none() && year.is_none() { return Err("say --all, --album or --year".into()); }
    let folder = std::path::PathBuf::from(named.get("to").ok_or("into which folder?")?);
    std::fs::create_dir_all(&folder).and_then(|()| folder.canonicalize()).map_err(|e| format!("{}: {e}", folder.display())).and_then(|folder| {
        // (Windows' long form of a path is not one to show)
        let to = folder.to_str().map(|t| t.strip_prefix(r"\\?\").unwrap_or(t).to_string()).ok_or("a folder whose name is text")?;
        let req = Request::PhotosExportZips { to, album, year, size: named.get("zip-size").map_or(Ok(4_000_000_000), |s| zip_size(s))? };
        req.check()?;
        let mut c = Client::connect(Service::Photos)?;
        c.call(&req)?;
        let v = loop {
            let v = c.call(&Request::PhotosExportState)?;
            eprint!("\r{} of {}", v["done"], v["total"]);
            if v["running"] != true && (v["over"] == true || !v["stage"].as_str().unwrap_or_default().is_empty()) { break v; }
            std::thread::sleep(std::time::Duration::from_secs(1));
        };
        eprintln!();
        for m in v["missing"].as_array().into_iter().flatten() { eprintln!("{}: {}", safe(m["file"].as_str().unwrap_or("")), safe(m["why"].as_str().unwrap_or(""))); }
        say!("{} of {} exported to {}", v["written"], v["total"], safe(v["folder"].as_str().unwrap_or("")));
        if v["over"] != true { return Err(format!("{}; it goes on by itself, or from Export in Photos", safe(v["stage"].as_str().unwrap_or("")))); }
        match v["missed"].as_u64().unwrap_or(0) { 0 => Ok(()), n => Err(format!("{n} could not be read")) }
    })
}

// what `photos edit` puts on a photo, as photos.edit has it
fn marks(named: &Named) -> Result<Option<Value>, String> {
    let numbers = |v: &str, n: usize| -> Result<Vec<f64>, String> {
        let all: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse().ok()).filter(|x: &f64| x.is_finite()).collect();
        if all.len() == n && v.split(',').count() == n { Ok(all) } else { Err(format!("{v} is not {n} numbers with commas between")) }
    };
    let mut all = Vec::new();
    if let Some(v) = named.get("cover") { let n = numbers(v, 4)?; all.push(json!({ "kind": "cover", "rect": { "x": n[0], "y": n[1], "w": n[2], "h": n[3] } })); }
    let at = named.get("at").map(|v| numbers(v, 2)).transpose()?.unwrap_or(vec![0.5, 0.5]);
    let at = json!({ "x": at[0], "y": at[1] });
    if let Some(of) = named.get("sticker") { all.push(json!({ "kind": "sticker", "of": of, "at": at })); }
    if let Some(t) = named.get("text") { all.push(json!({ "kind": "words", "text": t, "at": at, "font": "inter", "weight": 800, "color": "#FFFFFF", "shadow": { "color": "#00000099", "y": 0.03, "soft": 0.12 } })); }
    if let Some(f) = named.get("marks") {
        let v: Value = serde_json::from_slice(&std::fs::read(f).map_err(|e| format!("{f}: {e}"))?).map_err(|e| format!("{f}: {e}"))?;
        // (in place of all there are: said alone)
        if v.is_object() && all.is_empty() { return Ok(Some(v)); }
        all.extend(v.as_array().ok_or("a list of marks")?.iter().cloned());
    }
    Ok((!all.is_empty()).then(|| all.into()))
}

fn number(v: &str) -> Result<serde_json::Value, String> { v.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(Into::into).ok_or_else(|| format!("not a number: {v}")) }

// what of `photos edit` is a person's: photos.edit's "portrait"
fn portrait(named: &std::collections::BTreeMap<String, String>) -> Result<Option<serde_json::Value>, String> {
    let mut one = serde_json::Map::new();
    for group in ["skin", "plump", "eyes", "teeth", "brows", "hair", "makeup", "face", "nose", "mouth", "body"] {
        let Some(all) = named.get(group) else { continue };
        let mut sliders = serde_json::Map::new();
        for s in all.split(',') {
            let (name, v) = s.split_once('=').ok_or_else(|| format!("--{group} takes name=value"))?;
            // 40, or what is painted with its colour and style: 40/#a8323e/matt
            let (name, mut v) = (name.trim(), v.split('/').map(str::trim));
            let (slider, side) = name.split_once('.').unwrap_or((name, "much"));
            let mut how = serde_json::Map::new();
            how.insert(side.into(), number(v.next().unwrap_or_default())?);
            for more in v { how.insert(if more.starts_with('#') || more == "own" { "colour" } else { "style" }.into(), more.into()); }
            let to = sliders.entry(slider).or_insert_with(|| json!({}));
            for (k, v) in how { to[k] = v; }
        }
        one.insert(group.into(), sliders.into());
    }
    if let Some(v) = named.get("smooth") { one.entry("skin").or_insert_with(|| json!({}))["smooth"] = number(v)?; }
    if let Some(v) = named.get("face-look") {
        // Evening, or Evening/70; "none" takes it off
        let (name, much) = v.split_once('/').map_or((v.as_str(), None), |(n, k)| (n, Some(k)));
        // (or the makeup in another photo: from:<id>/70)
        one.insert("look".into(), match (name.trim(), much) { (n, k) if n.starts_with("from:") => { let mut l = json!({ "from": n[5..].trim() }); if let Some(k) = k { l["much"] = number(k)?; } l } ("none", None) => serde_json::Value::Null, ("", Some(k)) => json!({ "much": number(k)? }), (n, None) => n.into(), (n, Some(k)) => json!({ "name": n, "much": number(k)? }) });
    }
    if let Some(v) = named.get("ready-shape") { let (name, much) = v.split_once('/').unwrap_or((v, "100")); one.insert("shape".into(), json!({ "name": name.trim(), "much": number(much)? })); }
    if let Some(v) = named.get("retouch") { one.insert("auto".into(), number(v)?); }
    let numbers = |v: &str| v.split(',').map(number).collect::<Result<Vec<_>, _>>();
    let line = |v: &str| { let n = numbers(v)?; if n.len() < 3 || n.len() % 2 == 0 { return Err("a brush line is r,x,y,...".to_string()); } Ok(json!([{ "r": n[0], "at": n[1..].chunks(2).collect::<Vec<_>>() }])) };
    if let Some(v) = named.get("spots") {
        let n = numbers(v)?;
        if n.len() % 3 != 0 { return Err("--spots takes x,y,r for each".into()); }
        one.insert("spots".into(), n.chunks(3).collect::<Vec<_>>().into());
    }
    if let Some(v) = named.get("conceal") { one.insert("conceal".into(), line(v)?); }
    if let Some(v) = named.get("dye") {
        // a brush line with its colour, and how strong: r,x,y,.../#8a4a2a/60
        let mut parts = v.split('/');
        let mut l = line(parts.next().unwrap_or_default())?;
        l[0]["colour"] = parts.next().ok_or("--dye takes r,x,y,.../#colour/strength")?.trim().into();
        if let Some(k) = parts.next() { l[0]["much"] = number(k)?; }
        one.insert("dye".into(), l);
    }
    if let Some(v) = named.get("points") {
        // chin=0/0.1,eye.out.left=-0.05/0; 0 puts one back
        let mut all = serde_json::Map::new();
        for s in v.split(',') {
            let (name, by) = s.split_once('=').ok_or("--points takes name=across/down")?;
            let by = by.split('/').map(number).collect::<Result<Vec<_>, _>>()?;
            all.insert(name.trim().into(), if by.len() == 1 && by[0] == 0.0 { serde_json::Value::Null } else { json!(by) });
        }
        one.insert("points".into(), all.into());
    }
    if let Some(v) = named.get("push") { one.insert("push".into(), line(v)?); }
    let who = named.get("person");
    if who.is_some() && one.is_empty() { return Err("say what to do with this person".into()); }
    let mut all = Vec::new();
    if !one.is_empty() {
        one.insert("person".into(), match who.map(String::as_str) { None | Some("all") => "all".into(), Some(n) => n.parse::<u32>().map_err(|_| "--person takes a number, or all")?.into() });
        all.push(serde_json::Value::Object(one));
    }
    if let Some(v) = named.get("hold") { all.push(json!({ "hold": line(v)? })); }
    Ok((!all.is_empty()).then(|| all.into()))
}

// what a photo is copied as: `--format` and `--size`
fn copied(named: &std::collections::BTreeMap<String, String>) -> Result<(Option<String>, Option<u32>), String> {
    Ok((named.get("format").cloned(), named.get("size").map(|s| s.parse().map_err(|_| "a size is a number of pixels")).transpose()?))
}

fn photos(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).ok_or_else(commands::usage)?;
    if what == "find" {
        return find(&args[1..], row("photos", args)?, Some(Service::Photos));
    }
    let (plain, named) = flags(&args[1..], row("photos", args)?)?;
    let opt_date = |k: &str| named.get(k).map(|d| date(d)).transpose();
    let to_end = |t: Option<i64>| t.map(|t| t + 86_399);
    match what {
        "list" => {
            let req = Request::PhotosList {
                view: ["favourites", "archived"].into_iter().find(|v| named.contains_key(*v)).map(|v| if v == "archived" { "archive" } else { v }.into()),
                album: named.get("album").cloned(),
                from: opt_date("from")?,
                to: to_end(opt_date("until")?),
                text: named.get("search").cloned(),
                kind: if named.contains_key("videos") { Some("video".into()) } else if named.contains_key("photos") { Some("photo".into()) } else { None },
                person: named.get("person").cloned(),
                looks_like: named.get("looks-like").cloned(),
                limit: named.get("limit").map(|l| l.parse().map_err(|_| "a limit is a number")).transpose()?,
                after: None,
            };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            for p in v["photos"].as_array().into_iter().flatten() {
                say!("{}  {}  {:5}  {}", p["id"].as_str().unwrap_or(""), when(p["taken"].as_i64().unwrap_or(0).max(0) as u64),
                    p["media"].as_str().unwrap_or(""), safe(p["name"].as_str().unwrap_or("")));
            }
            if v["more"] == true {
                eprintln!("(more: narrow it, or raise --limit)");
            }
            Ok(())
        }
        "get" => {
            let id = plain.first().ok_or("which photo?")?.clone();
            let kind = ["edited", "developed", "corrected", "still", "film", "quiet", "screen", "grid"].into_iter().find(|k| named.contains_key(*k)).unwrap_or("original");
            let (format, size) = copied(&named)?;
            let req = Request::PhotosGet { id, what: kind.into(), format, size };
            req.check()?;
            let mut c = Client::connect(Service::Photos)?;
            let v = c.call(&req)?;
            let size = v["size"].as_u64().unwrap_or(0);
            let dest = plain.get(1).cloned().unwrap_or_else(|| safe_name(v["name"].as_str().unwrap_or("")));
            if dest == "-" {
                let mut out = Bytes::new();
                c.take(&mut out, size)?;
                return out.flush().map_err(|e| e.to_string());
            }
            take_to(&mut c, size, std::path::Path::new(&dest), named.contains_key("force"))
        }
        "text" => {
            let req = Request::PhotosText { id: plain.first().ok_or("which photo?")?.clone() };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            if named.contains_key("json") {
                say!("{v}");
                return Ok(());
            }
            for l in v["lines"].as_array().into_iter().flatten() {
                say!("{}", safe(l["text"].as_str().unwrap_or("")));
            }
            if v["read"] != true {
                eprintln!("(not read yet)");
            }
            Ok(())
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
            say!("{added} added, {already} already there, of {}", files.len());
            if failed > 0 { Err(format!("{failed} not imported")) } else { Ok(()) }
        }
        "export" if named.contains_key("to") => export_zips(&named),
        "export" => {
            let (format, size) = copied(&named)?;
            // said before the folder is made
            Request::PhotosGet { id: "0".repeat(64), what: "original".into(), format: format.clone(), size }.check()?;
            let folder = std::path::PathBuf::from(plain.first().ok_or("into which folder?")?);
            std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            let req = Request::PhotosExport {
                album: named.get("album").cloned(),
                from: opt_date("from")?,
                to: to_end(opt_date("until")?),
                text: named.get("search").cloned(),
                all: named.contains_key("all"),
            };
            req.check()?;
            let mut c = Client::connect(Service::Photos)?;
            let ids: Vec<String> = c.call(&req)?["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect();
            let kind = ["edited", "developed"].into_iter().find(|k| named.contains_key(*k)).unwrap_or("original");
            for (n, id) in ids.iter().enumerate() {
                let v = c.call(&Request::PhotosGet { id: id.clone(), what: kind.into(), format: format.clone(), size })?;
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
            say!("{} exported to {}", ids.len(), folder.display());
            Ok(())
        }
        "albums" | "people" => {
            let v = Client::connect(Service::Photos)?.call(if what == "people" { &Request::PhotosPeople } else { &Request::PhotosAlbums })?;
            for a in v.as_array().into_iter().flatten() {
                say!("{}  {:>6}  {}", a["id"].as_str().unwrap_or(""), a["count"].as_u64().unwrap_or(0), safe(a["name"].as_str().unwrap_or("")));
            }
            Ok(())
        }
        "fonts" => {
            let v = Client::connect(Service::Photos)?.call(&Request::FontsList)?;
            for f in v["fonts"].as_array().into_iter().flatten() {
                say!("{:<36}  {:<12}  {}", f["id"].as_str().unwrap_or(""), f["kind"].as_str().unwrap_or(""), safe(f["name"].as_str().unwrap_or("")));
            }
            Ok(())
        }
        "memories" => {
            let day = |k: &str| named.get(k).cloned();
            let req = Request::PhotosMemories { day: day("day"), from: day("from"), to: day("until") };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            let ids = |v: &serde_json::Value, before: &str| {
                for i in v["ids"].as_array().into_iter().flatten() { say!("{before}{}", i.as_str().unwrap_or("")); }
            };
            ids(&v, "");
            for m in v["memories"].as_array().into_iter().flatten() {
                let t = |k: &str| safe(m[k].as_str().unwrap_or(""));
                say!("{} to {}  {:>2}  {}", t("from"), t("to"), m["ids"].as_array().map_or(0, Vec::len), t("title"));
                ids(m, "  ");
            }
            Ok(())
        }
        "video" => {
            let day = |k: &str| named.get(k).cloned().ok_or(format!("--{k} which day?"));
            let mut music = match named.get("music") { Some(f) => Some(std::fs::File::open(f).map_err(|e| format!("{f}: {e}"))?), None => None };
            let size = music.as_ref().map(|f| f.metadata().map(|m| m.len())).transpose().map_err(|e| e.to_string())?.unwrap_or(0);
            let req = Request::PhotosVideo { from: day("from")?, to: day("until")?, title: named.get("title").cloned(), size };
            req.check()?;
            let mut c = Client::connect(Service::Photos)?;
            let v = match &mut music { Some(f) if size > 0 => c.call_with(&req, f)?, _ => c.call(&req)? };
            say!("{}", v["id"].as_str().unwrap_or(""));
            Ok(())
        }
        "collages" => {
            let of = plain.first().cloned();
            let req = Request::PhotosCollages { of: of.clone(), kind: None, page: None };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            if of.is_some() { say!("{}", serde_json::to_string_pretty(&v["collage"]).map_err(|e| e.to_string())?); return Ok(()) }
            let text = |v: &Value| safe(v.as_str().unwrap_or(""));
            for k in ["templates", "sizes"] {
                if !named.contains_key(k) { continue; }
                for t in v[k].as_array().into_iter().flatten() { say!("{:<20}  {}", text(&t["id"]), text(&t["name"])); }
                return Ok(());
            }
            for c in v["collages"].as_array().into_iter().flatten() {
                say!("{}  {:>4}  {}", text(&c["id"]), c["photos"].as_u64().unwrap_or(0), text(&c["title"]));
            }
            Ok(())
        }
        "collage" => {
            let save = named.get("save").map(std::path::Path::new);
            let kind = save.map(|f| match f.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
                "jpg" | "jpeg" => Ok("jpeg"), "png" => Ok("png"), "pdf" => Ok("pdf"), "mp4" => Ok("mp4"),
                _ => Err("a collage is saved as .jpg, .png, .pdf or .mp4"),
            }).transpose()?;
            // (said before one is made, not after)
            if let Some(f) = save.filter(|f| f.exists() && !named.contains_key("force")) { return Err(format!("{} is already there: add --force to replace it", f.display())); }
            let set = named.get("set").map(|f| -> Result<Value, String> {
                let text = if f == "-" { let mut t = String::new(); std::io::stdin().read_to_string(&mut t).map_err(|e| e.to_string())?; t } else { std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))? };
                serde_json::from_str(&text).map_err(|e| format!("{f}: {e}"))
            }).transpose()?;
            let get = |k: &str| named.get(k).cloned();
            let ask = PhotosCollage { of: get("of"), ids: plain.clone(), template: get("template"), size: get("size"), title: get("title"), set };
            let only_saved = ask.of.is_some() && save.is_some() && ask == PhotosCollage { of: ask.of.clone(), ..PhotosCollage::default() };
            let mut c = Client::connect(Service::Photos)?;
            let id = if only_saved { ask.of.clone().unwrap_or_default() } else {
                let req = Request::PhotosCollage(ask);
                req.check()?;
                c.call(&req)?["id"].as_str().unwrap_or("").to_string()
            };
            say!("{id}");
            let (Some(dest), Some(kind)) = (save, kind) else { return Ok(()) };
            let req = Request::PhotosCollages { of: Some(id), kind: Some(kind.into()), page: None };
            req.check()?;
            let v = c.call(&req)?;
            take_to(&mut c, v["size"].as_u64().unwrap_or(0), dest, named.contains_key("force"))
        }
        "cutout" => {
            let [id, selection] = &plain[..] else { return Err("which photo, and which selection?".into()) };
            let req = Request::PhotosCutout(PhotosCutout { id: id.clone(), selection: selection.clone(), outline: named.get("outline").cloned() });
            req.check()?;
            say!("{}", safe(Client::connect(Service::Photos)?.call(&req)?["id"].as_str().unwrap_or("")));
            Ok(())
        }
        "stickers" => {
            let v = Client::connect(Service::Photos)?.call(&Request::PhotosStickers)?;
            for s in v["sets"].as_array().into_iter().flatten() { say!("set:{}", safe(s["name"].as_str().unwrap_or(""))); }
            for s in v["own"].as_array().into_iter().flatten() { say!("{}", safe(s["of"].as_str().or(s["id"].as_str()).unwrap_or(""))); }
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
        "edit" => {
            let id = plain.first().ok_or("which photo?")?.clone();
            if plain.len() > 1 && (named.contains_key("was") || named.contains_key("preview")) { return Err("--was and --preview are for one photo".into()); }
            let mut tools = serde_json::Map::new();
            for (option, tool, name) in EDITS {
                let Some(v) = named.get(*option) else { continue };
                let n: f64 = v.parse().ok().filter(|n: &f64| n.is_finite()).ok_or_else(|| format!("--{option} takes a number"))?;
                // (a whole one as it is said: turns are counted)
                tools.entry(*tool).or_insert_with(|| serde_json::json!({}))[*name] = v.parse::<i64>().map_or(n.into(), Value::from);
            }
            for (name, v) in crop_asked(&named)? { tools.entry("crop").or_insert_with(|| json!({}))[name] = v; }
            if let Some(n) = named.get("sharper") { tools.insert("sharper".into(), n.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or("--sharper takes a number")?.into()); }
            let removes: Vec<serde_json::Value> = [
                named.get("remove").map(|s| {
                    let which = named.get("result").map_or(Ok(1), |r| r.parse::<u64>().ok().filter(|r| (1..=3).contains(r)).ok_or("--result is 1, 2 or 3"))?;
                    Ok::<_, String>(serde_json::json!({ "selection": s, "which": which - 1, "shadow": !named.contains_key("keep-shadow") }))
                }),
                named.get("spot").map(|p| Ok(serde_json::json!({ "spot": place(p)? }))),
                named.contains_key("put-back").then(|| Ok(serde_json::json!({ "back": true }))),
            ].into_iter().flatten().collect::<Result<_, _>>()?;
            if removes.len() > 1 { return Err("one of --remove, --spot and --put-back at a time".into()); }
            if named.contains_key("result") && !named.contains_key("remove") { return Err("--result goes with --remove".into()); }
            if named.contains_key("keep-shadow") && !named.contains_key("remove") { return Err("--keep-shadow goes with --remove".into()); }
            if let Some(r) = removes.into_iter().next() { tools.insert("remove".into(), r); }
            let behind: Vec<serde_json::Value> = [
                named.get("background-blur").map(|n| n.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| serde_json::json!({ "blur": n })).ok_or("--background-blur takes a number")),
                named.get("background").map(|c| Ok(serde_json::json!({ "colour": c }))),
                named.get("background-photo").map(|p| Ok(serde_json::json!({ "photo": p }))),
                named.contains_key("keep-background").then_some(Ok(serde_json::Value::Null)),
            ].into_iter().flatten().collect::<Result<_, _>>()?;
            if behind.len() > 1 { return Err("one of --background, --background-blur, --background-photo and --keep-background at a time".into()); }
            if let Some(mut b) = behind.into_iter().next() {
                if let (Some(s), Some(b)) = (named.get("subject"), b.as_object_mut()) { b.insert("selection".into(), s.clone().into()); }
                tools.insert("background".into(), b);
            } else if named.contains_key("subject") { return Err("--subject goes with a background".into()); }
            for (name, v) in filters_asked(&named)? { tools.insert(name, v); }
            for (option, tool) in SHAPES {
                let Some(v) = named.get(*option) else { continue };
                let v: serde_json::Value = serde_json::from_str(v).map_err(|_| format!("--{option} takes JSON"))?;
                tools.entry(*tool).or_insert_with(|| serde_json::json!({}))[*option] = v;
            }
            // (a video's part, or how much of a Live Photo's film plays)
            if let Some(t) = named.get("trim").filter(|t| *t != "none") { tools.insert("trim".into(), trim_asked(t)?); }
            if let Some(m) = motion(&named)? { tools.insert("motion".into(), m); }
            if let Some(like) = named.get("like") { tools.insert("like".into(), like.clone().into()); }
            if let Some(m) = marks(&named)? { tools.insert("marks".into(), m); }
            if let Some(p) = portrait(&named)? { tools.insert("portrait".into(), p); }
            let was = named.get("was").map(|n| n.parse().map_err(|_| "an edit is its number")).transpose()?;
            let preview = named.get("preview");
            let req = Request::PhotosEdit(PhotosEdit { id: if plain.len() > 1 { String::new() } else { id }, ids: if plain.len() > 1 { plain.clone() } else { Vec::new() }, was, preview: preview.is_some(), to: named.get("to").map(|a| format!("album:{a}")), another: named.contains_key("another"), tools });
            req.check()?;
            let mut c = Client::connect(Service::Photos)?;
            let v = c.call(&req)?;
            if plain.len() > 1 {
                // each said by itself: one that failed stops none of the others
                for copy in v["copies"].as_array().into_iter().flatten() { say!("{copy}"); }
                let wrong = v["failed"].as_array().map_or(&[][..], Vec::as_slice);
                for f in wrong { eprintln!("{}: {}", safe(f["of"].as_str().unwrap_or("")), safe(f["why"].as_str().unwrap_or(""))); }
                return if wrong.is_empty() { Ok(()) } else { Err(format!("{} of {} not edited", wrong.len(), plain.len())) };
            }
            let Some(dest) = preview else { say!("{v}"); return Ok(()) };
            eprintln!("{v}");
            picture(&mut c, v["size"].as_u64().unwrap_or(0), dest, named.contains_key("force"))
        }
        "select" => {
            let id = plain.first().ok_or("which photo?")?.clone();
            let mut ask = serde_json::Map::new();
            for what in ["point", "box", "circle", "outline", "words", "ready", "invert", "grow", "soften", "undo"] {
                let Some(v) = named.get(what) else { continue };
                let number = || v.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| format!("--{what} takes a number"));
                let v = match what {
                    "point" => place(v)?,
                    "circle" | "outline" => places(v)?.into(),
                    "box" => match &places(v)?[..] {
                        [at, size] => serde_json::json!({ "x": at["x"], "y": at["y"], "w": size["x"], "h": size["y"] }),
                        _ => return Err("a box is x,y,w,h".into()),
                    },
                    "grow" | "soften" => number()?.into(),
                    "invert" | "undo" => true.into(),
                    // everyone but those at these places
                    "ready" if v == "others" => serde_json::json!({ "others": places(named.get("but").ok_or("others but whom? --but x,y")?)? }),
                    _ => v.clone().into(),
                };
                ask.insert(what.into(), v);
            }
            let cutout = named.get("cutout");
            if cutout.is_some() && named.contains_key("preview") { return Err("--cutout or --preview, not both".into()); }
            let how = match (named.contains_key("add"), named.contains_key("take")) { (true, true) => return Err("--add or --take, not both".into()), (true, _) => Some("add".into()), (_, true) => Some("take".into()), _ => None };
            let req = Request::PhotosSelect(PhotosSelect { id, selection: named.get("selection").cloned(), how, cutout: cutout.is_some(), ask });
            req.check()?;
            let mut c = Client::connect(Service::Photos)?;
            let v = c.call(&req)?;
            let size = v["size"].as_u64().unwrap_or(0);
            let to = cutout.or(named.get("preview"));
            match to.map(String::as_str) {
                Some("-") => eprintln!("{v}"),
                _ => say!("{v}"),
            }
            match to {
                Some(dest) => picture(&mut c, size, dest, named.contains_key("force")),
                // it comes with every answer
                None => c.take(&mut std::io::sink(), size).map(|_| ()),
            }
        }
        "looks" => {
            let arg = |n: usize, what: &str| plain.get(n).cloned().ok_or_else(|| what.to_string());
            let change = match plain.first().map(String::as_str) {
                None | Some("list") => None,
                Some("make") => Some(LookChange::Make { name: arg(1, "what is it called?")?, photo: arg(2, "the edit of which photo?")? }),
                Some("import") => {
                    let file = arg(1, "which preset?")?;
                    // no larger than what is read of one
                    let mut text = String::new();
                    std::fs::File::open(&file).and_then(|f| f.take(commonty_agent::proto::MOST_BODY as u64 + 1).read_to_string(&mut text)).map_err(|e| format!("{file}: {e}"))?;
                    Some(LookChange::Import { name: plain.get(2).cloned(), preset: text })
                }
                Some("rename") => Some(LookChange::Rename { look: arg(1, "which look?")?, name: arg(2, "what is it called now?")? }),
                Some("delete") => Some(LookChange::Delete { look: arg(1, "which look?")? }),
                Some(w) => return Err(format!("no {w}: make, import, rename or delete a look, or nothing to list them")),
            };
            let req = Request::PhotosLooks { change };
            req.check()?;
            say!("{}", Client::connect(Service::Photos)?.call(&req)?);
            Ok(())
        }
        "faces" => {
            let req = Request::PhotosFaces { id: plain.first().ok_or("which photo?")?.clone() };
            req.check()?;
            say!("{}", Client::connect(Service::Photos)?.call(&req)?);
            Ok(())
        }
        "date" | "place" => {
            let mut asked = serde_json::Map::new();
            if what == "date" {
                for name in ["at", "first", "shift", "zone"] { if let Some(v) = named.get(name) { asked.insert(name.into(), v.as_str().into()); } }
                if let Some(y) = named.get("about") { asked.insert("at".into(), format!("about {y}").into()); }
                for name in ["file", "right"] { if named.contains_key(name) { asked.insert(name.into(), true.into()); } }
                if let Some(n) = named.get("undo") { asked.insert("undo".into(), n.parse::<u64>().map_err(|_| "--undo takes the number the change gave")?.into()); }
            }
            if named.keys().filter(|k| *k != "preview").count() != 1 + usize::from(named.contains_key("zone") && asked.contains_key("at")) { return Err(format!("say one thing to change: {}", row("photos", args)?.line())); }
            let asked = match (what, named.get("town"), named.get("at")) {
                ("date", ..) => asked.into(),
                (_, Some(t), _) => t.as_str().into(),
                (_, _, Some(at)) => {
                    let (lat, lon) = at.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?))).ok_or("--at takes a latitude and a longitude, like 47.55,13.69")?;
                    serde_json::json!({ "lat": lat, "lon": lon })
                }
                _ if named.contains_key("file") => serde_json::json!({ "file": true }),
                _ => Value::Null,
            };
            let req = Request::PhotosEdit(PhotosEdit { id: String::new(), ids: plain.clone(), was: None, preview: named.contains_key("preview"), to: None, another: false, tools: [(what.to_string(), asked)].into_iter().collect() });
            req.check()?;
            say!("{}", Client::connect(Service::Photos)?.call(&req)?);
            Ok(())
        }
        "trash" => {
            let req = Request::PhotosTrash { ids: plain.clone() };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            say!("{} moved to Trash", v["trashed"].as_u64().unwrap_or(0));
            Ok(())
        }
        "similar" => {
            let number = |k: &str| named.get(k).map(|l| l.parse().map_err(|_| format!("--{k} is a number"))).transpose();
            let req = Request::PhotosSimilar { kind: named.get("kind").cloned(), limit: number("limit")?, skip: number("skip")? };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            for g in v["groups"].as_array().into_iter().flatten() {
                let ids: Vec<&str> = g["photos"].as_array().into_iter().flatten().filter_map(|i| i.as_str()).collect();
                say!("{}  {}  {}{}", g["kind"].as_str().unwrap_or(""), ids.len(), safe(g["why"].as_str().unwrap_or("")), if g["sure"] == false { "  (less sure)" } else { "" });
                for id in ids {
                    let said = if g["best"] == id { "  best" } else if g["go"].as_array().is_some_and(|l| l.iter().any(|x| x == id)) { "  may go" } else { "" };
                    say!("  {id}{said}");
                }
            }
            if v["more"] == true { eprintln!("(more: narrow it, raise --limit, or --skip these)"); }
            if v["left"].as_u64().unwrap_or(0) > 0 { eprintln!("({} photos not looked at yet)", v["left"]); }
            Ok(())
        }
        "compare" => {
            let req = Request::PhotosCompare { ids: plain.clone() };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            for p in v["photos"].as_array().into_iter().flatten() {
                say!("{}  {}  {}x{}  {} bytes  {}{}{}", p["id"].as_str().unwrap_or(""), when(p["taken"].as_i64().unwrap_or(0).max(0) as u64), p["width"], p["height"], p["bytes"],
                    p["sharp"].as_f64().map_or("not measured".into(), |s| format!("sharp {s:.1}")), if p["favourite"] == true { "  favourite" } else { "" }, if p["edited"] == true { "  edited" } else { "" });
            }
            Ok(())
        }
        "propose" => {
            let keep = named.get("keep").ok_or("say which to keep: --keep <id>")?.split(',').map(str::to_string).collect();
            let req = Request::PhotosPropose { keep, go: plain.clone() };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            say!("{} may go, once you approve it in Photos, Clean up", v["proposed"].as_u64().unwrap_or(0));
            Ok(())
        }
        "restore" | "favourite" | "archive" | "hide" => {
            let ids = plain.clone();
            let (req, said) = match what {
                "restore" => (Request::PhotosRestore { ids }, "restored"),
                "hide" => (Request::PhotosHide { ids }, "hidden"),
                "archive" => (Request::PhotosArchive { ids, on: !named.contains_key("off") }, "changed"),
                _ => (Request::PhotosFavourite { ids, on: !named.contains_key("off") }, "changed"),
            };
            req.check()?;
            let v = Client::connect(Service::Photos)?.call(&req)?;
            say!("{} {said}", v["changed"].as_u64().unwrap_or(0));
            Ok(())
        }
        _ => Err(commands::usage()),
    }
}

/// `commonty find`: each app asked by itself, as its own service, so that each
/// is allowed or refused by itself. One that does not answer is named and left
/// out; an error only where none answered
fn find(args: &[String], row: &commands::Command, only: Option<Service>) -> Result<(), String> {
    let (words, named) = flags(args, row)?;
    let apps = match (only, named.get("in")) {
        (Some(s), _) => vec![s],
        (None, None) => FOUND_IN.to_vec(),
        (None, Some(list)) => list.split(',').map(|n| {
            FOUND_IN.into_iter().find(|s| s.name().eq_ignore_ascii_case(n.trim())).ok_or_else(|| format!("{}: nothing is found there; --in takes files, mail and photos", safe(n.trim())))
        }).collect::<Result<Vec<_>, _>>()?,
    };
    let limit = named.get("limit").map_or(Ok(20), |l| l.parse().map_err(|_| "--limit is a number"))?;
    let (mut answered, mut last) = (false, String::new());
    for app in apps {
        let req = Request::Find { app, words: words.join(" "), chips: Vec::new(), limit: Some(limit) };
        req.check()?;
        let v = match Client::connect(app).and_then(|mut c| c.call(&req)) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("commonty: {}: {}", app.name(), safe(&e));
                last = e;
                continue;
            }
        };
        answered = true;
        let one = |v: &Value| safe(v.as_str().unwrap_or("")).replace('\n', " ");
        for h in v["hits"].as_array().into_iter().flatten() {
            let at = h["at"].as_u64().map_or_else(|| "-".repeat(10), when);
            say!("{:<6}  {}  {at}  {}  {}", app.name().to_lowercase(), one(&h["id"]), one(&h["title"]), one(&h["under"]));
        }
        if v["more"] == true {
            eprintln!("({}: more; narrow it, or raise --limit)", app.name());
        }
    }
    if answered { Ok(()) } else { Err(last) }
}

fn translate(args: &[String]) -> Result<(), String> {
    let (plain, named) = flags(args, commands::find("translate", "").ok_or_else(commands::usage)?)?;
    if !plain.is_empty() {
        return Err("the text goes on standard input: echo \"Good morning\" | commonty translate --to es".into());
    }
    let mut text = String::new();
    // one byte more than is taken: what is longer is said, not cut
    let most = commonty_agent::proto::MOST_BODY as u64 + 1;
    std::io::stdin().take(most).read_to_string(&mut text).map_err(|_| "the text is not UTF-8")?;
    let req = Request::TranslateText { text: text.replace("\r\n", "\n").trim_end().into(), to: named.get("to").cloned(), from: named.get("from").cloned() };
    req.check()?;
    let v = Client::connect(Service::Translate)?.call(&req)?;
    say!("{}", safe(v["text"].as_str().unwrap_or("")));
    Ok(())
}

fn computer(args: &[String]) -> Result<(), String> {
    // what follows the name is ssh's own, options too
    let own = if args.first().is_some_and(|v| v == "ssh") { args.get(1..2).unwrap_or(&[]) } else { args.get(1..).unwrap_or(&[]) };
    flags(own, row("computer", args)?)?;
    match args.first().map(String::as_str) {
        Some("list") => {
            let v = Client::connect(Service::Computers)?.call(&Request::ComputersList)?;
            for c in v.as_array().into_iter().flatten() {
                say!("{:<20} {:<9} {}@{}", safe(c["name"].as_str().unwrap_or("")), safe(c["state"].as_str().unwrap_or("")),
                    safe(c["user"].as_str().unwrap_or("")), safe(c["address"].as_str().unwrap_or("")));
            }
            Ok(())
        }
        Some("ssh") => ssh(args.get(1).ok_or("which computer?")?, &args[2..]),
        // ssh's ProxyCommand: this command's own connection to the app,
        // carried on to the computer's SSH; nothing listens anywhere
        Some("connect") => connect(args.get(1).ok_or("connect <name>")?),
        _ => Err(commands::usage()),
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
    // short: a socket's whole path is at most 107 bytes, 103 on a Mac
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let dir = base.join(format!("commonty-{:x}-{nonce:x}", std::process::id()));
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

fn talk_usage() -> String {
    commands::help(&["pr", "issue", "queue"])
}

fn talk_row(what: &str, args: &[String]) -> Result<&'static commands::Command, String> {
    args.first().and_then(|v| commands::find(what, v)).ok_or_else(talk_usage)
}

// The actions a `pr`, `issue` or `queue` command asks the app for, in order
fn talk_actions(what: &str, args: &[String]) -> Result<Vec<Value>, String> {
    let (plain, named) = flags(args, talk_row(what, args)?)?;
    let named_or = |k: &str, or: &str| named.get(k).cloned().unwrap_or_else(|| or.to_string());
    let need = |k: &str| named.get(k).cloned().ok_or(format!("--{k} is needed"));
    let number = |s: &String| s.trim_start_matches('#').parse::<u64>().map_err(|_| format!("{s}: not a number"));
    if what == "queue" {
        let repo = plain.first().ok_or_else(talk_usage)?;
        return Ok(vec![match plain.get(1).map(String::as_str) {
            None | Some("run") => json!({ "do": "queuePass", "repo": repo }),
            Some("on") => {
                let depth: u8 = named_or("depth", "1").parse().map_err(|_| "--depth is a number".to_string())?;
                let checks: Vec<String> = need("checks")?.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                json!({ "do": "queueSetting", "repo": repo, "depth": depth, "checks": checks })
            }
            Some("off") => json!({ "do": "queueSetting", "repo": repo }),
            _ => return Err(talk_usage()),
        }]);
    }
    let pull = what == "pr";
    let verb = plain.first().map(String::as_str).ok_or_else(talk_usage)?;
    let (owner, repo) = owned(plain.get(1).ok_or_else(talk_usage)?);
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
        _ => return Err(talk_usage()),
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
fn narrow(mut list: Value, named: &Named) -> Value {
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
        let actions = talk_actions(what, args)?;
        let (_, named) = flags(args, talk_row(what, args)?)?;
        for action in actions {
            let req = Request::GitTalk { action };
            req.check()?;
            let v = Client::connect(Service::Git)?.call(&req)?;
            say!("{}", safe(&narrow(v, &named).to_string()));
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let exit = failure(&e);
            eprintln!("{}", safe(&json!({ "error": { "code": code(&e), "message": e } }).to_string()));
            exit
        }
    }
}

// a service switched off has its own exit code (cli.md), so a script tells
// it from a no or a lock
fn failure(e: &str) -> ExitCode {
    if e.contains("off for programs on this computer") || e.contains("off in the Commonty app: Settings, Apps") {
        ExitCode::from(3)
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    commonty_agent::mark();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // started by a browser, for its extension (docs/design/extension.md)
    match commonty_agent::browser::asked(&args) {
        Some(true) => {
            let r = commonty_agent::ipc::address()
                .and_then(|a| commonty_agent::browser::host(&mut std::io::stdin().lock(), &mut std::io::stdout().lock(), &a));
            return if r.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
        }
        Some(false) => {
            eprintln!("commonty: not Commonty's extension");
            return ExitCode::FAILURE;
        }
        None => {}
    }
    if let Some(help) = help(&args) {
        say!("{help}");
        return ExitCode::SUCCESS;
    }
    // nothing runs that is not in the table, so not in the help
    let known = |g: &str| args.get(1).is_some_and(|v| commands::find(g, v).is_some());
    let r = match args.first().map(String::as_str) {
        Some(g @ ("git" | "files" | "mail" | "photos" | "computer")) if !known(g) => Err(commands::usage()),
        Some("git") => git(&args[1..]),
        Some(what @ ("pr" | "issue" | "queue")) => return talk(what, &args[1..]),
        Some("find") => commands::find("find", "").ok_or_else(commands::usage).and_then(|row| find(&args[1..], row, None)),
        Some("files") => files(&args[1..]),
        Some("mail") => mail(&args[1..]),
        Some("photos") => photos(&args[1..]),
        Some("computer") => computer(&args[1..]),
        Some("translate") => translate(&args[1..]),
        _ => Err(commands::usage()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty: {e}");
            failure(&e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn crop_is_asked_as_the_protocol_has_it() {
        let asked = |s: &str| flags(&words(s), row("photos", &words("edit"))?).and_then(|(_, n)| crop_asked(&n)).map(Value::Object);
        assert_eq!(asked("x --straighten auto --perspective --shape 4:5 --flip on").unwrap(), json!({ "auto": ["straighten", "perspective"], "shape": "4:5", "flip": true }));
        assert_eq!(asked("x --guide upright:0.21,0.90,0.24,0.10 --guide 0.1,0.2,0.9,0.2").unwrap(), json!({ "guides": [
            { "kind": "upright", "from": [0.21, 0.9], "to": [0.24, 0.1] }, { "from": [0.1, 0.2], "to": [0.9, 0.2] }] }));
        assert_eq!(asked("x --guide off --frame off --straighten -2.5").unwrap(), json!({ "guides": [], "frame": null, "straighten": -2.5 }));
        for bad in ["--straighten left", "--guide 1,2,3", "--guide upright:a,b,c,d", "--frame 0,0,NaN,1", "--flip maybe"] { assert!(asked(&format!("x {bad}")).is_err(), "{bad}"); }
    }

    #[test]
    fn a_video_is_trimmed_from_and_to_seconds() {
        assert_eq!(["2.5-10", "5-", "-30"].map(|s| trim_asked(s).unwrap()), [json!({ "from": 2.5, "to": 10.0 }), json!({ "from": 5.0 }), json!({ "to": 30.0 })]);
        for bad in ["", "-", "5", "a-b", "1-2-3", "--3", "1-inf"] { assert!(trim_asked(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn a_look_is_asked_for_by_its_name_and_strength() {
        let asked = |s: &str| flags(&words(s), row("photos", &words("edit"))?).and_then(|(_, n)| filters_asked(&n)).map(Value::Object);
        assert_eq!(asked("x --look Film --strength 80").unwrap(), json!({ "look": { "name": "Film", "strength": 80.0 } }));
        assert_eq!(asked("x --match ab").unwrap(), json!({ "match": { "id": "ab" } }));
        assert_eq!(asked("x --strength 30").unwrap(), json!({ "look": { "strength": 30.0 } }));
        assert_eq!(asked("x --look off").unwrap(), json!({ "look": null }));
        for bad in ["--look Film --match ab", "--strength much", "--look Film --strength 1,2"] { assert!(asked(&format!("x {bad}")).is_err(), "{bad}"); }
    }

    #[test]
    fn what_is_painted_has_its_colour_and_style() {
        let named = |o: &[(&str, &str)]| o.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let all = portrait(&named(&[("person", "2"), ("makeup", "lips=40/#a8323e/matt, blush.left=20,blush.right=10/lifted"), ("brows", "fill=30/own")])).unwrap().unwrap();
        assert_eq!(all, json!([{ "person": 2, "makeup": { "lips": { "much": 40.0, "colour": "#a8323e", "style": "matt" }, "blush": { "left": 20.0, "right": 10.0, "style": "lifted" } }, "brows": { "fill": { "much": 30.0, "colour": "own" } } }]));
        let look = |v: &str| portrait(&named(&[("face-look", v)])).map(|p| p.unwrap()[0]["look"].clone());
        assert_eq!((look("evening/70").unwrap(), look("none").unwrap(), look("/30").unwrap()), (json!({ "name": "evening", "much": 70.0 }), json!(null), json!({ "much": 30.0 })));
        assert_eq!((look("from:ab12").unwrap(), look("from:ab12/40").unwrap()), (json!({ "from": "ab12" }), json!({ "from": "ab12", "much": 40.0 })));
        assert!(look("evening/much").is_err() && look("from:ab12/much").is_err());
        let bent = portrait(&named(&[("person", "1"), ("face", "width=-20,v=10"), ("nose", "wings=-30"), ("mouth", "smile=15"), ("eyes", "size.left=10")])).unwrap().unwrap();
        assert_eq!((&bent[0]["face"], &bent[0]["nose"]["wings"], &bent[0]["mouth"]["smile"], &bent[0]["eyes"]["size"]["left"]), (&json!({ "width": { "much": -20.0 }, "v": { "much": 10.0 } }), &json!({ "much": -30.0 }), &json!({ "much": 15.0 }), &json!(10.0)));
        let by_hand = portrait(&named(&[("points", "chin=0/0.1,eye.out.left=0"), ("dye", "0.1,0.4,0.5,0.45,0.5/#8a4a2a/70")])).unwrap().unwrap();
        assert_eq!((&by_hand[0]["points"], &by_hand[0]["dye"]), (&json!({ "chin": [0.0, 0.1], "eye.out.left": null }), &json!([{ "r": 0.1, "at": [[0.4, 0.5], [0.45, 0.5]], "colour": "#8a4a2a", "much": 70.0 }])));
        assert!(portrait(&named(&[("dye", "0.1,0.4,0.5")])).is_err() && portrait(&named(&[("points", "chin")])).is_err());
        let shaped = portrait(&named(&[("ready-shape", "slim/60"), ("body", "waist=-10"), ("push", "0.1,0.4,0.5,0.45,0.5")])).unwrap().unwrap();
        assert_eq!((&shaped[0]["shape"], &shaped[0]["push"]), (&json!({ "name": "slim", "much": 60.0 }), &json!([{ "r": 0.1, "at": [[0.4, 0.5], [0.45, 0.5]] }])));
        assert!(portrait(&named(&[("makeup", "lips")])).is_err() && portrait(&named(&[("makeup", "lips=#a8323e")])).is_err());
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
        // an option of another command is none of this one's
        for (what, line) in [("pr", "merge tool 4 --draft"), ("pr", "queue tool 4 --dry-run"), ("issue", "edit tool 4 --title T --method squash"), ("queue", "tool off --force")] {
            assert!(talk_actions(what, &words(line)).unwrap_err().contains("nothing was done"), "{line}");
        }
        assert!(Request::GitTalk { action: json!({ "do": "delete", "repo": "tool" }) }.check().is_err());
        assert!(Request::GitTalk { action: json!({ "do": "comment", "repo": "../x" }) }.check().is_err());
    }

    #[test]
    fn a_run_is_one_line_and_a_workflow_that_could_not_start_says_why() {
        let ran = json!({ "run": "ab", "conclusion": "success", "workflow": ".commonty/workflows/ci.yml", "job": "test" });
        assert_eq!(run_line(&ran), "ab  success  .commonty/workflows/ci.yml  test");
        let bad = json!({ "conclusion": "invalid", "workflow": ".commonty/workflows/ci.yml", "job": null, "why": "a job\nwithout\u{1b}[2J steps", "live": true });
        assert_eq!(run_line(&bad), "-  invalid  .commonty/workflows/ci.yml  a job without\u{fffd}[2J steps");
    }

    #[test]
    fn a_list_is_narrowed_by_title_label_and_author() {
        let list = || json!({ "items": [{ "title": "Plant Beans", "labels": ["pest"], "author": "ann" }, { "title": "Water", "labels": [], "author": "bo" }] });
        for (args, left) in [("list t", 2), ("list t --search beans", 1), ("list t --label pest", 1), ("list t --author bo", 1), ("list t --author bo --label pest", 0)] {
            assert_eq!(narrow(list(), &flags(&words(args), commands::find("pr", "list").unwrap()).unwrap().1)["items"].as_array().unwrap().len(), left, "{args}");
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
