//! What the first versions with drafts save and read (main at f94176fd5, their
//! code word for word): a draft of today's is theirs to open whole or not at all
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct DraftFile {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub hash: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct DraftText {
    pub to: String,
    pub subject: String,
    pub body: String,
    pub files: Vec<DraftFile>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Draft {
    #[serde(flatten)]
    pub text: DraftText,
    /// when it was typed (seconds)
    #[serde(default)]
    pub at: u64,
}

pub(crate) fn encode(draft: &Draft) -> Vec<u8> {
    serde_json::to_vec(draft).unwrap()
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Draft> {
    serde_json::from_slice(bytes).ok()
}

/// Whether they open the draft as it is kept on this device
#[cfg(unix)]
pub(crate) fn opens(d: &commonty_app_device::device::Device, id: &str) -> bool {
    decode(&d.saves("mail").read(&super::name_of(id).unwrap()).unwrap().unwrap().bytes).is_some()
}
