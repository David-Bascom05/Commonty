//! Carrying a private job from the owner's app to one of the owner's boxes
//! (docs/design/ci.md, Carrying a private job). The bytes go through storage;
//! the controller keeps only small notices naming them, per box, bounded.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Notices waiting for one box, at most
pub const MOST_WAITING: usize = 16;
/// Reports kept for one box's owner, at most (the newest per job)
pub const MOST_REPORTS: usize = 32;
/// A notice waits a day at most
pub const WAIT_SECONDS: u64 = 86_400;
/// The box's CI transport record, at most (the client checks its signature)
pub const MOST_TRANSPORT: usize = 4096;
/// An object's size, at most (a source bundle or a result)
pub const MOST_OBJECT: u64 = 64 << 30;

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ObjectRef {
    /// SHA-256 of the object's bytes, hex
    pub oid: String,
    pub size: u64,
}
impl ObjectRef {
    pub fn valid(&self) -> bool {
        hex64(&self.oid) && self.size <= MOST_OBJECT
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobNotice {
    /// the job's id, hex
    pub job: String,
    pub box_key: String,
    /// the owner's storage space on the box, where the objects are
    pub space: String,
    pub delivery: ObjectRef,
    pub source: ObjectRef,
    /// set by the controller
    #[serde(default)]
    pub sent: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NamedObject {
    pub name: String,
    pub object: ObjectRef,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobReport {
    pub job: String,
    /// staged, running, candidate or failed
    pub state: String,
    pub outputs: Vec<NamedObject>,
    /// set by the controller
    #[serde(default)]
    pub at: u64,
}
impl JobReport {
    pub fn valid(&self) -> bool {
        hex64(&self.job)
            && matches!(self.state.as_str(), "staged" | "running" | "candidate" | "failed")
            && self.outputs.len() <= 256
            && self.outputs.iter().all(|o| {
                o.object.valid() && !o.name.is_empty() && o.name.len() <= 256 && !o.name.chars().any(char::is_control)
            })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BoxMail {
    pub transport: Option<String>,
    pub waiting: Vec<JobNotice>,
    pub reports: Vec<JobReport>,
}

impl BoxMail {
    /// The owner sends a notice: refused past MOST_WAITING; the same job
    /// sent again replaces its notice
    pub fn send(&mut self, mut notice: JobNotice, now: u64) -> Result<(), String> {
        if !hex64(&notice.job) || !hex64(&notice.space) || !notice.delivery.valid() || !notice.source.valid() {
            return Err("job notice bounds".into());
        }
        self.expire(now);
        notice.sent = now;
        self.waiting.retain(|n| n.job != notice.job);
        if self.waiting.len() >= MOST_WAITING {
            return Err("this box has as many jobs waiting as it takes".into());
        }
        self.waiting.push(notice);
        Ok(())
    }
    pub fn expire(&mut self, now: u64) {
        self.waiting.retain(|n| n.sent.saturating_add(WAIT_SECONDS) > now);
    }
    /// The box reports on a job: it no longer waits; the newest report per
    /// job is kept, the oldest jobs' going first past MOST_REPORTS
    pub fn report(&mut self, mut report: JobReport, now: u64) -> Result<(), String> {
        if !report.valid() {
            return Err("job report bounds".into());
        }
        report.at = now;
        self.waiting.retain(|n| n.job != report.job);
        self.reports.retain(|r| r.job != report.job);
        self.reports.push(report);
        let extra = self.reports.len().saturating_sub(MOST_REPORTS);
        self.reports.drain(..extra);
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct JobsMail {
    /// by box key
    pub mail: BTreeMap<String, BoxMail>,
}
