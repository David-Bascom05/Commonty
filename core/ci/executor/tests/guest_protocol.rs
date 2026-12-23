// What a host and an older guest exchange stays the same while
// GUEST_PROTOCOL does: the shape (every field's path and kind) of the request,
// the input inside it and the output, against tests/guest-protocol.json.
// To change it: bump GUEST_PROTOCOL, add its shape with
// COMMONTY_WRITE_GUEST_PROTOCOL=1 (a protocol's shape, once kept, is never
// rewritten), and move core/ci/images/pin.json to a revision with the new
// guest.
use commonty_ci_client::{sign_input, Architecture, Input, Network, Os, Output, Target, Verdict, ENGINE_REV};
use commonty_ci_executor::{guest, GUEST_PROTOCOL};
use commonty_control_worker::protocol::{EffectClass, JobAssignment, ResourceRequest};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn input() -> Input {
    Input {
        version: 1,
        job: "11".repeat(32),
        source: "22".repeat(32),
        revision: "33".repeat(20),
        workflow: ".commonty/workflows/check.yml".into(),
        workflow_digest: "44".repeat(32),
        job_name: "test".into(),
        engine_revision: ENGINE_REV.into(),
        target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: "55".repeat(32), entitlements: vec![] },
        requirements: ResourceRequest { cpu_millis: 1000, memory_bytes: 1 << 29, scratch_bytes: 1 << 30, named: vec![] },
        timeout_seconds: 60,
        private: true,
        deployment: false,
        fork: false,
        network: Network::None,
        effect: EffectClass::Pure,
        event: "push".into(),
        branch: "main".into(),
        secrets: vec![],
        context: None,
        actions: None,
        resolved: Some(serde_json::from_value(json!({"needs": {"a": {"result": "success"}}, "matrix": {"os": "x"}, "inputs": {"b": "c"}})).unwrap()),
        cache: Some(serde_json::from_value(json!({"repo": "r", "write": true})).unwrap()),
    }
}

fn assignment(i: &Input) -> JobAssignment {
    JobAssignment {
        id: 1,
        job: i.job.clone(),
        attempt: 1,
        generation: 1,
        box_id: 1,
        box_epoch: 1,
        contract: "66".repeat(32),
        release: "77".repeat(32),
        manifest: "88".repeat(32),
        architecture: Some(i.architecture()),
        capabilities: i.capabilities(),
        requirements: i.requirements.clone(),
        grants: vec!["aa".repeat(32)],
        effect: i.effect,
        checkpoint: None,
        budget_minutes: 1,
        subject: "99".repeat(32),
    }
}

/// every path to a value, with the value's kind (arrays by their first item)
fn shape(v: &Value, at: String, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                shape(v, format!("{at}.{k}"), out);
            }
        }
        Value::Array(a) => match a.first() {
            Some(first) if !first.is_number() => shape(first, format!("{at}[]"), out),
            _ => out.push(format!("{at}: array")),
        },
        Value::String(_) => out.push(format!("{at}: string")),
        Value::Number(_) => out.push(format!("{at}: number")),
        Value::Bool(_) => out.push(format!("{at}: bool")),
        Value::Null => out.push(format!("{at}: null")),
    }
}

fn now_shape() -> Value {
    let i = input();
    let signed = sign_input(&i, &SigningKey::from_bytes(&[3; 32])).unwrap();
    let request = guest::Request {
        signed_input: signed,
        assignment: assignment(&i),
        input_digest: "dd".repeat(32),
        source_length: 1,
        source_key: [1; 32],
        output_key: [2; 32],
        secrets: BTreeMap::from([("NAME".to_string(), "value".to_string())]),
        image: "55".repeat(32),
    };
    let output = Output {
        job: i.job.clone(),
        assignment: 1,
        attempt: 1,
        generation: 1,
        box_epoch: 1,
        input_digest: "dd".repeat(32),
        target: i.target.clone(),
        image: "55".repeat(32),
        engine_revision: ENGINE_REV.into(),
        verdict: Verdict::Verified,
        artifacts: "ee".repeat(32),
        log: "ff".repeat(32),
    };
    let mut paths = BTreeMap::new();
    for (name, v) in [
        ("request", serde_json::to_value(&request).unwrap()),
        ("input", serde_json::to_value(&i).unwrap()),
        ("output", serde_json::to_value(&output).unwrap()),
    ] {
        let mut out = Vec::new();
        shape(&v, String::new(), &mut out);
        out.sort();
        paths.insert(name, out);
    }
    json!(paths)
}

#[test]
fn what_host_and_guest_exchange_is_the_pinned_protocol() {
    // each protocol's shape, kept once written: a protocol's shape never changes
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/guest-protocol.json");
    let mut kept: serde_json::Map<String, Value> = std::fs::read_to_string(file)
        .ok()
        .map(|t| serde_json::from_str(&t).unwrap())
        .unwrap_or_default();
    let now = now_shape();
    let key = GUEST_PROTOCOL.to_string();
    match kept.get(&key) {
        Some(shape) => assert_eq!(
            shape, &now,
            "what the host and guest exchange changed under guest protocol {key}: bump GUEST_PROTOCOL, \
             write tests/guest-protocol.json again (COMMONTY_WRITE_GUEST_PROTOCOL=1) and move \
             core/ci/images/pin.json to a revision with the new guest"
        ),
        None if std::env::var_os("COMMONTY_WRITE_GUEST_PROTOCOL").is_some() => {
            kept.insert(key, now);
            std::fs::write(file, serde_json::to_string_pretty(&kept).unwrap() + "\n").unwrap();
        }
        None => panic!("guest protocol {key} has no shape in tests/guest-protocol.json: write it (COMMONTY_WRITE_GUEST_PROTOCOL=1)"),
    }
}
