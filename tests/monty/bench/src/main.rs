//! `monty-bench`: the benchmark tool (docs/design/monty.md, Model choice and
//! benchmark plan). One binary, one table.
//!
//!   monty-bench accuracy --server http://127.0.0.1:8080 [--save run.jsonl] [--misses] [--no-grammar] [--stable-prefix] [--few-shot] [--every K]
//!   monty-bench accuracy --decider floor|oracle|scripted:FILE
//!   monty-bench latency  --server http://127.0.0.1:8080 [--runs 10] [--sizes 300,600,1000]
//!
//! The server is `llama-server -m MODEL.gguf --port 8080 -c 4096 --parallel 1`
//! on THIS machine (the prompts hold a screen: the tool refuses any other
//! host). Heavy runs go through `lapcap` on the laptop; the cloud sessions
//! run only the `floor`, `oracle` and `scripted` deciders and the unit tests.

mod http;
mod latency;
#[cfg(test)]
mod tests;

use commonty_monty_score::backend::{Decider, Oracle, Scripted};
use commonty_monty_score::floor::Floor;
use commonty_monty_score::run::{default_root, load, report, run};
use http::Server;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match real() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("monty-bench: {e}");
            ExitCode::FAILURE
        }
    }
}

fn real() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().ok_or("usage: monty-bench accuracy|latency [--server URL] [--decider D] [--save FILE] [--no-grammar] [--runs N] [--sizes A,B,C] [--root DIR]")?;
    let (mut server, mut decider, mut save, mut runs, mut sizes, mut root, mut misses, mut seed, mut no_grammar, mut every) =
        (None, "floor".to_string(), None::<PathBuf>, 10usize, vec![300usize, 600, 1000], default_root(), false, 0u64, false, 1usize);
    while let Some(a) = args.next() {
        let mut val = |n: &str| args.next().ok_or(format!("{n} needs a value"));
        match a.as_str() {
            "--server" => server = Some(Server::parse(&val("--server")?)?),
            "--decider" => decider = val("--decider")?,
            "--save" => save = Some(PathBuf::from(val("--save")?)),
            "--runs" => runs = val("--runs")?.parse().map_err(|_| "bad --runs")?,
            "--sizes" => sizes = val("--sizes")?.split(',').map(|s| s.parse().map_err(|_| "bad --sizes")).collect::<Result<_, _>>()?,
            "--root" => root = PathBuf::from(val("--root")?),
            "--seed" => seed = val("--seed")?.parse().map_err(|_| "bad --seed")?,
            "--misses" => misses = true,
            "--no-grammar" => no_grammar = true,
            "--stable-prefix" => commonty_monty_score::prompt::STABLE_PREFIX.store(true, std::sync::atomic::Ordering::Relaxed),
            "--few-shot" => commonty_monty_score::prompt::FEW_SHOT.store(true, std::sync::atomic::Ordering::Relaxed),
            "--every" => every = val("--every")?.parse().map_err(|_| "bad --every")?,
            o => return Err(format!("unknown option {o}")),
        }
    }
    if no_grammar {
        if let Some(s) = server.as_mut() {
            s.grammar = false;
        }
    }
    let mut suite = load(&root)?;
    if every > 1 {
        // every Kth case, for a run on a slow machine (a CPU): the same cases each time
        suite.cases = suite.cases.into_iter().enumerate().filter(|(i, _)| i % every == 0).map(|(_, c)| c).collect();
    }
    match cmd.as_str() {
        "accuracy" => {
            let d: Box<dyn Decider> = match server {
                Some(s) => Box::new(s),
                None => match decider.as_str() {
                    "floor" => Box::new(Floor),
                    "oracle" => Box::new(Oracle),
                    s => {
                        let f = s.strip_prefix("scripted:").ok_or("unknown decider")?;
                        Box::new(Scripted::from_jsonl(f, &std::fs::read_to_string(f).map_err(|e| e.to_string())?)?)
                    }
                },
            };
            let outcomes = run(&suite, d.as_ref(), seed)?;
            let rep = report(&outcomes);
            println!("decider: {}\n{}", d.name(), rep.table());
            if misses {
                for o in outcomes.iter().filter(|o| !o.exact) {
                    println!("miss {} [{}] -> {}", o.id, o.tags.join(","), o.text);
                }
            }
            if let Some(p) = save {
                let mut s = String::new();
                for o in &outcomes {
                    s.push_str(&serde_json::json!({"id": o.id, "text": o.text, "top": o.top, "stable": commonty_monty_score::prompt::STABLE_PREFIX.load(std::sync::atomic::Ordering::Relaxed)}).to_string());
                    s.push('\n');
                }
                std::fs::write(&p, s).map_err(|e| e.to_string())?;
                println!("saved {} outputs to {} (score them again with: monty-score run --decider scripted:{})", outcomes.len(), p.display(), p.display());
            }
            Ok(())
        }
        "latency" => {
            let mut s = server.ok_or("latency needs --server")?;
            let rows = latency::run(&suite, &mut s, &sizes, runs, seed)?;
            print!("{}", latency::table(&rows));
            Ok(())
        }
        o => Err(format!("unknown command {o}")),
    }
}
