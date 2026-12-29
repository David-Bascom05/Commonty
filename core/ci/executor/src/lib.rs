//! Durable CI attempts and the installed VM boundary.

pub mod adapter;
#[cfg(unix)]
pub mod disks;
pub mod engine;
mod redact;
pub mod runas;
pub mod guest;
#[cfg(unix)]
mod handed;
#[cfg(unix)]
pub mod host;
#[cfg(unix)]
pub mod machines;
pub mod runner;
pub mod transport;
pub mod vm;

/// What the guest and its host agree on: the request the host hands the
/// guest (`guest::Request`, with the job's signed `Input` and
/// `JobAssignment` inside) and the `Output` the guest sends back. Images are
/// built from a pinned revision (`core/ci/images/pin.json`), not from each
/// OS release, so a host runs guests older than itself: any change to what
/// they exchange bumps this, and moves the pin (`tests/guest_protocol.rs`
/// fails until both are done). A host takes only images of its own number.
#[cfg(target_os = "linux")]
pub mod cache;
/// What the guest finds the cache disk by (`core/ci/guest.nix`): here, as the
/// machine is set up on every system the executor builds for, while the
/// caches themselves are Linux's (cache.rs)
pub const CACHE_SERIAL: &str = "commonty-cache";
pub const GUEST_PROTOCOL: u32 = 4;

use commonty_ci_client::{Grant, Input, Output, Signed};
use commonty_ci_core::{transition, Event, Phase};
use commonty_control_worker::protocol::JobAssignment;
use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_JOURNAL: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub version: u32,
    pub assignment: JobAssignment,
    pub input_digest: String,
    pub grant_digest: String,
    pub state: State,
    /// Durable candidate is replayed to the controller after connectivity
    /// returns. It is not an accepted/publishable output until owner approval.
    pub output: Option<Output>,
    /// the SHA-256 of the image the host chose for the attempt, set when it
    /// starts: the output must name this one, whatever the guest says
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum State {
    Prepared,
    Running,
    Candidate,
    Unknown,
    Accepted,
    Cancelled,
}

impl State {
    fn phase(self) -> Phase {
        match self {
            Self::Prepared => Phase::Prepared,
            Self::Running => Phase::Running,
            Self::Candidate => Phase::Candidate,
            Self::Unknown => Phase::Unknown,
            Self::Accepted => Phase::Accepted,
            Self::Cancelled => Phase::Cancelled,
        }
    }
    fn from_phase(p: Phase) -> Self {
        match p {
            Phase::Prepared => Self::Prepared,
            Phase::Running => Self::Running,
            Phase::Candidate => Self::Candidate,
            Phase::Unknown => Self::Unknown,
            Phase::Accepted => Self::Accepted,
            Phase::Cancelled => Self::Cancelled,
        }
    }
}

/// Constructed only after the signed input and exact attempt grant agree. The
/// embedding control adapter supplies a subject key from a verified fresh
/// authority receipt, not from a runner-provided key field.
pub struct AuthorizedInput {
    input: Input,
    grant: Grant,
    input_digest: String,
    grant_digest: String,
    owner_sequence: Option<u64>,
}

impl AuthorizedInput {
    pub fn verify(
        evidence: &commonty_ci_client::start::Evidence,
        assignment: &JobAssignment,
        pins: &commonty_ci_client::start::Pins,
        owner: Option<String>,
        now: u64,
    ) -> Result<Self, String> {
        Self::matching(commonty_ci_client::start::verify(evidence, assignment, pins, owner.as_deref(), now)?, assignment)
    }

    /// An attempt of a run the box holds the pack of (machines.rs)
    pub fn verify_run(
        evidence: &commonty_ci_client::start::Evidence,
        assignment: &JobAssignment,
        pins: &commonty_ci_client::start::Pins,
        own: bool,
        now: u64,
    ) -> Result<Self, String> {
        Self::matching(commonty_ci_client::start::verify_run(evidence, assignment, pins, own, now)?, assignment)
    }

