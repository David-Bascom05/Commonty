use super::http::*;
use super::latency::*;
use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn percentiles_are_nearest_rank() {
    let v: Vec<f64> = (1..=10).map(|n| n as f64).collect();
    assert_eq!(median(&v), 5.0);
    assert_eq!(percentile(&v, 95.0), 10.0);
    assert_eq!(percentile(&v, 10.0), 1.0);
    assert_eq!(percentile(&[], 50.0), 0.0);
    assert_eq!(percentile(&[7.0], 95.0), 7.0);
}

#[test]
fn padding_reaches_the_size_and_keeps_the_message_last() {
    let d = "\nMemory:\n\nEarlier:\nmember: hi\n\nMember: open files\nDecision: ";
    for target in [300, 600, 1000] {
        let p = pad(d, target);
        let t = commonty_monty_score::prompt::approx_tokens(&p);
        assert!(t >= target && t < target + 40, "{target}: {t}");
        assert!(p.ends_with("Member: open files\nDecision: "));
    }
    // already larger: untouched
    assert_eq!(pad(d, 5), d);
}

#[test]
fn only_this_machine_is_a_server() {
    assert!(Server::parse("http://127.0.0.1:8080").is_ok());
    assert!(Server::parse("http://localhost:8080/").is_ok());
    assert!(Server::parse("http://192.168.1.5:8080").is_err());
    assert!(Server::parse("http://example.com:80").is_err());
    assert!(Server::parse("https://127.0.0.1:8080").is_err());
}

#[test]
fn both_probability_shapes_and_both_framings_parse() {
    let old = serde_json::json!({"content":"{\"k\":\"say\"}","tokens_evaluated":12,"tokens_predicted":3,
        "timings":{"prompt_ms":10.0,"predicted_ms":30.0},
        "completion_probabilities":[{"content":"p","probs":[{"tok_str":"p","prob":0.9},{"tok_str":"i","prob":0.1}]}]});
    let t = parse_completion(&old, 55.0).unwrap();
    assert_eq!(t.text, "{\"k\":\"say\"}");
    assert_eq!(t.top[0].top[0].0, "p");
    assert!((t.top[0].top[0].1 - 0.9f64.ln()).abs() < 1e-9);
    let new = serde_json::json!({"content":"x","completion_probabilities":[{"token":"a","logprob":-0.1,"top_logprobs":[{"token":"a","logprob":-0.1},{"token":"b","logprob":-2.5}]}]});
    let t = parse_completion(&new, 1.0).unwrap();
    assert_eq!(t.top[0].top[1], ("b".to_string(), -2.5));
    // as a current llama-server writes them with post_sampling_probs (read from a real one)
    let post = serde_json::json!({"content":"a","completion_probabilities":[{"id":64,"token":"a","prob":1.0,"top_probs":[{"id":64,"token":"a","prob":0.75},{"id":65,"token":"b","prob":0.25}]}]});
    let t = parse_completion(&post, 1.0).unwrap();
    assert_eq!(t.top[0].top.len(), 2);
    assert!((t.top[0].top[1].1 - 0.25f64.ln()).abs() < 1e-9);
    assert!(parse_completion(&serde_json::json!({}), 1.0).is_err());

    let body = b"{\"a\":1}";
    let plain = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    let mut p = plain.clone();
    p.extend_from_slice(body);
    assert_eq!(split_response(&p).unwrap(), body);
    let mut c = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4\r\n\":1}\r\n0\r\n\r\n".to_vec();
    assert_eq!(split_response(&c).unwrap(), body);
    c.truncate(c.len() - 20);
    assert!(split_response(&c).is_err());
    assert!(split_response(b"HTTP/1.1 500 Oops\r\n\r\n").is_err());
}

/// a server that answers every POST with a decision and timings, to run the
/// harness without a model
fn fake_server(replies: usize) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..replies {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 65536];
            loop {
                let n = s.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(h) = text.find("\r\n\r\n") {
                    let len: usize = text[..h]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").map(|v| v.trim().parse().unwrap()))
                        .unwrap();
                    if buf.len() >= h + 4 + len {
                        seen.push(text[h + 4..].to_string());
                        break;
                    }
                }
            }
            let body = r#"{"content":"{\"k\":\"say\",\"t\":\"hi\"}","tokens_evaluated":300,"tokens_predicted":10,"timings":{"prompt_ms":20.0,"predicted_ms":100.0}}"#;
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
        seen
    });
    (port, h)
}

