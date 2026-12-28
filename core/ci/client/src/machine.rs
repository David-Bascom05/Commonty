//! What a job asks of a box: its size, its time, the image's system and
//! licence, and whose cache it reads. The device that sends one job and the
//! box that runs a whole run ask the same.
use crate::{digest, Cache, Input};
use commonty_ci_workflow::images::{Image, Os, Size};
use commonty_control_worker::protocol::{windows_slot, ResourceRequest, ResourceUse};
use serde_json::Value;

/// What a job asks of the owner's own box when its workflow says nothing:
/// GitHub's standard runner and time limit, held to the box's limits
pub const OWN_SIZE: Size = Size { cpu_millis: 4000, memory_bytes: 16 << 30, scratch_bytes: 32 << 30 };
pub const OWN_SECONDS: u64 = 6 * 3600;
pub const OWN_MOST_SECONDS: u64 = 24 * 3600;
/// On other people's boxes GitHub's small runner, for half an hour (the
/// minutes are reserved from the account's month)
pub const PUBLIC_SIZE: Size = Size { cpu_millis: 2000, memory_bytes: 7 << 30, scratch_bytes: 16 << 30 };
pub const PUBLIC_SECONDS: u64 = 1800;
/// The most a public job runs, whatever its workflow says
pub const PUBLIC_MOST_SECONDS: u64 = 6 * 3600;

pub fn seconds(own: bool, minutes: Option<u64>) -> u64 {
    let (usual, most) = if own { (OWN_SECONDS, OWN_MOST_SECONDS) } else { (PUBLIC_SECONDS, PUBLIC_MOST_SECONDS) };
    minutes.map_or(usual, |m| m.saturating_mul(60).min(most))
}

pub fn requirements(size: Size, named: Vec<ResourceUse>) -> ResourceRequest {
    ResourceRequest { cpu_millis: size.cpu_millis, memory_bytes: size.memory_bytes, scratch_bytes: size.scratch_bytes, named }
}

pub fn os_of(os: Os) -> crate::Os {
    match os {
        // the emulator runs in a Linux guest
        Os::Linux | Os::Android => crate::Os::Linux,
        Os::Windows => crate::Os::Windows,
        Os::MacOs => crate::Os::MacOs,
    }
}

/// The job on this image of the owner's box, with its size there; for
/// Windows the box's licence and its one Windows slot
pub fn on_own_box(input: &mut Input, image: &Image, size: Size, box_key: &str) {
    let mut named = vec![];
    input.target.image = image.name.clone();
    input.target.os = os_of(image.os);
    if image.box_licence {
        let grant = digest(format!("commonty-ci/windows-licence/v1\0{box_key}").as_bytes());
        input.target.entitlements = vec![grant.clone()];
        named.push(ResourceUse { id: windows_slot(box_key), units: 1, grant: Some(grant) });
    }
    input.requirements = requirements(size, named);
}

/// The repository's cache on the owner's box: none for a fork's, a tag's or a
/// release's (what ships is built from its commit alone), and written only by
/// the default branch's own runs
pub fn cache_of(repo: &str, event: &str, fork: bool, github: &Value) -> Option<Cache> {
    let git_ref = github["ref"].as_str().unwrap_or_default();
    if fork || event == "release" || git_ref.starts_with("refs/tags/") {
        return None;
    }
    let default = github["event"]["repository"]["default_branch"].as_str();
    let own = matches!(event, "push" | "schedule" | "workflow_dispatch");
    let write = own && default.is_some_and(|b| git_ref.strip_prefix("refs/heads/") == Some(b));
    Some(Cache { repo: repo.into(), write })
}
