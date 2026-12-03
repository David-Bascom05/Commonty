//! The few things the window may ask the app for, and what it gets back.
//! Nothing here carries a key: the window sees status, names and the bytes
//! of one thing it shows
use crate::settings::Settings;
use serde::{Deserialize, Serialize};

/// Every command the window can call. The capability file allows exactly
/// these and the audit holds it to that
pub const COMMANDS: &[&str] = &[
    "status",
    "list_things",
    "open_thing",
    "unlock",
    "lock",
    "activity",
    "sign_in",
    "set_setting",
];

/// The permission that lets the window call a command
pub fn permission(command: &str) -> String {
    format!("allow-{}", command.replace('_', "-"))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// this device belongs to an account
    pub set_up: bool,
    pub unlocked: bool,
    /// the key store wants the device PIN to unlock
    pub needs_pin: bool,
    /// where the device key is kept, in words
    pub key_store: String,
    pub version: String,
    /// the ways in this device offers besides approval (docs/design/accounts.md)
    pub sign_in: Vec<String>,
    pub settings: Settings,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Thing {
    pub name: String,
    pub size: u64,
    /// seconds since 1970
    pub time: u64,
}

/// One thing, decrypted for the window to show and nothing else
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct View {
    pub name: String,
    pub size: u64,
    /// the text, when it is text
    pub text: Option<String>,
}

/// Larger things are not sent whole to the window
pub const VIEW_LIMIT: usize = 16 << 20;

pub fn view(name: &str, bytes: &[u8]) -> View {
    let text = (bytes.len() <= VIEW_LIMIT)
        .then(|| std::str::from_utf8(bytes).ok())
        .flatten()
        .filter(|t| !t.contains('\0'))
        .map(str::to_string);
    View {
        name: name.to_string(),
        size: bytes.len() as u64,
        text,
    }
}

/// How a device joins or opens an account (docs/design/accounts.md, Signing
/// in). Passkey and security-key steps run in the app, never in the window
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "way", rename_all = "camelCase")]
pub enum SignIn {
    /// approved by a device already in: the code it shows, typed or scanned
    Approve { code: String },
    SecurityKey,
    NativePasskey,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_named_as_tauri_names_them() {
        assert_eq!(permission("list_things"), "allow-list-things");
        assert_eq!(COMMANDS.len(), 8);
    }

    #[test]
    fn only_text_is_shown_as_text() {
        assert_eq!(view("a", b"hello").text.as_deref(), Some("hello"));
        assert_eq!(view("a", &[0xff, 0xfe]).text, None);
        assert_eq!(view("a", b"a\0b").text, None);
        let big = vec![b'a'; VIEW_LIMIT + 1];
        assert_eq!(view("a", &big).text, None);
        assert_eq!(view("a", &big).size, VIEW_LIMIT as u64 + 1);
    }

    #[test]
    fn sign_in_ways_parse() {
        let a: SignIn = serde_json::from_str(r#"{"way":"approve","code":"12-34"}"#).unwrap();
        assert_eq!(a, SignIn::Approve { code: "12-34".into() });
        assert!(serde_json::from_str::<SignIn>(r#"{"way":"password"}"#).is_err());
    }
}
