//! `monty-score`: the CI scorer.
//!
//!   monty-score check                 the set itself is sound (no model)
//!   monty-score run [--decider D]     score and print the table
//!   monty-score gate [--decider D]    run, then hold to the recorded line
//!   monty-score record [--decider D]  write the line, only ever raised
//!
//! D is `floor` (default), `oracle`, or `scripted:<file.jsonl>` (recorded
//! outputs of a model, from `monty-bench --save`).

use commonty_monty_score::backend::{Decider, Oracle, Scripted};
use commonty_monty_score::floor::Floor;
use commonty_monty_score::gate::{check_dataset, compare, may_record, Line};
use commonty_monty_score::run::{default_root, load, report, run};
use std::path::PathBuf;
use std::process::ExitCode;

fn decider(spec: &str) -> Result<Box<dyn Decider>, String> {
    match spec {
        "floor" => Ok(Box::new(Floor)),
        "oracle" => Ok(Box::new(Oracle)),
        s => match s.strip_prefix("scripted:") {
            Some(f) => {
                let t = std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?;
                Ok(Box::new(Scripted::from_jsonl(f, &t)?))
            }
            None => Err(format!("unknown decider {s}")),
        },
    }
}

fn main() -> ExitCode {
    match real() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("monty-score: {e}");
            ExitCode::from(2)
        }
    }
}

fn real() -> Result<ExitCode, String> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().ok_or("usage: monty-score check|run|gate|record [--decider D] [--root DIR] [--misses]")?;
    let mut spec = "floor".to_string();
    let mut root = default_root();
    let mut misses = false;
    let mut seed = 0u64;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--decider" => spec = args.next().ok_or("--decider needs a value")?,
            "--root" => root = PathBuf::from(args.next().ok_or("--root needs a value")?),
            "--seed" => seed = args.next().ok_or("--seed needs a value")?.parse().map_err(|_| "bad seed")?,
            "--misses" => misses = true,
            o => return Err(format!("unknown option {o}")),
        }
    }
    let suite = load(&root)?;
    let problems = check_dataset(&suite.cases, &suite.registries, &suite.limits);
    for p in &problems {
        eprintln!("set: {p}");
    }
    if cmd == "check" {
        if problems.is_empty() {
            println!("the set is sound: {} cases", suite.cases.len());
            return Ok(ExitCode::SUCCESS);
        }
        return Ok(ExitCode::FAILURE);
    }
    if !problems.is_empty() {
        return Ok(ExitCode::FAILURE);
    }
    let d = decider(&spec)?;
    let outcomes = run(&suite, d.as_ref(), seed)?;
    let rep = report(&outcomes);
    println!("decider: {}\n{}", d.name(), rep.table());
    if misses {
        for o in outcomes.iter().filter(|o| !o.exact) {
            println!("miss {} [{}] -> {}", o.id, o.tags.join(","), o.text);
        }
    }
    match cmd.as_str() {
        "run" | "check" => Ok(ExitCode::SUCCESS),
        "gate" => {
            let line = suite.line.as_ref().ok_or("no tests/monty/eval/line.json: record one first")?;
            let fails = compare(line, &rep, &suite.limits);
            if fails.is_empty() {
                println!("gate: held (line {:.2}%, now {:.2}%)", line.accuracy, rep.accuracy());
                Ok(ExitCode::SUCCESS)
            } else {
                for f in &fails {
                    eprintln!("gate: {f}");
                }
                Ok(ExitCode::FAILURE)
            }
        }
        "record" => {
            let new = Line::of(&d.name(), &rep);
            if let Some(old) = &suite.line {
                may_record(old, &new)?;
            }
            let text = serde_json::to_string_pretty(&new).map_err(|e| e.to_string())? + "\n";
            std::fs::write(root.join("eval").join("line.json"), text).map_err(|e| e.to_string())?;
            println!("recorded {:.2}%", new.accuracy);
            Ok(ExitCode::SUCCESS)
        }
        o => Err(format!("unknown command {o}")),
    }
}
