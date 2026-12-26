//! Carrying a job from the app to a box (docs/design/ci.md, Carrying a
//! private job, Carrying a public job). The bytes go through storage; the
//! controller keeps only small notices naming them, per box, bounded.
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
    /// the run's check assignment and event, as a public notice carries
    /// them (JSON), for the box to sign its check with
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub assignment: String,
    /// set by the controller
    #[serde(default)]
    pub sent: u64,
    /// refused if a box of this owner was sent this job already: two of the
    /// owner's devices name a schedule's job the same
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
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
    /// staged, running, failing (a step failed, the job goes on), candidate
    /// or failed
    pub state: String,
    pub outputs: Vec<NamedObject>,
    /// set by the controller
    #[serde(default)]
    pub at: u64,
    /// how long the job ran on the box, in seconds, when it ended: it can
    /// only lower the job's charge below the controller's own window
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran_seconds: Option<u64>,
}
impl JobReport {
    pub fn valid(&self) -> bool {
        hex64(&self.job)
            && matches!(self.state.as_str(), "staged" | "running" | "failing" | "candidate" | "failed")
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
    /// jobs the owner stopped, until the box reports them
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub stop: std::collections::BTreeSet<String>,
}

impl BoxMail {
    /// The owner stops a job: one still waiting is never taken, one taken is
    /// ended by the box
    pub fn stop(&mut self, job: &str, now: u64) -> Result<(), String> {
        if !hex64(job) {
            return Err("job id".into());
        }
        self.expire(now);
        self.waiting.retain(|n| n.job != job);
        if self.stop.len() >= MOST_WAITING {
            self.stop.pop_first();
        }
        self.stop.insert(job.into());
        Ok(())
    }

    /// Whether this box was sent the job: waiting, or reported on
    pub fn has(&self, job: &str) -> bool {
        self.waiting.iter().any(|n| n.job == job) || self.reports.iter().any(|r| r.job == job)
    }

