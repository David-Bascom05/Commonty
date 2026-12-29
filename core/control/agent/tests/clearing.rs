//! When the agent has finished jobs' files cleared, and what it says of it.
use commonty_control_agent::private::{cleared, Cleared, Clearing, Executor};
use commonty_control_jobs::attempt_id;
use commonty_control_worker::protocol::{EffectClass, JobAssignment, ResourceRequest};
use std::path::Path;

#[derive(Default)]
struct Exec {
    asked: Vec<serde_json::Value>,
    fails: bool,
}
impl Executor for Exec {
    fn call(&mut self, command: &str, input: &[u8]) -> Result<serde_json::Value, String> {
        assert_eq!(command, "clear");
        if self.fails {
            return Err("cut off".into());
        }
        self.asked.push(serde_json::from_slice(input).unwrap());
        Ok(serde_json::json!({ "taken": 1, "old": 2, "room": 0, "bytes": 10 }))
    }
}

fn assignment(n: u64) -> JobAssignment {
    JobAssignment {
        id: n, job: "11".repeat(32), subject: "33".repeat(32), attempt: 1, generation: 1, box_id: 1, box_epoch: 1,
        contract: "44".repeat(32), release: "55".repeat(32), manifest: "66".repeat(32), architecture: None, capabilities: vec![],
        requirements: ResourceRequest { cpu_millis: 1000, memory_bytes: 1, scratch_bytes: 1, named: vec![] },
        grants: vec![], effect: EffectClass::Unknown, checkpoint: None, budget_minutes: 1,
    }
}

#[test]
fn finished_jobs_are_cleared_and_counted() {
    let dir = tempfile::tempdir().unwrap();
    let (list, none, kept) = (dir.path().join("jobs"), dir.path().join("none"), dir.path().join("cleared"));
    let lists: [&Path; 2] = [&list, &none];
    let (one, two) = (assignment(1), assignment(2));
    let (mut exec, mut c) = (Exec::default(), Clearing::default());
    // at the box's start, then every hour, and at once after a job
    c.run(&lists, &kept, &mut exec, 10_000).unwrap();
    c.run(&lists, &kept, &mut exec, 10_100).unwrap();
    assert_eq!(exec.asked.len(), 1);
    c.ended(&one);
    c.ended(&two);
    // the second is still in the agent's list, as it could not be written
    std::fs::write(&list, serde_json::json!([{ "assignment": two, "started": 5 }]).to_string()).unwrap();
    c.run(&lists, &kept, &mut exec, 10_200).unwrap();
    let mut both = [attempt_id(&one), attempt_id(&two)];
    both.sort();
    assert_eq!(exec.asked[1], serde_json::json!({ "taken": both, "using": [attempt_id(&two)] }));
    // and goes once it is not
    std::fs::write(&list, "[]").unwrap();
    c.run(&lists, &kept, &mut exec, 10_300).unwrap();
    assert_eq!(exec.asked[2], serde_json::json!({ "taken": [attempt_id(&two)], "using": [] }));
    c.run(&lists, &kept, &mut exec, 10_400).unwrap();
    assert_eq!((exec.asked.len(), cleared(&kept).unwrap()), (3, Cleared { taken: 3, old: 6, room: 0, bytes: 30 }));

    // a list that cannot be read: nothing is asked for
    c.ended(&one);
    std::fs::write(&list, "[{").unwrap();
    assert!(c.run(&lists, &kept, &mut exec, 10_500).is_err());
    assert_eq!(exec.asked.len(), 3);
    std::fs::write(&list, "[]").unwrap();
    // one that failed is asked for again
    exec.fails = true;
    assert!(c.run(&lists, &kept, &mut exec, 10_600).is_err());
    exec.fails = false;
    // the count not written, as on a full disk: said the next time
    let elsewhere = dir.path().join("gone/cleared");
    assert!(c.run(&lists, &elsewhere, &mut exec, 10_700).is_err());
    assert_eq!(exec.asked[3]["taken"], serde_json::json!([attempt_id(&one)]));
    c.run(&lists, &kept, &mut exec, 20_000).unwrap();
    assert_eq!(cleared(&kept).unwrap(), Cleared { taken: 5, old: 10, room: 0, bytes: 50 });
}