    fn matching(checked: commonty_ci_client::start::Checked, assignment: &JobAssignment) -> Result<Self, String> {
        let verified = checked.input();
        if verified.job != assignment.job
            || verified.requirements != assignment.requirements
            || verified.effect != assignment.effect
            || assignment.attempt == 0
            || assignment.id == 0
            || assignment.generation == 0
            || assignment.box_epoch == 0
            || assignment.budget_minutes == 0
            || verified.timeout_seconds.div_ceil(60) > assignment.budget_minutes
            || verified.target.entitlements.iter().any(|g| {
                !assignment
                    .requirements
                    .named
                    .iter()
                    .any(|r| r.grant.as_ref() == Some(g))
            })
        {
            return Err("input does not match authorized assignment".into());
        }
        Ok(Self {
            input: verified.clone(),
            grant: checked.grant().clone(),
            input_digest: checked.input_digest().into(),
            grant_digest: checked.grant_digest().into(),
            owner_sequence: checked.owner_sequence(),
        })
    }
    pub fn input(&self) -> &Input {
        &self.input
    }
    /// An owner permit's number, taken once by the executor (adapter.rs).
    pub fn owner_sequence(&self) -> Option<u64> {
        self.owner_sequence
    }
}

/// One lock covers an attempt throughout launch and result persistence. The
/// spool is host-owned mode0700; guests have no mount or pathname into it.
pub struct AttemptStore {
    root: PathBuf,
    _lock: File,
    journal: Journal,
}

