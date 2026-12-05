//! Developer settings (docs/design/agent.md): programs on this computer
//! use the Commonty app's unlocked session, as ssh-agent lends SSH keys.
//! The requests and their checks (`proto`), frames (`frame`), the socket or
//! pipe with the caller's identity (`ipc`), which program is asking
//! (`peer`), approvals and asking limits (`gate`), the app's side
//! (`server`), the commands' side (`client`), and putting the commands on
//! PATH (`install`)
pub mod client;
pub mod frame;
pub mod gate;
pub mod install;
pub mod ipc;
pub mod peer;
pub mod proto;
pub mod server;

/// Each command calls this once, so its file carries the mark the app
/// knows its own copies by (install.rs)
pub fn mark() {
    std::hint::black_box(install::MARK);
}