#[test]
fn a_completion_sends_the_grammar_and_the_seed_and_reads_the_timings() {
    let (port, h) = fake_server(1);
    let s = Server::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let t = s.complete("prompt text", "root ::= \"x\"", 7, 64).unwrap();
    assert_eq!(t.prompt_tokens, 300);
    assert_eq!(t.output_tokens, 10);
    assert!((t.predicted_ms - 100.0).abs() < 1e-9);
    let seen = h.join().unwrap();
    let sent: serde_json::Value = serde_json::from_str(&seen[0]).unwrap();
    assert_eq!(sent["grammar"], "root ::= \"x\"");
    assert_eq!(sent["seed"], 7);
    assert_eq!(sent["temperature"], 0);
    assert_eq!(sent["prompt"], "prompt text");
}

/// a registry and three cases of the three kinds the harness times, in code,
/// so this test needs no files beside it
fn mini_suite() -> commonty_monty_score::run::Suite {
    use commonty_monty_score::{case::parse_cases, gate::Limits, registry::Registry};
    let reg = Registry::from_json(
        r#"{"name":"mini","places":[{"id":"files.home","title":"Files","description":"All files"}],
        "routines":[],"actions":[{"id":"files.search","title":"Search","description":"Search files","effect":"read",
        "params":[{"name":"query","type":"text","max":120}]}],"items":[],
        "screens":{"s":{"app":"files","place":"files.home","title":"Files"}}}"#,
    )
    .unwrap();
    let cases = parse_cases(
        r#"{"id":"a","registry":"mini","state":"screen:s","message":"open files","expect":{"k":"go","p":"files.home"},"tags":["navigation"]}
{"id":"b","registry":"mini","state":"screen:s","message":"search for x","expect":{"k":"do","a":"files.search","x":["x"]},"tags":["action"]}
{"id":"c","registry":"mini","state":"screen:s","message":"hi","expect":{"k":"say"},"tags":["say"]}"#,
        "mini",
    )
    .unwrap();
    let limits: Limits = serde_json::from_str(
        r#"{"max_dynamic_tokens":600,"max_output_tokens":220,"max_grammar_rules":400,"overall_drop_points":1.0,
        "tag_drop_points":3.0,"min_recall_percent":99.0,"min_cases":1,"min_cases_per_target":1,"min_per_tag":{}}"#,
    )
    .unwrap();
    commonty_monty_score::run::Suite {
        cases,
        registries: [("mini".to_string(), reg)].into_iter().collect(),
        limits,
        line: None,
    }
}

#[test]
fn the_harness_runs_every_cell_of_the_table() {
    let suite = mini_suite();
    // 3 kinds x 2 sizes x (cold: runs, warm: 1 prime + runs)
    let runs = 2;
    let (port, h) = fake_server(3 * 2 * (runs + runs + 1));
    let mut s = Server::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let rows = run(&suite, &mut s, &[300, 600], runs, 0).unwrap();
    assert_eq!(rows.len(), 12);
    assert!(rows.iter().any(|r| r.mode == "cold") && rows.iter().any(|r| r.mode == "warm"));
    assert!(rows.iter().all(|r| (r.out_tps - 100.0).abs() < 1e-6));
    let sent = h.join().unwrap();
    // the cold cells did not ask for the prefix cache, the warm ones did
    let cold = sent.iter().filter(|b| b.contains("\"cache_prompt\":false")).count();
    let warm = sent.iter().filter(|b| b.contains("\"cache_prompt\":true")).count();
    assert_eq!((cold, warm), (3 * 2 * runs, 3 * 2 * (runs + 1)));
    // the grammar went with every request, and the prompts grew to the sizes
    assert!(sent.iter().all(|b| b.contains("\"grammar\"")));
    assert_eq!(table(&rows).lines().count(), 13);
}

#[test]
fn without_the_grammar_none_is_sent() {
    let (port, h) = fake_server(1);
    let mut s = Server::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    s.grammar = false;
    s.complete("p", "root ::= \"x\"", 1, 8).unwrap();
    let seen = h.join().unwrap();
    assert!(!seen[0].contains("grammar"));
}
