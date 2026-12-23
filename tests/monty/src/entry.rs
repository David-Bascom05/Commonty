//! The model list entry for a decision model (monty.md, Protocol, 5: "list
//! entries per task (`decision`) ... change by signed list, not by release";
//! Evaluation, CI: thresholds "recorded with the model's list entry"). The
//! shape follows ai.md, The model list, with the task `decision` and the
//! margin thresholds and the recorded line beside it. The list itself is
//! signed and logged elsewhere; this only writes the entry for a model that
//! was benchmarked, so a number in it is always one that was measured.

use crate::gate::Line;
use crate::margin::Thresholds;
use serde::Serialize;

pub const ALLOWED_LICENCES: [&str; 2] = ["Apache-2.0", "MIT"];

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub task: &'static str,
    /// phone, cpu, gpu or box: the class this entry is chosen for (a list has one per class)
    pub device_class: String,
    pub licence: String,
    pub source: Source,
    pub quant: String,
    pub thresholds: Thresholds,
    /// the evaluation set's score of this very file, from the run that chose it
    pub evaluated: Evaluated,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Source {
    pub repository: String,
    /// a fixed commit, never a branch
    pub commit: String,
    pub file: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Evaluated {
    pub cases: usize,
    pub accuracy: f64,
    pub wrong_action_rate: f64,
    pub recall: f64,
}

pub struct Inputs<'a> {
    pub id: &'a str,
    pub device_class: &'a str,
    pub licence: &'a str,
    pub repository: &'a str,
    pub commit: &'a str,
    pub file: &'a str,
    pub sha256: &'a str,
    pub size: u64,
    pub quant: &'a str,
}

pub fn entry(i: &Inputs, th: Thresholds, line: &Line) -> Result<Entry, String> {
    if !ALLOWED_LICENCES.contains(&i.licence) {
        return Err(format!("licence {} is not Apache-2.0 or MIT: left out whatever its score", i.licence));
    }
    if !["phone", "cpu", "gpu", "box"].contains(&i.device_class) {
        return Err(format!("device class {}", i.device_class));
    }
    if i.sha256.len() != 64 || !i.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("sha256 must be 64 hex digits".into());
    }
    if i.commit.len() != 40 || !i.commit.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("the source is a commit (40 hex digits), not a branch or a tag".into());
    }
    if i.size == 0 {
        return Err("size".into());
    }
    if line.model == "floor" || line.model.starts_with("oracle") {
        return Err(format!("the line was recorded by {}, not by a model", line.model));
    }
    Ok(Entry {
        id: i.id.into(),
        task: "decision",
        device_class: i.device_class.into(),
        licence: i.licence.into(),
        source: Source { repository: i.repository.into(), commit: i.commit.into(), file: i.file.into(), sha256: i.sha256.to_lowercase(), size: i.size },
        quant: i.quant.into(),
        thresholds: th,
        evaluated: Evaluated { cases: line.cases, accuracy: line.accuracy, wrong_action_rate: line.wrong_action_rate, recall: line.recall },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn line(model: &str) -> Line {
        Line { model: model.into(), cases: 1167, accuracy: 96.1, per_tag: BTreeMap::new(), wrong_action_rate: 0.2, recall: 99.5 }
    }
    fn inp<'a>() -> Inputs<'a> {
        Inputs {
            id: "qwen3.5-2b-decision",
            device_class: "phone",
            licence: "Apache-2.0",
            repository: "Qwen/Qwen3.5-2B-GGUF",
            commit: "0123456789abcdef0123456789abcdef01234567",
            file: "q.gguf",
            sha256: "ab".repeat(32).leak(),
            size: 1_500_000_000,
            quant: "Q4_K_M",
        }
    }
    const TH: Thresholds = Thresholds { p_hi: 0.8, p_lo: 0.2, p_two: 0.3 };

    #[test]
    fn a_measured_model_gets_an_entry_with_its_numbers() {
        let e = entry(&inp(), TH, &line("llama-server@127.0.0.1:8080")).unwrap();
        assert_eq!(e.task, "decision");
        assert_eq!(e.evaluated.cases, 1167);
        let j = serde_json::to_string(&e).unwrap();
        assert!(j.contains("\"task\":\"decision\"") && j.contains("p_hi"));
    }

    #[test]
    fn a_licence_outside_apache_and_mit_is_left_out_whatever_its_score() {
        for l in ["Llama-3", "Gemma", "CC-BY-NC-4.0", ""] {
            let mut i = inp();
            i.licence = l;
            assert!(entry(&i, TH, &line("m")).is_err(), "{l}");
        }
        let mut i = inp();
        i.licence = "MIT";
        assert!(entry(&i, TH, &line("m")).is_ok());
    }

    #[test]
    fn the_floor_and_the_oracle_are_not_models_and_get_no_entry() {
        assert!(entry(&inp(), TH, &line("floor")).is_err());
        assert!(entry(&inp(), TH, &line("oracle")).is_err());
    }

    #[test]
    fn hashes_commits_classes_and_sizes_are_checked() {
        let mut i = inp();
        i.commit = "main";
        assert!(entry(&i, TH, &line("m")).is_err());
        let mut i = inp();
        i.sha256 = "zz";
        assert!(entry(&i, TH, &line("m")).is_err());
        let mut i = inp();
        i.device_class = "toaster";
        assert!(entry(&i, TH, &line("m")).is_err());
        let mut i = inp();
        i.size = 0;
        assert!(entry(&i, TH, &line("m")).is_err());
    }
}
