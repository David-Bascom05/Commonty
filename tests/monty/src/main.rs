//! `monty-score`: the CI scorer.
//!
//!   monty-score check                 the set itself is sound (no model)
//!   monty-score run [--decider D]     score and print the table
//!   monty-score gate [--decider D]    run, then hold to the recorded line
//!   monty-score record [--decider D]  write the line, only ever raised
//!   monty-score accept --decider TUNED --base BASE   exit 0 only if TUNED is no worse than BASE on this set
//!   monty-score entry --id I --class phone|cpu|gpu|box --licence L --repo R --commit C --file F --sha256 H --size N --quant Q
//!                                     the `decision` list entry for the model that set eval/line.json (reads thresholds.json)
//!   monty-score tune --decider scripted:F [--cap 0.3] [--write]
//!                                     margin thresholds from a saved run with log-probabilities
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
    let mut cap = 0.3f64;
    let mut base_spec: Option<String> = None;
    let mut write = false;
    let mut kv: std::collections::BTreeMap<String, String> = Default::default();
    let mut seed = 0u64;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--decider" => spec = args.next().ok_or("--decider needs a value")?,
            "--root" => root = PathBuf::from(args.next().ok_or("--root needs a value")?),
            "--seed" => seed = args.next().ok_or("--seed needs a value")?.parse().map_err(|_| "bad seed")?,
            "--misses" => misses = true,
            k if ["--id", "--class", "--licence", "--repo", "--commit", "--file", "--sha256", "--size", "--quant"].contains(&k) => {
                kv.insert(k.trim_start_matches("--").to_string(), args.next().ok_or("option needs a value")?);
            }
            "--cap" => cap = args.next().ok_or("--cap needs a value")?.parse().map_err(|_| "bad cap")?,
            "--write" => write = true,
            "--base" => base_spec = Some(args.next().ok_or("--base needs a value")?),
            o => return Err(format!("unknown option {o}")),
        }
    }
    if cmd == "entry" {
        use commonty_monty_score::entry::{entry, Inputs};
        let g = |k: &str| kv.get(k).map(String::as_str).ok_or(format!("--{k} is needed"));
        let line: Line = serde_json::from_str(&std::fs::read_to_string(root.join("eval/line.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let t: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join("eval/thresholds.json")).map_err(|e| format!("no thresholds.json: run `monty-score tune --write` first ({e})"))?).map_err(|e| e.to_string())?;
        let th = serde_json::from_value(t["thresholds"].clone()).map_err(|e| e.to_string())?;
        if t["model"] != serde_json::Value::String(line.model.clone()) {
            return Err(format!("thresholds are for {}, the line is {}: tune and record the same run", t["model"], line.model));
        }
        let e = entry(
            &Inputs { id: g("id")?, device_class: g("class")?, licence: g("licence")?, repository: g("repo")?, commit: g("commit")?, file: g("file")?, sha256: g("sha256")?, size: g("size")?.parse().map_err(|_| "bad size")?, quant: g("quant")? },
            th,
            &line,
        )?;
        println!("{}", serde_json::to_string_pretty(&e).map_err(|e| e.to_string())?);
        return Ok(ExitCode::SUCCESS);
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
    let mut suite = suite;
    // a saved run of part of the set (monty-bench --every K) scores the cases it has
    if let Some(f) = spec.strip_prefix("scripted:") {
        let t = std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?;
        let sc = Scripted::from_jsonl(f, &t)?;
        if sc.stable {
            commonty_monty_score::prompt::STABLE_PREFIX.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let have = sc.outputs;
        if cmd != "gate" && cmd != "record" {
            suite.cases.retain(|c| have.contains_key(&c.id));
        }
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
        "accept" => {
            let b = decider(base_spec.as_deref().ok_or("accept needs --base")?)?;
            let base = report(&run(&suite, b.as_ref(), seed)?);
            match commonty_monty_score::gate::no_worse(&base, &rep) {
                Ok(()) => {
                    println!("accept: {} is no worse than {} ({} vs {} right)", d.name(), b.name(), rep.exact, base.exact);
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    eprintln!("accept: refused: {e}");
                    Ok(ExitCode::FAILURE)
                }
            }
        }
        "tune" => {
            use commonty_monty_score::margin::{confidence, tune, Record};
            let recs: Vec<Record> = outcomes
                .iter()
                .map(|o| Record {
                    kind: o.got.as_ref().ok().map(|d| d.kind()),
                    exact: o.exact,
                    conf: confidence(&o.text, &o.top),
                    expects_two: o.wants_two,
                })
                .collect();
            if recs.iter().all(|r| r.conf.is_none()) {
                return Err("the run has no log-probabilities (monty-bench accuracy --save on a server)".into());
            }
            let (th, r) = tune(&recs, cap).ok_or("no thresholds keep the wrong-action rate under the cap")?;
            println!("p_hi {} p_lo {} p_two {}\ndecided {}/{} (right {}), wrong action {}, wrong go {}, two buttons {} (on expected {}), asked {}",
                th.p_hi, th.p_lo, th.p_two, r.decided, r.cases, r.decided_right, r.decided_wrong_action, r.decided_wrong_go, r.two, r.two_on_expected_two, r.asked);
            if write {
                let v = serde_json::json!({"model": d.name(), "thresholds": th, "result": r, "cap_percent": cap});
                std::fs::write(root.join("eval").join("thresholds.json"), serde_json::to_string_pretty(&v).unwrap() + "\n").map_err(|e| e.to_string())?;
            }
            Ok(ExitCode::SUCCESS)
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
