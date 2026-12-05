// The owner's command for what git has no words for:
//   commonty-git name <username>        who this device's account is (and git-lfs's
//                                       filters set, when git-lfs is here and has none)
//   commonty-git owner                  the owner's key, as boxes know it
//   commonty-git list                   the owner's repositories
//   commonty-git public <repo>          publish it, unencrypted, on the boxes
//   commonty-git private <repo> [--lose-missing]   back into storage, encrypted
//                                       (--lose-missing: without large files no box gives back)
//   commonty-git describe <repo> [--description <text>] [--topics a,b] [--default-branch <b>]
use commonty_git::device::{self, Settings};
use commonty_git::record::{username_shape, Meta};
use commonty_git::repo;
use commonty_git_core::name::repo_ok;
use std::process::ExitCode;

fn show(m: &Meta) -> String {
    format!(
        "{}/{}  {}  {}{}",
        m.username,
        m.repo,
        if m.public { "public" } else { "private" },
        m.description,
        if m.topics.is_empty() { String::new() } else { format!("  [{}]", m.topics.join(", ")) }
    )
}

fn run(args: &[String]) -> Result<(), String> {
    let dir = device::storage_dir();
    let repo_arg = |i: usize| -> Result<String, String> {
        let r = args.get(i).ok_or("which repository?")?;
        let r = r.rsplit('/').next().unwrap_or(r).to_string();
        if !repo_ok(r.as_bytes()) {
            return Err(format!("{r}: a repository is 1 to 100 of a-z 0-9 . _ -"));
        }
        Ok(r)
    };
    match args.first().map(String::as_str) {
        Some("name") => {
            let n = args.get(1).ok_or("commonty-git name <username>")?;
            if !username_shape(n) {
                return Err("a username is 2 to 39 of a-z, 0-9 and single hyphens".into());
            }
            let mut s = Settings::read(&dir);
            s.username = Some(n.clone());
            s.write(&dir)?;
            commonty_git::lfs::install();
            Ok(())
        }
        Some("owner") => {
            let c = device::open(&dir)?;
            println!("{}", commonty_git::record::hex(&c.owner()));
            Ok(())
        }
        Some("list") => {
            let mut c = device::open(&dir)?;
            let _ = c.sync();
            for m in repo::list(&mut c) {
                println!("{}", show(&m));
            }
            Ok(())
        }
        Some(v @ ("public" | "private")) => {
            let r = repo_arg(1)?;
            let mut c = device::open(&dir)?;
            let fresh = repo::Fresh::sync(&mut c, Settings::seen(&dir, &r));
            let lose = args.iter().skip(2).any(|a| a == "--lose-missing");
            let m = repo::move_to_with(&mut c, &r, v == "public", &fresh, lose)?;
            Settings::remember(&dir, &r, m.seq)?;
            println!("{}", show(&m));
            Ok(())
        }
        Some("describe") => {
            let r = repo_arg(1)?;
            let (mut d, mut t, mut b) = (None, None, None);
            let mut it = args.iter().skip(2);
            while let Some(a) = it.next() {
                let mut v = || it.next().cloned().ok_or(format!("{a} needs a value"));
                match a.as_str() {
                    "--description" => d = Some(v()?),
                    "--topics" => {
                        t = Some(v()?.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                    }
                    "--default-branch" => b = Some(v()?),
                    _ => return Err(format!("unknown argument {a}")),
                }
            }
            let mut c = device::open(&dir)?;
            let fresh = repo::Fresh::sync(&mut c, Settings::seen(&dir, &r));
            let m = repo::describe(&mut c, &r, d, t, b, &fresh)?;
            Settings::remember(&dir, &r, m.seq)?;
            println!("{}", show(&m));
            Ok(())
        }
        _ => Err("commonty-git name <username> | owner | list | public <repo> | private <repo> [--lose-missing] | describe <repo> [--description <text>] [--topics a,b] [--default-branch <branch>]".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-git: {e}");
            ExitCode::FAILURE
        }
    }
}
