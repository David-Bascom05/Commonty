//! `monty-gen`: training data for the decision model (development-time tool,
//! outside the app; docs/design/monty.md, Protocol, 6).
//!
//!   monty-gen generate --n 4000 --seed 1 --out train.jsonl
//!       phrasings from the registries, never near an evaluation case
//!   monty-gen from-cases FILE --out train.jsonl [--keep-eval-overlap]
//!       cases (a member's corrections, or a teacher-labelled file) as examples
//!
//! Each line: {id, message, prompt, target, grammar, kind}. The prompt is the
//! one the product builds; the target is what the model should write.

use commonty_monty_score::case::parse_cases;
use commonty_monty_score::gen::{decontaminate, example, generate};
use commonty_monty_score::run::{default_root, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match real() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("monty-gen: {e}");
            ExitCode::FAILURE
        }
    }
}

fn real() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().ok_or("usage: monty-gen generate|from-cases ...")?;
    let (mut n, mut seed, mut out, mut root, mut keep, mut file) = (4000usize, 1u64, None::<PathBuf>, default_root(), false, None::<PathBuf>);
    while let Some(a) = args.next() {
        let mut val = |k: &str| args.next().ok_or(format!("{k} needs a value"));
        match a.as_str() {
            "--n" => n = val("--n")?.parse().map_err(|_| "bad --n")?,
            "--seed" => seed = val("--seed")?.parse().map_err(|_| "bad --seed")?,
            "--out" => out = Some(PathBuf::from(val("--out")?)),
            "--root" => root = PathBuf::from(val("--root")?),
            "--keep-eval-overlap" => keep = true,
            f if !f.starts_with("--") && file.is_none() => file = Some(PathBuf::from(f)),
            o => return Err(format!("unknown option {o}")),
        }
    }
    let suite = load(&root)?;
    let eval: Vec<String> = suite.cases.iter().map(|c| c.message.clone()).collect();
    let mut examples = Vec::new();
    match cmd.as_str() {
        "generate" => {
            for (name, reg) in &suite.registries {
                let tag = name.replace(|c: char| !c.is_alphanumeric(), "");
                examples.extend(generate(reg, n, seed, &format!("gen-{tag}")));
            }
        }
        "from-cases" => {
            let f = file.ok_or("from-cases needs a file")?;
            let cases = parse_cases(&std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?, &f.display().to_string())?;
            for c in &cases {
                let reg = suite.registries.get(&c.registry).ok_or_else(|| format!("{}: registry {} is not in the set", c.id, c.registry))?;
                match example(reg, c, seed) {
                    Some(e) => examples.push(e),
                    None => eprintln!("monty-gen: {} cannot be written in its own lists, skipped", c.id),
                }
            }
        }
        o => return Err(format!("unknown command {o}")),
    }
    let before = examples.len();
    let (examples, dropped) = if keep { (examples, 0) } else { decontaminate(examples, &eval) };
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for e in &examples {
        *kinds.entry(e.kind.clone()).or_default() += 1;
    }
    println!("{} examples ({} made, {} dropped as near an evaluation case or repeated); by kind {kinds:?}", examples.len(), before, dropped);
    if let Some(p) = out {
        let mut s = String::new();
        for e in &examples {
            s.push_str(&serde_json::to_string(e).map_err(|e| e.to_string())?);
            s.push('\n');
        }
        std::fs::write(&p, s).map_err(|e| e.to_string())?;
    }
    Ok(())
}
