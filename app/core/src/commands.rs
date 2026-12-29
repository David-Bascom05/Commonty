//! The few things the window may ask the app for, and what it gets back.
//! Nothing here carries a key: the window sees status, names and the bytes
//! of one thing it shows
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// Every command the window can call. The capability file allows exactly
/// these and the audit holds it to that
pub const COMMANDS: &[&str] = &[
    "status",
    "list_things",
    "open_thing",
    "open_pdf",
    "open_mail_pdf",
    "open_git_pdf",
    "file_token",
    "unlock",
    "lock",
    "leave",
    "activity",
    "notices",
    "sign_in",
    "manage",
    "mail",
    "monty",
    "rewrite",
    "set_setting",
    "my_boxes",
    "rename_box",
    "remove_box",
    "storage_usage",
    "admin",
    "try_now",
    "change_pin",
    "add_box",
    "control",
    "git",
    "scan_code",
    "opened_code",
    "opened_note",
    "org",
    "agent",
    "photos",
    "movies",
    "music",
    "pages",
    "pdf",
    "apps",
    "games",
    "guests",
    "network",
    "computers",
    "ai",
    "crash",
    "backups",
    "buckets",
    "api_keys",
    "git_save",
    "git_add",
    "projects",
    "dictation",
    "passwords",
    "people",
    "explain",
    "emoji",
    "files",
    "tv",
    "translate",
    "here",
];

/// The commands a locked window may call: unlocking, signing in or
/// recovering, and what the lock screen shows. The app refuses every other
/// one before it runs (commonty-app's `gated`), so a new command is refused
/// while locked until it is added here
pub const WHILE_LOCKED: &[&str] = &[
    // what the lock screen shows, and locking again
    "status",
    "lock",
    // unlocking
    "unlock",
    // signing in and recovering, with a code scanned or opened by a link
    "sign_in",
    "scan_code",
    "opened_code",
    // no content: only whether the window still holds something typed, and
    // the person's yes to closing. Refused, the flag would stay at what was
    // said before the lock (lib.rs asks it at the close), and a question open
    // when the idle lock came could not be answered
    "leave",
];

/// Where a signed-in device's QR code leads: the code is after the `#`, which
/// no server is ever sent
pub const ADD_LINK: &str = "https://commonty.org/add#";

/// A code read from another device's screen, or the link holding one, as it
/// would be typed: letters, digits and dashes, nothing else reaches the window
pub fn scanned_code(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.strip_prefix(ADD_LINK).or_else(|| t.strip_prefix("commonty://add#")).unwrap_or(t);
    (!t.is_empty() && t.len() <= 64 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .then(|| t.to_ascii_uppercase())
}

/// What a mail's notice on a phone was pressed for
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Noted {
    pub id: String,
    /// "open", "archive" or "reply"
    pub act: String,
}

/// As the phone hands it over: a message's id and one of the three, nothing
/// else reaches the window
pub fn noted(said: &serde_json::Value) -> Option<Noted> {
    let (id, act) = (said["id"].as_str()?, said["act"].as_str()?);
    let hex = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (hex && ["open", "archive", "reply"].contains(&act)).then(|| Noted { id: id.into(), act: act.into() })
}

/// What another app gave to be sent as a mail: who to, where it was an address
/// that was pressed, its words, and how many files wait to be attached
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Shared {
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub text: String,
    pub files: usize,
    /// files that could not be taken
    pub refused: u64,
}

/// As the phone hands it over. Any app can say anything here: it is words in
/// a mail the person sees whole before they send it, and nothing else
pub fn shared(said: &serde_json::Value, files: usize) -> Option<Shared> {
    const LONGEST: usize = 100_000;
    let clean = |s: &str, lines: bool| -> String {
        s.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || (lines && matches!(c, '\n' | '\t'))).take(LONGEST).collect()
    };
    let word = |k: &str| said[k].as_str().unwrap_or_default();
    let mut s = Shared { subject: clean(word("subject"), false), text: clean(word("text"), true), files, refused: said["refused"].as_u64().unwrap_or(0), ..Shared::default() };
    // mailto:bob@example.org,ann?subject=Garden&body=At%20ten (RFC 6068)
    if let Some((_, link)) = word("link").split_once(':').filter(|(scheme, _)| scheme.eq_ignore_ascii_case("mailto")) {
        let (to, rest) = link.split_once('?').unwrap_or((link, ""));
        s.to = clean(&unescaped(to), false);
        for (name, value) in rest.split('&').filter_map(|p| p.split_once('=')) {
            let value = unescaped(value);
            let (at, lines) = match name.to_ascii_lowercase().as_str() {
                "to" => (&mut s.to, false),
                "cc" => (&mut s.cc, false),
                "bcc" => (&mut s.bcc, false),
                "subject" => (&mut s.subject, false),
                "body" => (&mut s.text, true),
                _ => continue,
            };
            if !at.is_empty() {
                at.push_str(if lines { "\n" } else { ", " });
            }
            at.push_str(&clean(&value, lines));
        }
    }
    (s != Shared::default()).then_some(s)
}

