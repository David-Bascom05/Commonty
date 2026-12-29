// What a job says about itself beside its log and artifacts: its `outputs:`
// (what later jobs read as `needs.<job>.outputs`), its step summary and its
// annotations. The guest writes the outputs and summary into the job's sealed
// artifacts; the owner's device reads them there (docs/design/ci.md, Jobs
// that depend on jobs). Shared with the app's Git pages.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Read, path::Component};

/// Where the report is in a job's artifacts archive
pub const FOLDER: &str = ".commonty-report";
pub const FILE: &str = "report.json";
/// GitHub's: a step summary at most 1 MiB
pub const MOST_SUMMARY: usize = 1 << 20;
/// GitHub shows 10 of each kind a step, 50 a job
pub const MOST_ANNOTATIONS: usize = 50;
pub const MOST_REPORT: usize = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
    Notice,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    pub level: Level,
    pub message: String,
    pub title: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    #[serde(default)]
    pub outputs: BTreeMap<String, String>,
    #[serde(default)]
    pub summary: String,
}

impl Report {
    /// A report as a job left it: bounded, or nothing
    pub fn read(bytes: &[u8]) -> Result<Report, String> {
        if bytes.len() > MOST_REPORT {
            return Err("the job's report is too large".into());
        }
        let report: Report = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let outputs: usize = report.outputs.iter().map(|(k, v)| k.len() + v.len()).sum();
        if report.summary.len() > MOST_SUMMARY || outputs > crate::graph::MOST_OUTPUT_BYTES || report.outputs.len() > 256 {
            return Err("the job's report is too large".into());
        }
        Ok(report)
    }
}

/// The report a job's last step left in its artifacts; a box that sent none,
/// or one that cannot be read, gave no outputs
pub fn of_archive(artifacts: impl Read) -> Report {
    let mut archive = tar::Archive::new(artifacts);
    let Ok(entries) = archive.entries() else { return Report::default() };
    // no long name is read into memory: the report has a short one
    for entry in entries.raw(true) {
        let Ok(mut entry) = entry else { break };
        let at_report = entry.path().is_ok_and(|p| {
            let parts: Vec<_> = p.components().filter(|c| *c != Component::CurDir).map(|c| c.as_os_str()).collect();
            parts == [FOLDER, FILE]
        });
        if !at_report || !entry.header().entry_type().is_file() {
            continue;
        }
        let mut bytes = Vec::new();
        if entry.by_ref().take(MOST_REPORT as u64 + 1).read_to_end(&mut bytes).is_err() {
            break;
        }
        return Report::read(&bytes).unwrap_or_default();
    }
    Report::default()
}

fn unescape(s: &str, property: bool) -> String {
    let mut out = s.replace("%0D", "\r").replace("%0A", "\n");
    if property {
        out = out.replace("%3A", ":").replace("%2C", ",");
    }
    out.replace("%25", "%")
}

/// The annotation a log line asks for (`::error file=a,line=1::message`)
pub fn annotation(line: &str) -> Option<Annotation> {
    let rest = line.trim_start().strip_prefix("::")?;
    let (head, message) = rest.split_once("::")?;
    let (kind, properties) = head.split_once(' ').unwrap_or((head, ""));
    let level = match kind {
        "error" => Level::Error,
        "warning" => Level::Warning,
        "notice" => Level::Notice,
        _ => return None,
    };
    let mut out = Annotation { level, message: unescape(message.trim_end(), false), title: None, file: None, line: None };
    out.message.truncate(floor(&out.message, 4096));
    for part in properties.split(',') {
        let Some((key, value)) = part.trim().split_once('=') else { continue };
        let mut value = unescape(value, true);
        value.truncate(floor(&value, 1024));
        match key {
            "title" => out.title = Some(value),
            "file" => out.file = Some(value),
            "line" => out.line = value.parse().ok(),
            _ => {}
        }
    }
    Some(out)
}

fn floor(s: &str, most: usize) -> usize {
    let mut at = s.len().min(most);
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Every annotation of a job's output, at most GitHub's 50
pub fn annotations(output: &str) -> Vec<Annotation> {
    output.lines().filter_map(annotation).take(MOST_ANNOTATIONS).collect()
}

/// The annotations in a job's log (the engine's events, one a line): what each
/// step printed, never the command it was given
pub fn annotations_of_log(log: &str) -> Vec<Annotation> {
    let mut out = Vec::new();
    for line in log.lines() {
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if event["type"] != "step_finished" {
            continue;
        }
        let Some((_, printed)) = event["output"].as_str().and_then(|o| o.split_once("Standard Output:\n")) else { continue };
        out.extend(annotations(printed));
        if out.len() >= MOST_ANNOTATIONS {
            break;
        }
    }
    out.truncate(MOST_ANNOTATIONS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotations_as_githubs() {
        let a = annotations("x\n::error title=main is red::app failed%0Asecond\n  ::warning file=a.rs,line=3::w%2C\n::group::y\n::notice::n");
        assert_eq!(a.len(), 3);
        assert_eq!(a[0], Annotation { level: Level::Error, title: Some("main is red".into()), message: "app failed\nsecond".into(), file: None, line: None });
        assert_eq!((a[1].file.as_deref(), a[1].line), (Some("a.rs"), Some(3)));
        assert_eq!(a[2].level, Level::Notice);
        assert_eq!(annotations(&"::error::x\n".repeat(80)).len(), MOST_ANNOTATIONS);
    }

    #[test]
    fn annotations_come_from_what_steps_printed() {
        // as the pinned engine writes a step's end
        let log = serde_json::json!({"type": "step_finished", "output": "Exit code: 0\nCommand: cat <<E\n::error::in the command\nE\n\nStandard Output:\n::warning::printed\n"});
        let other = serde_json::json!({"type": "job_finished", "output": "Standard Output:\n::error::no"});
        let got = annotations_of_log(&format!("{log}\nnot json\n{other}\n"));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].message, "printed");
    }

    #[test]
    fn a_report_is_bounded() {
        assert!(Report::read(br#"{"outputs":{"a":"1"},"summary":"s"}"#).is_ok());
        assert!(Report::read(br#"{"outputs":{},"other":1}"#).is_err());
        let big = serde_json::json!({ "summary": "x".repeat(MOST_SUMMARY + 1) });
        assert!(Report::read(big.to_string().as_bytes()).is_err());
    }
}