fn private_file(path: &Path, exclusive: bool) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.write(true).read(true);
    if exclusive {
        options.create_new(true);
    } else {
        options.create(true).truncate(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|e| e.to_string())
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("missing journal parent")?;
    let mut random = [0u8; 16];
    getrandom::getrandom(&mut random).map_err(|e| e.to_string())?;
    let temporary = parent.join(format!(".write-{}", hex::encode(random)));
    let result = (|| {
        let mut file = private_file(&temporary, true)?;
        file.write_all(bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        fs::rename(&temporary, path).map_err(|e| e.to_string())?;
        File::open(parent)
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

impl AttemptStore {
    pub fn open(spool: &Path, authorized: &AuthorizedInput) -> Result<Self, String> {
        let assignment = &authorized.grant.assignment;
        let root = spool.join(&assignment.job).join(format!(
            "{}-{}-{}-{}",
            assignment.box_epoch, assignment.id, assignment.attempt, assignment.generation
        ));
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
        let lock = private_file(&root.join("lock"), false)?;
        // A child process forked elsewhere in this process holds a copy of
        // the descriptor until it execs (close-on-exec), so a lock just
        // released can look held for a moment: wait a second before saying
        // another executor runs this attempt.
        let mut tries = 0;
        while lock.try_lock().is_err() {
            tries += 1;
            if tries > 50 {
                return Err("CI attempt is already running".to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let path = root.join("journal.json");
        let expected = Journal {
            version: 1,
            assignment: assignment.clone(),
            input_digest: authorized.input_digest.clone(),
            grant_digest: authorized.grant_digest.clone(),
            state: State::Prepared,
            output: None,
            image: None,
        };
        let journal = match File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_JOURNAL + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > MAX_JOURNAL {
                    return Err("oversized CI journal".into());
                }
                let journal: Journal = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                // A refreshed grant may extend authority for the SAME immutable
                // assignment; it never changes a running attempt's input.
                if journal.version != 1
                    || journal.assignment != expected.assignment
                    || journal.input_digest != expected.input_digest
                {
                    return Err("CI journal assignment or input mismatch".into());
                }
                journal
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                atomic_write(
                    &path,
                    &serde_json::to_vec(&expected).map_err(|e| e.to_string())?,
                )?;
                expected
            }
            Err(e) => return Err(e.to_string()),
        };
        let mut store = Self {
            root,
            _lock: lock,
            journal,
        };
        // The caller owns the process lock now. A prior Running process lost
        // its supervisor; never interpret absence of a result as no effects.
        if store.journal.state == State::Running {
            store.advance(Event::Lost)?;
        }
        Ok(store)
    }

    /// Recovery does not issue authority or start work. The systemd adapter
    /// first confirms that the entire attempt unit is inactive, then takes the
    /// process lock before recording the loss. A live supervisor's journal is
    /// never rewritten by a status request.
    pub(crate) fn recover_inactive(path: &Path, assignment: &JobAssignment) -> Result<(), String> {
        let root = path.parent().ok_or("missing attempt directory")?;
        let lock = private_file(&root.join("lock"), false)?;
        if let Err(e) = lock.try_lock().map_err(std::io::Error::from) {
            if e.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(());
            }
            return Err(e.to_string());
        }
        let journal: Journal = adapter::read_json(path)?;
        if journal.version != 1 || journal.assignment != *assignment {
            return Err("inactive attempt journal binding mismatch".into());
        }
        let mut store = Self {
            root: root.to_path_buf(),
            _lock: lock,
            journal,
        };
        if store.journal.state == State::Running {
            store.advance(Event::Lost)?;
        }
        Ok(())
    }

    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    fn save(&self, journal: &Journal) -> Result<(), String> {
        atomic_write(
            &self.root.join("journal.json"),
            &serde_json::to_vec(journal).map_err(|e| e.to_string())?,
        )
    }

    fn advance(&mut self, event: Event) -> Result<(), String> {
        let phase =
            transition(self.journal.state.phase(), event).ok_or("invalid CI attempt transition")?;
        let mut next = self.journal.clone();
        next.state = State::from_phase(phase);
        self.save(&next)?;
        self.journal = next;
        Ok(())
    }

    /// `image`: the SHA-256 of the image the host boots for it, recorded with
    /// the start so that no attempt runs without its image known
    pub fn start(&mut self, input: &AuthorizedInput, image: &str, now: u64) -> Result<(), String> {
        if !commonty_control_worker::protocol::reference(image) {
            return Err("an attempt starts on one image, named by its hash".into());
        }
        if input.grant.assignment != self.journal.assignment
            || input.input_digest != self.journal.input_digest
            || input.grant.issued > now
            || input.grant.expires <= now
        {
            return Err("first CI execution requires a current exact-attempt input grant".into());
        }
        let phase = transition(self.journal.state.phase(), Event::Start)
            .ok_or("invalid CI start transition")?;
        let mut next = self.journal.clone();
        next.state = State::from_phase(phase);
        next.grant_digest = input.grant_digest.clone();
        next.image = Some(image.into());
        self.save(&next)?;
        self.journal = next;
        Ok(())
    }
    pub fn lost(&mut self) -> Result<(), String> {
        self.advance(Event::Lost)
    }
    pub fn cancel_prepared(&mut self) -> Result<(), String> {
        self.advance(Event::Cancel)
    }

    pub fn candidate(&mut self, output: Output, input: &AuthorizedInput) -> Result<(), String> {
        let chosen = self.journal.image.as_deref().ok_or("the attempt has no image recorded")?;
        if !commonty_ci_client::output_matches(
            &output,
            &self.journal.assignment,
            &input.input,
            &self.journal.input_digest,
            chosen,
        ) {
            return Err("output does not match CI attempt".into());
        }
        let phase = transition(self.journal.state.phase(), Event::Output)
            .ok_or("attempt cannot produce output")?;
        let mut next = self.journal.clone();
        next.state = State::from_phase(phase);
        next.output = Some(output);
        self.save(&next)?;
        self.journal = next;
        Ok(())
    }

    /// A verified controller acceptance receipt is applied by the embedding
    /// adapter only after checking exact job/attempt and result digest.
    pub fn accepted(&mut self, approval: &Signed, subject: &VerifyingKey) -> Result<(), String> {
        let output = commonty_ci_client::verify_approval(approval, subject)?;
        if self.journal.output.as_ref() != Some(&output) {
            return Err("approval does not match candidate".into());
        }
        self.advance(Event::Verify)
    }
}