// %20 and the like; one that is none stands as it is
fn unescaped(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = |at: usize| b.get(at).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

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
    /// this phone has no screen lock, so no key can be made: set one first
    pub needs_lock: bool,
    /// the last unlock found this device's key gone (its TPM cleared): sign
    /// in another way to set it up again
    pub key_gone: bool,
    /// the app ended itself at the last lock: what did not finish locking
    /// (the device's hooks.rs), until the next unlock
    pub ended_for: Vec<String>,
    /// where the device key is kept, in words
    pub key_store: String,
    pub version: String,
    /// the ways in this device offers besides approval (docs/design/accounts.md)
    pub sign_in: Vec<String>,
    pub settings: Settings,
    /// the account, once this device belongs to one and is unlocked
    pub account: Option<AccountView>,
    /// a name held at sign-up, and until when (seconds since 1970)
    pub holding: Option<Holding>,
    /// this device asked to join and waits for a device already in
    pub joining: Option<Joining>,
    /// the account's username, also while locked (the lock screen shows it)
    pub username: Option<String>,
    /// the members' mail domain (fleet.json `sshDomain`)
    pub mail_domain: String,
    /// an update installed and waiting for a restart, which comes once locked
    pub update_ready: Option<String>,
    /// unlocked, and the users, storage or mail service does not answer
    pub offline: bool,
    /// unlocked, and the boxes or the relay refuse what this device signs
    /// because its clock is wrong
    pub clock_wrong: bool,
    /// the add-a-device code can be read with this device's camera (`scan_code`)
    pub can_scan: bool,
    /// Git only reads here: phones have no git to push with
    pub git_read_only: bool,
    /// organisations and spaces are shown (`org::ORGANISATIONS`)
    pub organisations: bool,
    /// Developer settings is offered: a computer, whose terminal can use the
    /// app (docs/design/agent.md); phones have none
    pub developer: bool,
    /// the apps this build has (apps::BUILT), for Settings, Apps; a guest's
    /// account has Games alone
    pub apps: Vec<String>,
    /// the account is a guest's (docs/design/games.md, Guests)
    pub guest: bool,
    /// what this device still has to upload, and why it waits, if it does
    pub uploads: Uploads,
    /// a phone: Settings shows its lock screen's previews
    pub lock_previews: bool,
    /// the users service showed two histories, each signed (accounts.md,
    /// Names: copies): why, in words
    pub users_forked: Option<String>,
    /// Separate from personal storage: every shared namespace needs its own admission.
    pub shared_protection: Option<SharedProtection>,
    /// this release protects against losing a home (storage's protection.rs)
    pub protects: bool,
    /// locked: files on this device alone, which setting it up again leaves
    /// behind (storage's unsent.rs); none when not known
    pub files_alone: Option<usize>,
    /// the same of what the apps keep for themselves, such as passwords and pages
    pub apps_alone: Option<usize>,
    /// files whose pieces are on no box and in no cache here, by two looks a
    /// day apart (storage's missing.rs)
    pub not_on_boxes: Vec<String>,
    /// which files are not on the boxes could not be read: not known
    pub not_on_boxes_unknown: bool,
    /// the boxes are in only this many homes (one or two), so the files are
    /// not protected against losing a home
    pub homes_short: Option<usize>,
    /// saves kept on this device that could not be read (inbox::unread)
    pub unread_saves: Option<UnreadSaves>,
    /// the saves kept on this device could not be read: not known
    pub unread_saves_unknown: bool,
    /// crash reports waiting for the person to send or not (crash reports
    /// on and Always send off; docs/design/app.md, Crash reports)
    pub crash_waiting: usize,
    /// Files in the system's file manager (docs/design/files-drive.md), where
    /// this system has it: its path, whether it is there, and why not
    pub files_folder: serde_json::Value,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnreadSaves {
    pub count: usize,
    /// when the oldest was saved, seconds
    pub oldest: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SharedProtection {
    pub protected: usize,
    pub best_effort: usize,
    pub pending: usize,
    pub checked_at: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Uploads {
    /// bundles here not on the boxes yet
    pub waiting: usize,
    /// files, an app's own too, that are not on the boxes and cannot be sent
    /// from here, so not everything is there though nothing waits
    pub missing: usize,
    /// the last upload's error, until one goes up
    pub error: Option<String>,
    /// nothing of this account is on a box yet, and has not been for a while
    pub unstored: bool,
    /// the newest saves on this device were found damaged in the last week:
    /// one may be missing
    pub damaged: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub username: String,
    pub ways: Vec<WayView>,
    /// down to one way in besides the recovery key: add a second device or a security key
    pub reminder: bool,
    /// an admin of the fleet: invites and makes admins
    pub admin: bool,
    /// a replaced recovery key the users service or some boxes do not hold yet
    pub recovery_unfinished: bool,
    /// the boxes hold a change made with the recovery key alone that takes
    /// every approved device away: replace the recovery key from here
    pub recovery_used_elsewhere: bool,
    /// removals of the account's ways asked and waiting (accounts.md,
    /// Losing things): shown on every device until done or called off
    pub removals: Vec<RemovalView>,
    /// this device was approved by another (it may dispute a device's ask)
    pub vouched: bool,
    /// device changes left before the recovery key must be typed once
    pub device_changes_left: u64,
    /// the account's chain is long: typing the recovery key once writes a
    /// checkpoint it starts from (storage.md, Checkpoints)
    pub checkpoint_due: bool,
    /// boxes too old to take a checkpoint: named while one is due
    pub old_boxes: Vec<String>,
    /// time to check the recovery key is still at hand (RECOVERY_CHECK_DAYS
    /// since it was last typed or shown on this device), apart from `reminder`
    pub recovery_check_due: bool,
    /// a device asked to replace the recovery key (a lost one): shown on
    /// every device, called off from any
    pub root_ask: Option<RootAskView>,
    /// "Test my recovery": whether one runs, and what the last one found
    #[serde(default)]
    pub recovery_test: RecoveryTestView,
    /// closed with the recovery key (accounts.md, Closing an account): it
    /// only restores or downloads now, until `until`
    pub closed: Option<ClosedView>,
    /// declared in the fleet's config: "test" (accounts.md, Declared accounts)
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryTestView {
    pub running: bool,
    pub last: Option<TestedView>,
}

/// Some files brought back with the recovery key alone (storage.md, Testing a
/// restore). A good result never stands without what it did not prove
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TestedView {
    /// when it ended, seconds since 1970
    pub at: u64,
    /// "good", "weakened", "failed", "nothing" or "notTested", and then `why`
    pub outcome: String,
    pub why: Option<String>,
    /// the account's files, those brought back and compared, and their bytes
    pub files: u64,
    pub restored: u64,
    pub bytes: u64,
    /// files and older versions not whole on the boxes
    pub not_whole: u64,
    pub faults: Vec<String>,
    /// some of the files that did not come back
    pub failed: Vec<String>,
    pub not_proved: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClosedView {
    /// when it was closed, and until when it can be restored, seconds
    pub since: u64,
    pub until: u64,
    /// past it: everything in it is being erased, and nothing restores it
    pub expired: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RootAskView {
    /// the device that asked, by its name
    pub by: String,
    pub by_me: bool,
    /// when it may take over, seconds since 1970
    pub until: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RemovalView {
    /// the way asked of, hex, and its name as the devices list shows it
    pub key: String,
    pub name: String,
    /// who asked, as its name shows (a device's own name, which it chose)
    pub by: String,
    /// who asked, for the logic: "me", "root", "unapproved" or "device"
    pub asker: String,
    pub by_me: bool,
    /// when it takes effect, seconds
    pub until: u64,
    /// a device of the account cancels it by syncing
    pub contestable: bool,
    /// another device disputed it: the recovery key decides
    pub disputed: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WayView {
    /// the way's key, hex: what `manage` names it by
    pub key: String,
    /// "device", "security key", "passkey", "password"
    pub kind: String,
    pub name: String,
    pub this_device: bool,
    /// approved by another device: its removal waits a day
    pub vouched: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Holding {
    pub name: String,
    pub until: u64,
    /// held for a guest's link (docs/design/games.md, Guests)
    pub guest: bool,
}

/// What a new device shows for a device already in to approve: the code to
/// type, and the same as a QR code (rows of dark and light modules)
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Joining {
    /// the account's name, once known
    pub name: String,
    /// the code this device shows; empty when it took another device's
    pub code: String,
    pub qr: Vec<String>,
    /// the digits to compare with the other device's screen, once both have them
    pub check: Option<String>,
}

/// The signed-in device's side of adding one (accounts.md, Adding a device)
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Adding {
    /// "waiting" (no device has asked), "asking" (one has, not yet ready),
    /// "ready" (approve or not), "expired" or "added"
    pub state: String,
    /// this device's code and its QR code, when it shows one
    pub code: String,
    pub qr: Vec<String>,
    /// who is asking: the name it gives itself, and its kind in words
    pub name: String,
    pub kind: String,
    /// the digits both screens show
    pub check: Option<String>,
    /// an older app asks: there are no digits
    pub older: bool,
    /// a TV asks: it gets films to play, and nothing of the account
    /// (docs/design/tv.md)
    pub tv: bool,
}

/// A TV that was let in, for Settings, Devices
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TvView {
    /// its key, hex: what `manage` names it by
    pub key: String,
    pub name: String,
    pub added: u64,
    /// it asks for a PIN
    pub pin: bool,
    /// the photo albums it shows
    pub albums: Vec<String>,
}

/// What a sign-in step gives back to show
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// the recovery key, this once, to be written down
    pub recovery: Option<String>,
    pub holding: Option<Holding>,
    pub joining: Option<Joining>,
    /// signed in: the device is set up and unlocked
    pub done: bool,
    /// the fingerprint both devices show when one approves the other
    pub fingerprint: Option<String>,
    /// what is left before a change holds everywhere
    pub pending: Option<String>,
    /// the groups of the recovery key to type back, counted from 1
    pub check: Option<Vec<u8>>,
    /// adding a device, on the device already in
    pub adding: Option<Adding>,
    /// the TVs let in, when they were asked for
    pub tvs: Option<Vec<TvView>>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Thing {
    /// Stable shared namespace, absent for personal files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub name: String,
    pub size: u64,
    /// seconds since 1970
    pub time: u64,
    /// saved in a shared space on this device, and not sent yet
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unsent: bool,
    /// what it is shown as, where that is not its name: a second version
    /// that an earlier version of the app named by a number
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One thing, decrypted for the window to show and nothing else
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct View {
    pub name: String,
    pub size: u64,
    /// the text, when it is text
    pub text: Option<String>,
}

/// One of the member's own boxes, for Settings, Hardware
/// (docs/design/accounts.md, Privacy: "this box is mine")
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BoxView {
    /// the box's name in the fleet: what `rename_box` and `remove_box` take
    pub id: String,
    /// the member's own name for it
    pub name: String,
    /// seconds since 1970
    pub added: u64,
    /// answering this device now
    pub up: bool,
    /// taken off the account, and still keeping files that have not moved
    pub leaving: bool,
}

/// The account's storage, as one "X of Y" (docs/design/accounts.md, Storage
/// limits): every piece stored counts, spares included
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub used: u64,
    pub limit: u64,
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
/// in). Passkey and security-key steps run in the app, never in the window.
/// `pin` is the device PIN where the key store wants one (as for unlock)
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "way", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SignIn {
    /// a phone without a screen lock: Android's screen for setting one
    ScreenLock,
    /// sign-up, first: the invite's code and the username, held 30 minutes
    Hold { invite: String, name: String },
    /// sign-up, then: the recovery key, made and shown, and the groups of it
    /// to type back; nothing is created yet
    Prepare,
    /// sign-up, last: the groups typed back, then this device and the
    /// recovery key become the ways in
    Create { pin: Option<Zeroizing<String>>, check: Zeroizing<String> },
    /// a guest's sign-up, after the link's username is held: a display name
    /// and this device the one way in; no recovery key, no email, no
    /// password (docs/design/games.md, Guests), then the server the link is for
    Guest { display: String, pin: Option<Zeroizing<String>> },
    /// a new device of an account: a code (and QR code) for a device already in
    Join { name: String, pin: Option<Zeroizing<String>> },
    /// a new device, no username typed: with the code a signed-in device
    /// shows (scanned or typed), or without one, showing its own
    Add { code: Option<String>, pin: Option<Zeroizing<String>> },
    /// whether the device already in approved it yet
    Poll { pin: Option<Zeroizing<String>> },
    /// a new device gives up joining
    Stop,
    /// everything else lost: the recovery key alone
    Recovery { name: String, key: Zeroizing<String>, pin: Option<Zeroizing<String>> },
    SecurityKey { name: String, pin: Option<Zeroizing<String>>, key_pin: Option<Zeroizing<String>> },
    NativePasskey { name: String, pin: Option<Zeroizing<String>> },
    Password { name: String, password: Zeroizing<String>, pin: Option<Zeroizing<String>> },
}

/// What a signed-in, unlocked device does to its account. Those that take
/// `pin` ask again even while unlocked (accounts.md: revoking a device,
/// changing passkeys and security keys): the key store's own check runs again
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Manage {
    /// a new device's code, typed or scanned: the decision is made here
    Approve { code: String },
    /// Add a device: a code for the new device to scan or type
    Offer,
    /// or the code the new device shows, typed or scanned here
    Read { code: String },
    /// who is asking now
    Watch,
    /// yes: the device shown is let in
    Allow,
    /// no, or the screen is left: the code is given up
    Deny,
    /// a lost or stolen device or way in, cut off at the boxes and the users service
    Revoke { key: String, pin: Option<Zeroizing<String>> },
    /// the TVs let in
    Tvs,
    /// a TV, cut off at every box within seconds
    RemoveTv { key: String },
    /// the PIN a TV asks for; none: it asks for none
    TvPin { key: String, pin: Option<Zeroizing<String>> },
    /// the photo albums a TV shows, all of them; none: it shows no photo
    TvPhotos { key: String, albums: Vec<String> },
    AddSecurityKey { pin: Option<Zeroizing<String>>, key_pin: Option<Zeroizing<String>> },
    AddPasskey { pin: Option<Zeroizing<String>> },
    SetPassword { password: Zeroizing<String>, pin: Option<Zeroizing<String>> },
    /// replacing the recovery key, first: the current one typed, a new one
    /// made and shown (Step::recovery); nothing changes yet
    NewRecovery { key: Zeroizing<String>, pin: Option<Zeroizing<String>> },
    /// then, once the person says the new key is saved and types back the
    /// groups asked (Step::check): the hand-over at the boxes and the users
    /// service; the old key stops working
    ReplaceRecovery { check: Zeroizing<String> },
    /// the recovery key typed to show it is still at hand (the periodic
    /// check): nothing changes but when it is next asked for
    CheckRecovery { key: Zeroizing<String> },
    /// some files brought back with the recovery key alone and compared: it
    /// runs behind the window (AccountView::recovery_test)
    TestRecovery { key: Zeroizing<String> },
    /// a lost recovery key: a new one made and shown (Step::recovery,
    /// Step::check), nothing asked yet
    AskRecovery { pin: Option<Zeroizing<String>> },
    /// the new key's groups typed back: the ask goes to the users service,
    /// and the key takes over after the wait unless called off
    ConfirmAskRecovery { check: Zeroizing<String> },
    /// a replacement asked by any device, called off from this one
    CancelAskRecovery { pin: Option<Zeroizing<String>> },
    /// after the wait, on the device that asked: the new key typed once more,
    /// the users service and then the boxes take it
    FinishAskRecovery { key: Zeroizing<String>, pin: Option<Zeroizing<String>> },
    /// a replacement the boxes hold and the users service does not, with no
    /// saved step left to finish it: both keys typed again
    FinishRecovery { old: Zeroizing<String>, new: Zeroizing<String>, pin: Option<Zeroizing<String>> },
    /// a removal asked, decided with the recovery key: removed at once, or called off
    DecideRemoval { key: String, recovery: Zeroizing<String>, remove: bool, pin: Option<Zeroizing<String>> },
    /// the recovery key typed once, so devices may approve and revoke again
    RenewWithRecovery { recovery: Zeroizing<String>, pin: Option<Zeroizing<String>> },
    /// "Not me": a removal another device asked, left to the recovery key
    DisputeRemoval { key: String, pin: Option<Zeroizing<String>> },
    /// closing the account: its recovery key typed, as only it closes one
    /// (accounts.md, Closing an account); restorable for 90 days
    CloseAccount { recovery: Zeroizing<String>, pin: Option<Zeroizing<String>> },
    /// a closed account opened again, within its 90 days, from this device
    RestoreAccount { pin: Option<Zeroizing<String>> },
    /// everything in the account downloaded, into a folder the person picks
    /// in the system's dialog (never named by the window); asks again first
    ExportAll { pin: Option<Zeroizing<String>> },
}

/// The inbox (docs/design/email.md, Reading): one list with filters, a
/// message, marks that train the spam filter, member mail, aliases. Mail is
/// opened in the app; the window gets what it shows
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Mail {
    /// the list as this device has it, waiting for nothing
    List { filter: MailFilter },
    /// what the boxes hold, taken in, and the addresses asked for again: the
    /// screen calls it behind the list it has drawn
    TakeIn,
    /// `quietly` writes nothing (the screen marks it read after), so it
    /// waits for no sync
    Open { id: String, #[serde(default)] quietly: bool },
    Mark { id: String, read: Option<bool>, spam: Option<bool> },
    /// the same for several at once, as one change; `archived` puts them away
    /// or back into the inbox, `trashed` into the Trash or back to where they
    /// were. Answers the `ids` it changed something of,
    /// which are what an Undo puts back
    MarkAll { ids: Vec<String>, #[serde(default)] read: Option<bool>, #[serde(default)] spam: Option<bool>, #[serde(default)] archived: Option<bool>, #[serde(default)] trashed: Option<bool> },
    Label { ids: Vec<String>, label: String, on: bool },
    /// a star on each of these messages, or off them
    Star { ids: Vec<String>, on: bool },
    /// a label's colour, one of the window's names for them; none: grey
    LabelColour { label: String, colour: Option<String> },
    /// a label put before another in the column, or last
    LabelPut { label: String, before: Option<String> },
    /// received messages out of the inbox until a time, or back in it. Answers
    /// how each was (`was`), which given here again takes it back
    Snooze { emails: Vec<MailSnooze> },
    /// what stands under a new mail (`MailSignature`)
    Signature,
    SignatureSave { text: String },
    /// one of its copies let go
    SignatureDrop { text: String },
    /// the person's groups of people, by name (`MailGroup`)
    Groups,
    /// a new one, or `id` changed
    GroupSave { id: Option<String>, name: String, people: Vec<String> },
    GroupDelete { id: String },
    /// the members this person has written with, the latest first: from their
    /// own mail alone, so it names nobody they do not know
    People,
    /// to members, each a copy sealed for them on this device: `to`, `cc`
    /// and `bcc` are names with commas between. To an alias, only once the
    /// person confirms the username it reaches (`confirm`, by alias): the
    /// mail service alone says whose an alias is. To several, a draft keeps
    /// who has it, so `draft` is needed
    /// The files attached (`Attach`) go with it, sealed whole; a copy is
    /// kept in the sender's own inbox as sent
    /// `files` are the draft's; `draft` is done with once it is sent
    Send { to: String, #[serde(default)] cc: String, #[serde(default)] bcc: String, subject: String, body: String, #[serde(default)] confirm: BTreeMap<String, String>, #[serde(default)] files: Vec<DraftFile>, #[serde(default)] draft: Option<DraftRef> },
    /// whether `Send` of the same would send it: whom it reaches, its size.
    /// Nothing leaves the device
    CheckSend { to: String, #[serde(default)] cc: String, #[serde(default)] bcc: String, subject: String, body: String, #[serde(default)] confirm: BTreeMap<String, String>, #[serde(default)] files: Vec<DraftFile>, #[serde(default)] draft: Option<DraftRef> },
    /// a message's files kept as a new draft's, to send them on
    Forward { id: String },
    /// files picked by the person in the system's own dialog, added to a
    /// draft's: the window never names a file
    /// (on a phone out of its gallery, with `photos`, or a photo taken now,
    /// with `camera`); large photos in `size`
    Attach { #[serde(default)] files: Vec<DraftFile>, #[serde(default)] photos: bool, #[serde(default)] camera: bool, #[serde(default)] size: PhotoSize },
    /// what a draft's photos take in each size (`PhotoSizes`), or null; and
    /// its files with the photos in another
    PhotoSizes { files: Vec<DraftFile> },
    PhotoSize { files: Vec<DraftFile>, size: PhotoSize },
    /// what another app on the phone shared last (`Shared`), or null; and its
    /// files, added to a draft's
    Shared,
    AttachShared { #[serde(default)] files: Vec<DraftFile>, #[serde(default)] size: PhotoSize },
    /// the same with the files last dropped on the window, whose paths the
    /// app keeps to itself
    AttachDropped { #[serde(default)] files: Vec<DraftFile>, #[serde(default)] size: PhotoSize },
    /// the same with files pasted into the text, a picture of the screen say:
    /// the window has their bytes and no more
    AttachPasted { #[serde(default)] files: Vec<DraftFile>, pasted: Vec<Pasted> },
    /// every draft, the newest first
    Drafts,
    DraftOpen { id: String },
    /// kept on this device before the answer: works locked and offline
    /// `on` is what of it the window had when this was typed (none: new)
    DraftSave { id: String, text: DraftText, #[serde(default)] on: Option<String> },
    /// discarded: what `stamp` stands for, on every device
    DraftRemove { draft: DraftRef },
    /// what the messages opened here take on this device (`size`, bytes)
    OpenedSize,
    /// and let go: they are read from a box again
    ClearOpened,
    /// old mail from files the person picks in the system's own dialog
    /// (mbox, or a zip of Google Takeout's), brought in behind the window
    BringOld,
    /// straight from the person's mailbox somewhere else, which is only read;
    /// `server` where the address does not say it. The password is kept nowhere
    BringFrom { address: String, password: Zeroizing<String>, #[serde(default)] server: Option<String> },
    /// how far that is
    OldState,
    StopOld,
    /// one that waits to be sent does not go while its discard can be undone
    DraftHold { id: String, held: bool },
    /// the mails that wait because the mail service gave no answer, but for
    /// those the window has in hand
    SendWaiting { but: Vec<String> },
    /// a draft sent by itself from `when` on (unix seconds), by the first of
    /// the person's devices that is open then, while it says what it says now;
    /// none: not by itself. `confirm` as in `Send`
    SendLater { id: String, when: Option<u64>, #[serde(default)] confirm: BTreeMap<String, String> },
    /// Send was pressed for the draft as it is saved: kept at once on this
    /// device, so that an app that ends before `Send` is asked, while its Undo
    /// stands, sends it when it is open again. `confirm` as in `Send`; none:
    /// taken back
    SendSoon { id: String, confirm: Option<BTreeMap<String, String>> },
    /// mail to people outside Commonty: whether it can be sent, and how each
    /// that was sent in the last 30 days stands (`Outside`)
    Outside,
    /// received messages put elsewhere, as one change; sent ones, spam and what
    /// is in the Trash are passed over. Answers where each came from (`was`),
    /// which given here again takes it back
    Move { moves: Vec<MailMove> },
    /// a folder of the person's own, in another or in none: answers its whole name
    FolderMake { name: String, within: Option<String> },
    /// renamed, with the folders in it
    FolderRename { folder: String, name: String },
    /// the person's filters
    Rules,
    /// one kept, a new one without an id: answers its id
    RuleSave { id: Option<String>, rule: MailRule },
    RuleRemove { id: String },
    /// which mail that is here already it would take (`RuleLook`)
    RuleLook { rule: MailRule },
    /// done with that mail: answers how much there was, and the run's number
    RuleRun { rule: MailRule },
    /// the last run taken back, by its number: what it changed is as it was,
    /// but for what was changed again since. Answers how much mail that was
    RuleUndo { run: u64 },
    /// deleted, with the folders in it: their mail goes back to the inbox.
    /// Answers the folders' names and where the mail was
    FolderRemove { folder: String },
    /// the draft the window has open (and where in it), or none
    DraftKeepOpen { open: Option<serde_json::Value> },
    DraftLastOpen,
    /// one attachment, written where the person picks in the system's own
    /// dialog; never opened
    Save { id: String, index: usize },
    /// every attachment of a message, into a folder the person picks; on a
    /// phone, where a dialog takes one file, as one zip
    SaveAll { id: String },
    /// one attachment's text, as `view` gives a file's
    Look { id: String, index: usize },
    /// a message on paper, through the system's print dialog. `when`: the time
    /// it came, as the page says it
    /// `pictures`: those from other servers stand in it now (`Pictures`), and are
    /// printed as they are there; none is fetched for it
    Print { id: String, when: String, pictures: bool },
    /// a link of the message, by its place in `MailMessage::links`, opened in
    /// the system browser
    OpenLink { id: String, index: usize },
    /// the pictures of an open message that are on other servers, fetched now:
    /// the person asked, and was told that the sender can see it. Answers the
    /// frame's document with them, and how many did not come
    Pictures { id: String },
    Aliases,
    MakeAlias { name: String },
    SwitchAlias { name: String, on: bool },
}

/// A draft as it is saved
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DraftText {
    pub to: String,
    pub subject: String,
    pub body: String,
    pub files: Vec<DraftFile>,
    // what follows is left out where there is none: saved as before
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cc: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bcc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub begun: Option<Begun>,
    /// the message forwarded, while its files are not in the draft yet
    #[serde(rename = "filesOf", skip_serializing_if = "Option::is_none")]
    pub files_of: Option<String>,
    /// the message it answers: a mail program outside shows both as one
    /// conversation by that
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
    /// it waits to be sent, or goes by itself at a time
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub goes: bool,
}

/// A mail that began to go: its words stand, and who has it is
/// not sent it again
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Begun {
    /// the hash of its subject, text and files
    pub words: String,
    pub had: Vec<Had>,
}

/// Someone who has it
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Had {
    /// as it was typed: a username or an alias
    pub name: String,
    pub role: Role,
    pub account: String,
    /// the copy in Sent names them
    pub copied: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    To,
    Cc,
    Bcc,
}

/// A file attached to a draft, kept under `id`, a random name: one made from
/// its bytes would tell whoever has the disk which file it is
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DraftFile {
    /// none in a draft of the version before: its files are kept by hash
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub hash: String,
}

/// How large photos go into a mail: 1024 or 2048 pixels on the long side, or
/// as they are
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PhotoSize {
    Small,
    Medium,
    #[default]
    Full,
}

/// Bytes of a draft's photos in each size, and the one they are in now
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSizes {
    pub small: u64,
    pub medium: u64,
    pub full: u64,
    pub now: PhotoSize,
    /// a message has room for them as they are
    pub full_fits: bool,
}

/// A file pasted into a draft
#[derive(Clone, Deserialize, PartialEq)]
pub struct Pasted {
    pub name: String,
    pub base64: String,
}

// (what was pasted stands in no log)
impl std::fmt::Debug for Pasted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pasted({} bytes)", self.base64.len())
    }
}

/// A draft and what of it the window has seen
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct DraftRef {
    pub id: String,
    pub stamp: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MailFilter {
    pub unread: bool,
    pub members_only: bool,
    pub label: Option<String>,
    /// one of the member's addresses
    pub to: Option<String>,
    /// the spam view instead of the inbox
    pub spam: bool,
    /// the mail this account sent instead of the inbox
    pub sent: bool,
    /// what was archived instead of the inbox
    pub archived: bool,
    /// one of the person's folders instead, by its whole name
    pub folder: Option<String>,
    /// the Trash instead
    pub trash: bool,
    /// what is put off until a time instead, the soonest first
    pub snoozed: bool,
    /// searched on the device, in the summaries and the messages themselves:
    /// everywhere but spam and the Trash, unless one of the folders above is named
    pub text: Option<String>,
    /// the most entries answered, and where to go on from (`MailList::next`);
    /// none: all of them
    pub limit: Option<usize>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MailEntry {
    pub id: String,
    /// a member's username (end to end), or the From header of outside mail
    pub from: String,
    pub from_address: String,
    pub to: String,
    pub subject: String,
    pub date: String,
    pub received: u64,
    pub size: u64,
    /// from a member, its signature checked: end to end
    pub member: bool,
    /// outside mail: "verified" when the sender passed DMARC as Cloudflare
    /// saw it, else "unverified"; "unchecked" while a member's is still to be
    /// checked, "removed" when their device was since removed from their
    /// account; empty for member mail
    pub label: String,
    pub read: bool,
    pub spam: bool,
    pub labels: Vec<String>,
    /// Reply works for member mail only
    pub can_reply: bool,
    /// sent by this account: `to` is whom to
    pub sent: bool,
    /// the display name looks like an address other than `from_address`
    pub spoofed: bool,
    pub attachments: u32,
    /// every message of its conversation, oldest first and itself among them;
    /// empty for one that stands alone
    pub conversation: Vec<String>,
    /// its first words, in a list; empty when they are not known here
    pub start: String,
    /// it, or another of its conversation, has a star
    pub starred: bool,
    /// put off until then
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed: Option<u64>,
    /// it was, and came back into the inbox then: where it stands
    #[serde(skip_serializing_if = "Option::is_none")]
    pub back: Option<u64>,
}

/// Mail to people outside Commonty
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Outside {
    /// the mail service has a way out for it
    pub on: bool,
    /// why this member's is stopped: "bounces" or "reported"
    pub stopped: Option<String>,
    /// the most of them one mail goes to
    pub most: usize,
    /// the person has sent such mail before: they know it can be read on its way
    pub known: bool,
    pub mails: Vec<OutsideMail>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutsideMail {
    /// the message in Sent, and when it was sent
    pub entry: String,
    pub at: u64,
    pub to: String,
    /// waiting, sent, delivered, refused, bounced or reported
    pub state: String,
    /// what the other side said of it
    pub why: Option<String>,
    /// when one that waits is expected to go, in seconds
    pub when: Option<u64>,
}

/// Messages, and the time they are put off to (unix seconds); none: not
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MailSnooze {
    pub ids: Vec<String>,
    pub until: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MailGroup {
    pub id: String,
    pub name: String,
    /// as To has them
    pub people: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MailSignature {
    pub text: String,
    /// others written on two devices at once, the latest first
    pub copies: Vec<SignatureCopy>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SignatureCopy {
    pub at: u64,
    pub text: String,
}

/// Another message of the conversation an open one is in
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MailTurn {
    pub entry: MailEntry,
    /// its first words
    pub start: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MailList {
    /// Persistent warning while mail admission or home diversity is incomplete.
    pub protection_warning: Option<String>,
    pub entries: Vec<MailEntry>,
    pub unread: usize,
    /// the member's addresses: username, earlier names, aliases
    pub addresses: Vec<String>,
    /// every label in use, in the person's order
    pub labels: Vec<String>,
    /// the colours they have
    pub colours: BTreeMap<String, String>,
    /// the person's own folders, by name
    pub folders: Vec<MailFolder>,
    /// when the next one put off comes back: to be read again then
    pub wakes: Option<u64>,
    /// mail on the boxes that does not open here, a line each for who helps
    pub not_opened: Vec<String>,
    /// set when there is more to look at: ask again with it as `after`
    pub next: Option<String>,
}

/// What is done with mail as it comes in: with that which is all of what is
/// asked for here, everything named here
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase", default)]
pub struct MailRule {
    /// a member's name, an address, or "@example.org" for all of its addresses
    pub from: Option<String>,
    /// one of the person's own addresses
    pub to: Option<String>,
    /// said in the subject
    pub subject: Option<String>,
    /// said anywhere, as a search finds them
    pub words: Option<String>,
    /// has a file
    pub file: bool,
    pub folder: Option<String>,
    pub label: Option<String>,
    pub archive: bool,
    pub read: bool,
    /// never in Spam because of what it says
    pub not_spam: bool,
    pub trash: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RuleKept {
    pub id: String,
    #[serde(flatten)]
    pub rule: MailRule,
}

/// The mail here that a rule takes: how much, the newest of it, and how much
/// more may be, whose text is not on this device
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RuleLook {
    pub count: usize,
    pub unsure: usize,
    pub entries: Vec<MailEntry>,
}

/// One of the person's folders: its whole name, "Work/Clients" for Clients in
/// Work, and how many messages in it are not read
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MailFolder {
    pub name: String,
    pub unread: usize,
}

/// Messages to put in one place: "" the inbox, " archived" the Archive, or a
/// folder's whole name
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MailMove {
    pub ids: Vec<String>,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MailMessage {
    pub entry: MailEntry,
    /// the others of its conversation, oldest first
    pub conversation: Vec<MailTurn>,
    pub text: String,
    /// the sandboxed frame's document (crate::message::show), or none
    pub html: Option<String>,
    pub links: Vec<String>,
    /// which of `links` a mailing is left by (message::Shown)
    pub unsubscribe: Option<usize>,
    /// a text message split at `links` (message::text_parts): the page draws
    /// these and finds no link itself
    pub parts: Vec<crate::message::TextPart>,
    /// the sender's own emoji in the text, as data URIs: what `parts` name
    pub emoji: Vec<String>,
    pub attachments: Vec<crate::message::Part>,
    /// what the addresses of the attachments' bytes begin with, for this
    /// sitting (app/tauri/src/opened.rs)
    pub token: String,
    /// remote images and other content, left out
    pub blocked: usize,
    /// how many of those a press can have shown (`Mail::Pictures`); none in Spam
    pub pictures: usize,
    pub note: Option<String>,
    /// the tooltip on the greyed-out Reply of outside mail
    pub no_reply: Option<String>,
    /// whom it went to, of member mail: names as its sender typed them. In
    /// `bcc` stands the reader alone, and all of them in the sender's copy
    pub people: People,
    /// whom Reply goes to, and Reply all where that is more than one
    pub answer: People,
    pub answer_all: Option<People>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct People {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
}

/// What an admin does for the fleet (docs/design/accounts.md, Who joins).
/// The window gets the members as the checked users log lists them
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Admin {
    Members,
    /// the open invites and the addresses they went to (the users service
    /// keeps the addresses, and shows them to admins only)
    Invites,
    /// an invite signed by this admin; the users service mails its code
    Invite { email: String },
    /// an open invite taken back: its code stops working
    CancelInvite { key: String },
    /// proposed by an admin; the fleet's owner's proposal is approved at once
    MakeAdmin { key: String },
    /// an admin made a member again; never the owner
    MakeMember { key: String },
    /// Ban uploads/jobs, revoke fleet participation, retain thirty-day export.
    Remove { key: String },
    ExtendExport { key: String, deadline: u64 },
    /// a declared (test) account removed at once: its name stays held, it
    /// acts no more (accounts.md, Declared accounts)
    RemoveDeclared { key: String },
}

/// An open invite, for admins
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenInvite {
    /// the invite's key, hex: what `CancelInvite` names it by
    pub key: String,
    pub email: Option<String>,
    /// when it was sent, seconds since 1970
    pub sent: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    /// the account's key, hex: what `MakeAdmin` names it by
    pub key: String,
    pub name: String,
    pub admin: bool,
    pub owner: bool,
    /// proposed as an admin, waiting for the owner
    pub proposed: bool,
    pub me: bool,
    pub export_deadline: Option<u64>,
    pub purged: bool,
    /// declared in the fleet's config (accounts.md, Declared accounts): "test"
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Alias {
    pub name: String,
    pub on: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    // the list a locked app answers: commands there are, and short. Making it
    // longer is a decision (docs/design/testing/device-core.md)
    #[test]
    fn what_a_locked_window_may_call_is_listed() {
        assert_eq!(WHILE_LOCKED, ["status", "lock", "unlock", "sign_in", "scan_code", "opened_code", "leave"]);
        assert!(WHILE_LOCKED.iter().all(|c| COMMANDS.contains(c)));
    }

    #[test]
    fn a_scanned_code_is_only_a_code() {
        assert_eq!(scanned_code(" k7d2p-4X9M2-C8QRT \n").as_deref(), Some("K7D2P-4X9M2-C8QRT"));
        for bad in ["", "   ", "https://example.com", "<script>", "a b", &"A".repeat(65), "ünï"] {
            assert_eq!(scanned_code(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_notice_names_a_message_and_what_to_do() {
        let id = "0f".repeat(16);
        let say = |id: &str, act: &str| noted(&serde_json::json!({ "id": id, "act": act }));
        assert_eq!(say(&id, "reply"), Some(Noted { id: id.clone(), act: "reply".into() }));
        for (id, act) in [(id.as_str(), "send"), ("x", "open"), (&"0F".repeat(16), "open"), ("", "archive")] {
            assert_eq!(say(id, act), None, "{id} {act}");
        }
        assert_eq!(noted(&serde_json::json!({ "ok": true })), None);
    }

    #[test]
    fn what_another_app_shares_is_words_and_no_more() {
        let of = |v: serde_json::Value| shared(&v, 0);
        assert_eq!(of(serde_json::json!({ "ok": true })), None);
        let link = |l: &str| of(serde_json::json!({ "link": l }));
        let s = link("mailto:bob%40example.org,ann?subject=Caf%C3%A9%0D%0ABcc:x&body=At%20ten%0D%0Aor+so&CC=cy&to=dan&attach=/etc/passwd").unwrap();
        assert_eq!((s.to.as_str(), s.cc.as_str(), s.bcc.as_str()), ("bob@example.org,ann, dan", "cy", ""));
        assert_eq!((s.subject.as_str(), s.text.as_str()), ("CaféBcc:x", "At ten\nor+so"));
        assert_eq!(link("MAILTO:bob").unwrap().to, "bob");
        assert_eq!(link("mailto:100%&x%2").unwrap().to, "100%&x%2");
        assert_eq!((link("https://example.org?body=x"), link("mailto:")), (None, None));
        let s = of(serde_json::json!({ "subject": "a\nb", "text": "x".repeat(200_000), "refused": 2 })).unwrap();
        assert_eq!((s.subject.as_str(), s.text.len(), s.refused), ("ab", 100_000, 2));
        assert_eq!(shared(&serde_json::json!({}), 3).unwrap().files, 3);
    }

    #[test]
    fn permissions_are_named_as_tauri_names_them() {
        assert_eq!(permission("list_things"), "allow-list-things");
        // each once; their number is no promise, every new app adds one
        assert!(COMMANDS.iter().enumerate().all(|(i, c)| !COMMANDS[..i].contains(c)));
        assert!(COMMANDS.contains(&"monty"));
        assert!(COMMANDS.contains(&"opened_code"));
        assert!(COMMANDS.contains(&"dictation"));
        assert!(COMMANDS.contains(&"ai"));
        assert!(COMMANDS.contains(&"guests"));
        assert!(COMMANDS.contains(&"crash"));
        assert!(COMMANDS.contains(&"passwords"));
        assert!(COMMANDS.contains(&"backups"));
        assert!(COMMANDS.contains(&"projects"));
        assert!(COMMANDS.contains(&"computers"));
        assert!(COMMANDS.contains(&"movies"));
        assert!(COMMANDS.contains(&"music"));
        assert!(COMMANDS.contains(&"pages"));
        assert!(COMMANDS.contains(&"pdf"));
        assert!(COMMANDS.contains(&"apps"));
        assert!(COMMANDS.contains(&"games"));
        assert!(COMMANDS.contains(&"control"));
        assert!(COMMANDS.contains(&"org"));
        assert!(COMMANDS.contains(&"agent"));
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
        let a: SignIn = serde_json::from_str(r#"{"way":"hold","invite":"AB-CD","name":"ann"}"#).unwrap();
        assert_eq!(a, SignIn::Hold { invite: "AB-CD".into(), name: "ann".into() });
        let k: SignIn =
            serde_json::from_str(r#"{"way":"securityKey","name":"ann","pin":null,"keyPin":"1234"}"#).unwrap();
        assert!(matches!(k, SignIn::SecurityKey { key_pin: Some(p), .. } if p.as_str() == "1234"));
        assert!(serde_json::from_str::<SignIn>(r#"{"way":"password"}"#).is_err());
        assert!(serde_json::from_str::<SignIn>(r#"{"way":"approve","code":"x"}"#).is_err());
        let m: Manage = serde_json::from_str(r#"{"do":"revoke","key":"ab","pin":"1"}"#).unwrap();
        assert!(matches!(m, Manage::Revoke { .. }));
        let l: Mail = serde_json::from_str(r#"{"do":"list","filter":{"membersOnly":true,"text":"x"}}"#).unwrap();
        assert!(matches!(l, Mail::List { filter } if filter.members_only && filter.text.as_deref() == Some("x")));
        assert!(serde_json::from_str::<Mail>(r#"{"do":"delete","id":"x"}"#).is_err());
        let s: Mail = serde_json::from_str(r#"{"do":"save","id":"x","index":2}"#).unwrap();
        assert_eq!(s, Mail::Save { id: "x".into(), index: 2 });
        // the window names no file: attaching takes nothing but the request
        assert_eq!(serde_json::from_str::<Mail>(r#"{"do":"attach"}"#).unwrap(), Mail::Attach { files: vec![], photos: false, camera: false, size: PhotoSize::Full });
        let o: Mail = serde_json::from_str(r#"{"do":"openLink","id":"x","index":0}"#).unwrap();
        assert_eq!(o, Mail::OpenLink { id: "x".into(), index: 0 });
        let i: Admin = serde_json::from_str(r#"{"do":"invite","email":"a@b.c"}"#).unwrap();
        assert_eq!(i, Admin::Invite { email: "a@b.c".into() });
        assert_eq!(serde_json::from_str::<Admin>(r#"{"do":"remove","key":"ab"}"#).unwrap(), Admin::Remove { key: "ab".into() });
        assert_eq!(serde_json::from_str::<Admin>(r#"{"do":"cancelInvite","key":"ab"}"#).unwrap(), Admin::CancelInvite { key: "ab".into() });
        assert_eq!(serde_json::from_str::<Admin>(r#"{"do":"makeMember","key":"ab"}"#).unwrap(), Admin::MakeMember { key: "ab".into() });
        assert!(serde_json::from_str::<Admin>(r#"{"do":"approve","key":"ab"}"#).is_err());
        assert!(serde_json::from_str::<SignIn>(r#"{"way":"confirmRecovery","groups":[]}"#).is_err());
    }
}