    /// The owner sends a notice: refused past MOST_WAITING; the same job
    /// sent again replaces its notice
    pub fn send(&mut self, mut notice: JobNotice, now: u64) -> Result<(), String> {
        if !hex64(&notice.job) || !hex64(&notice.space) || !notice.delivery.valid() || !notice.source.valid() || notice.assignment.len() > 4096 {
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
        if matches!(report.state.as_str(), "candidate" | "failed") {
            self.stop.remove(&report.job);
        }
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
    /// public jobs' notices and the transport records, by box key, for every
    /// box taking part, claimed or not
    #[serde(default)]
    pub public: BTreeMap<String, PublicMail>,
    /// public jobs' reports, by job, for their subjects
    #[serde(default)]
    pub reports: BTreeMap<String, PublicReport>,
}

/// A public job's notice (docs/design/ci.md, Carrying a public job): the
/// sealed deliveries are in the submitter's space on the placed box; the
/// box builds the source itself from the repository at the commit
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PublicNotice {
    pub job: String,
    pub box_key: String,
    /// the submitter's storage space on the box, where the delivery is
    pub space: String,
    pub delivery: ObjectRef,
    /// the repository's name in that space
    pub repo: String,
    pub commit: String,
    /// the run's check assignment, signed by the submitter's device: the
    /// box signs its check carrying it (Checks)
    pub assignment: String,
    /// where the box bundles the source from when it is not `repo` in
    /// `space`: a pull request's fork (another member's public repository)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// set by the controller
    #[serde(default)]
    pub sent: u64,
}
/// A public repository in a member's storage space
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub space: String,
    pub repo: String,
}

fn repo_name(r: &str) -> bool {
    !r.is_empty() && r.len() <= 100 && r.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && !r.starts_with('.')
}

/// A notice's check assignment, at most
pub const MOST_ASSIGNMENT: usize = 4096;
/// What job-take answers with at most, of public notices (the reply's
/// payload is bounded by the wire)
pub const MOST_TAKE: usize = 20 * 1024;
/// Public jobs' reports kept, at most (the newest per job)
pub const MOST_PUBLIC_REPORTS: usize = 4096;

impl PublicNotice {
    pub fn valid(&self) -> bool {
        hex64(&self.job)
            && hex64(&self.box_key)
            && hex64(&self.space)
            && self.delivery.valid()
            && repo_name(&self.repo)
            && self.source.as_ref().is_none_or(|s| hex64(&s.space) && repo_name(&s.repo))
            && self.commit.len() == 40
            && self.commit.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && !self.assignment.is_empty()
            && self.assignment.len() <= MOST_ASSIGNMENT
    }
}

/// What the controller keeps for one box taking public jobs, claimed or not
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PublicMail {
    pub transport: Option<String>,
    pub waiting: Vec<PublicNotice>,
}

impl PublicMail {
    /// The job's subject sends a notice: the same job again replaces it
    pub fn send(&mut self, mut notice: PublicNotice, now: u64) -> Result<(), String> {
        if !notice.valid() {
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
    /// The notices for job-take, oldest first, as many as fit its reply
    pub fn take(&self) -> Vec<PublicNotice> {
        let mut size = 0;
        self.waiting
            .iter()
            .take_while(|n| {
                size += serde_json::to_string(n).map_or(usize::MAX / 2, |s| s.len());
                size <= MOST_TAKE
            })
            .cloned()
            .collect()
    }
}

/// A public job's report and where it came from, as the controller placed
/// the job when the box reported (set by the controller, never the box)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PublicReport {
    pub report: JobReport,
    pub box_key: String,
    pub assignment: u64,
    pub attempt: u64,
}

/// Public jobs' reports, by job, for their subjects: the newest per job, the
/// oldest going first past MOST_PUBLIC_REPORTS, none kept past a day
pub fn keep_report(reports: &mut BTreeMap<String, PublicReport>, mut kept: PublicReport, now: u64) -> Result<(), String> {
    if !kept.report.valid() {
        return Err("job report bounds".into());
    }
    kept.report.at = now;
    reports.insert(kept.report.job.clone(), kept);
    reports.retain(|_, r| r.report.at.saturating_add(WAIT_SECONDS) > now);
    while reports.len() > MOST_PUBLIC_REPORTS {
        let oldest = reports.iter().min_by_key(|(_, r)| r.report.at).map(|(k, _)| k.clone());
        match oldest {
            Some(k) => reports.remove(&k),
            None => break,
        };
    }
    Ok(())
}

/// A notice's check assignment (`{ assignment, event }`) names the box the
/// job is placed on as its runner, the notice's commit, and a repository of
/// the submitting account (`username/repo`, the repository bundled); its
/// signatures are the box's and the device's to check
pub fn stub_matches(notice: &PublicNotice, username: &str) -> Result<(), String> {
    let stub: serde_json::Value = serde_json::from_str(&notice.assignment).map_err(|_| "check assignment encoding")?;
    let a = &stub["assignment"];
    let named = a["runner"].as_str() == Some(notice.box_key.as_str())
        && a["commit"].as_str() == Some(notice.commit.as_str())
        // the owner exactly, the repository in any case (one repository: git.md, Names)
        && a["repository"].as_str().and_then(|r| r.split_once('/')).is_some_and(|(o, r)| o == username && r.eq_ignore_ascii_case(&notice.repo))
        && stub["event"].as_str().is_some_and(|e| !e.is_empty() && e.len() <= 64);
    if named { Ok(()) } else { Err("the check assignment names another run".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_job_is_never_taken_and_is_forgotten_once_it_ends() {
        let mut mail = BoxMail::default();
        let job = "a".repeat(64);
        mail.stop(&job, 1).unwrap();
        assert!(mail.stop.contains(&job));
        let report = |state: &str| JobReport { job: job.clone(), state: state.into(), outputs: vec![], at: 0, ran_seconds: None };
        mail.report(report("failing"), 2).unwrap();
        assert!(mail.stop.contains(&job));
        mail.report(report("failed"), 3).unwrap();
        assert!(mail.stop.is_empty());
        assert!(mail.stop("no", 3).is_err());
    }

    // a check assignment names the repository in any case (git.md, Names),
    // its owner exactly, and nothing else
    #[test]
    fn a_check_assignment_names_the_repository_in_any_case() {
        let notice = |repo: &str, named: &str| PublicNotice {
            job: "j".into(),
            box_key: "b".into(),
            space: "s".into(),
            delivery: ObjectRef { oid: "0".repeat(64), size: 1 },
            repo: repo.into(),
            commit: "c".into(),
            assignment: serde_json::json!({ "assignment": { "runner": "b", "commit": "c", "repository": named }, "event": "push" }).to_string(),
            source: None,
            sent: 0,
        };
        assert!(stub_matches(&notice("MyApp", "ann/MyApp"), "ann").is_ok());
        assert!(stub_matches(&notice("myapp", "ann/MyApp"), "ann").is_ok());
        assert!(stub_matches(&notice("MyApp", "Ann/MyApp"), "ann").is_err());
        assert!(stub_matches(&notice("MyApp", "bob/MyApp"), "ann").is_err());
        assert!(stub_matches(&notice("MyApp", "ann/MyApp2"), "ann").is_err());
        assert!(stub_matches(&notice("MyApp", "ann"), "ann").is_err());
    }
}
