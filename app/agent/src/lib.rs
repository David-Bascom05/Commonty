//! Developer settings (docs/design/agent.md): programs on this computer
//! use the Commonty app's unlocked session, as ssh-agent lends SSH keys.
//! The requests and their checks (`proto`), frames (`frame`), the socket or
//! pipe with the caller's identity (`ipc`), which program is asking
//! (`peer`), approvals and asking limits (`gate`), the app's side
//! (`server`), the commands' side (`client`) and their table (`commands`), and putting the commands on
//! PATH (`install`)
pub mod browser;
pub mod client;
pub mod commands;
#[cfg(target_os = "linux")]
pub mod desktop;
pub mod frame;
pub mod gate;
pub mod install;
pub mod ipc;
pub mod keyed;
pub mod peer;
pub mod proto;
pub mod server;
pub mod sshagent;

/// The mark, as bytes kept whole in each command's file: optimised builds
/// split or fold a string constant, never a used static array
#[used]
pub static MARK_BYTES: [u8; install::MARK.len()] = {
    let src = install::MARK.as_bytes();
    let mut out = [0u8; install::MARK.len()];
    let mut i = 0;
    while i < src.len() {
        out[i] = src[i];
        i += 1;
    }
    out
};

/// Each command calls this once, so its file carries the mark the app
/// knows its own copies by (install.rs)
pub fn mark() {
    std::hint::black_box(&MARK_BYTES);
    // read through: the bytes are there at run time, so in the file
    let _ = unsafe { std::ptr::read_volatile(MARK_BYTES.as_ptr()) };
}
