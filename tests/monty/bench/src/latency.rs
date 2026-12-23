//! The latency harness (monty.md, Protocol, 3): cold and warm, at dynamic
//! prompt sizes of 300, 600 and 1,000 tokens, for a `go`, a `do` with
//! arguments and a `say`, ten runs each, median and 95th percentile.

use crate::http::Server;
use commonty_monty_score::decision::Kind;
use commonty_monty_score::grammar;
use commonty_monty_score::prompt::{self, approx_tokens};
use commonty_monty_score::run::Suite;
use commonty_monty_score::shortlist::shortlist;
use commonty_monty_score::score::SHORTLIST_LIMIT;

pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    // nearest rank
    let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

pub fn median(sorted: &[f64]) -> f64 {
    percentile(sorted, 50.0)
}

/// the earlier-turns filler that brings the dynamic part up to about `target`
/// tokens; real turns are what grows a prompt in use
pub fn pad(dynamic: &str, target: usize) -> String {
    const TURN: &str = "member: open the folder with the tax papers from last year\nmonty: [opened Taxes 2025]\n";
    let marker = "\nEarlier:\n";
    let at = dynamic.find(marker).map(|a| a + marker.len()).unwrap_or(0);
    let mut out = dynamic.to_string();
    while approx_tokens(&out) < target {
        out.insert_str(at, TURN);
    }
    out
}

pub struct Row {
    pub kind: &'static str,
    pub size: usize,
    pub mode: &'static str,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub out_tps: f64,
    pub prompt_tokens: usize,
}

pub fn run(suite: &Suite, server: &mut Server, sizes: &[usize], runs: usize, seed: u64) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for (kind, name) in [(Kind::Go, "go"), (Kind::Do, "do"), (Kind::Say, "say")] {
        let case = suite
            .cases
            .iter()
            .find(|c| c.expect.kind() == kind && c.has_tag(if kind == Kind::Say { "say" } else { "navigation" }) || c.expect.kind() == kind && kind == Kind::Do)
            .ok_or_else(|| format!("no {name} case in the set"))?;
        let reg = &suite.registries[&case.registry];
        let state = case.state(reg)?;
        let list = shortlist(reg, &state, &case.message, SHORTLIST_LIMIT);
        let base = prompt::build(case, reg, &state, &list, seed);
        let g = grammar::build(reg, &base.table);
        for &size in sizes {
            let full = format!("{}{}", base.prefix, pad(&base.dynamic, size));
            let n_predict = if kind == Kind::Say { 100 } else { 64 };
            for (mode, cache) in [("cold", false), ("warm", true)] {
                server.cache_prompt = cache;
                if cache {
                    // prime the slot: the first call computes the prefix
                    server.complete(&full, &g, seed, n_predict)?;
                }
                let mut walls = Vec::new();
                let mut tps = Vec::new();
                let mut ptoks = 0;
                for _ in 0..runs {
                    let t = server.complete(&full, &g, seed, n_predict)?;
                    walls.push(t.wall_ms);
                    if t.predicted_ms > 0.0 {
                        tps.push(t.output_tokens as f64 * 1000.0 / t.predicted_ms);
                    }
                    ptoks = t.prompt_tokens;
                }
                walls.sort_by(|a, b| a.partial_cmp(b).unwrap());
                rows.push(Row {
                    kind: name,
                    size,
                    mode,
                    median_ms: median(&walls),
                    p95_ms: percentile(&walls, 95.0),
                    out_tps: if tps.is_empty() { 0.0 } else { tps.iter().sum::<f64>() / tps.len() as f64 },
                    prompt_tokens: ptoks,
                });
            }
        }
    }
    Ok(rows)
}

pub fn table(rows: &[Row]) -> String {
    let mut s = String::from("kind  dyn-tokens  mode  median ms  p95 ms  out tok/s  prompt tokens (server)\n");
    for r in rows {
        s.push_str(&format!(
            "{:<5} {:>10}  {:<5} {:>9.0} {:>7.0} {:>10.1} {:>8}\n",
            r.kind, r.size, r.mode, r.median_ms, r.p95_ms, r.out_tps, r.prompt_tokens
        ));
    }
    s
}
