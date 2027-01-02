//! Crash reports (docs/design/app.md, Crash reports): what one holds, the
//! scrubber that keeps anything the person wrote out of it, the shape the
//! app and the crash Worker both hold a report to, and the reports waiting
//! on this device
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// The report's format; the Worker takes this one only
pub const FORMAT: u64 = 1;
/// Reports waiting on a device; older ones are dropped
pub const MOST_WAITING: usize = 5;
pub const MOST_MESSAGE: usize = 500;
pub const MOST_FRAMES: usize = 64;
const MOST_OS: usize = 80;
const MOST_AT: usize = 200;
const MOST_FRAME: usize = 200;
/// The longest number a message keeps: an index or a length, never a
/// phone number or an amount
const MOST_DIGITS: usize = 6;
pub const PLATFORMS: &[&str] = &["linux", "windows", "macos", "android", "ios"];
pub const ARCHES: &[&str] = &["x86_64", "aarch64", "x86", "arm"];
pub const KINDS: &[&str] = &["panic", "crash", "java"];
/// The one file a native crash writes, renamed to wait at the next start
pub const NATIVE: &str = "native.json";
const GONE: &str = "…";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub v: u64,
    pub app: String,
    pub commit: String,
    pub platform: String,
    pub arch: String,
    pub os: String,
    pub kind: String,
    pub message: String,
    pub at: String,
    pub frames: Vec<String>,
}

/// Words Rust and its common libraries put in panic messages and errors'
/// Debug: the only words a message with values keeps
const WORDS: &[&str] = &[
    "a", "add", "already", "an", "and", "assertion", "at", "attempt", "be", "been", "blocking", "borrowed",
    "boundary", "bounds", "but", "by", "byte", "bytes", "calculate", "called", "cannot", "capacity", "char",
    "code", "column", "context", "divide", "end", "ends", "entered", "error", "error_len", "explicit", "failed",
    "false", "from", "has", "implemented", "in", "index", "inside", "internal", "is", "it", "kind", "left",
    "len", "length", "line", "lock", "message", "multiply", "must", "mutably", "negate", "no", "not", "null",
    "of", "on", "or", "out", "overflow", "panic", "panicked", "poisoned", "range", "reactor", "remainder",
    "right", "running", "runtime", "shift", "slice", "start", "starts", "subtract", "the", "thread", "to",
    "true", "unreachable", "unwrap", "valid_up_to", "value", "while", "with", "within", "yet", "zero",
    "Cancelled", "Custom", "Disconnected", "Elapsed", "Empty", "Eof", "Err", "Error", "FromUtf8Error",
    "InvalidDigit", "Io", "JoinError", "Json", "NegOverflow", "None", "Ok", "Option", "Os", "Panic",
    "ParseFloatError", "ParseIntError", "PoisonError", "PosOverflow", "RecvError", "Result", "SendError",
    "Simple", "SimpleMessage", "Some", "Syntax", "Timeout", "TryFromIntError", "Utf8Error", "Zero",
    // std::io::ErrorKind
    "AddrInUse", "AddrNotAvailable", "AlreadyExists", "ArgumentListTooLong", "BrokenPipe", "ConnectionAborted",
    "ConnectionRefused", "ConnectionReset", "CrossesDevices", "Deadlock", "DirectoryNotEmpty",
    "ExecutableFileBusy", "FileTooLarge", "HostUnreachable", "InProgress", "Interrupted", "InvalidData",
    "InvalidFilename", "InvalidInput", "IsADirectory", "NetworkDown", "NetworkUnreachable", "NotADirectory",
    "NotConnected", "NotFound", "NotSeekable", "Other", "OutOfMemory", "PermissionDenied", "QuotaExceeded",
    "ReadOnlyFilesystem", "ResourceBusy", "StaleNetworkFileHandle", "StorageFull", "TimedOut", "TooManyLinks",
    "Uncategorized", "UnexpectedEof", "Unsupported", "WouldBlock", "WriteZero",
];

/// What std puts between backticks; anything else there is a value
const TICKED: &[&str] = &[
    "Result::unwrap()", "Option::unwrap()", "Result::expect()", "Option::expect()", "Result::unwrap_err()",
    "Result::expect_err()", "Err", "Ok", "None", "Some", "left == right", "left != right", "left matches right",
];

/// A panic's message, scrubbed. `fixed`: the text was written into the code
/// with no values (Rust hands those over as a `&'static str`); it keeps its
/// words, and only what looks like a path, address, link or key goes. A
/// message with values keeps Rust's own words (WORDS), short numbers and
/// punctuation, and each run of anything else becomes "…"
pub fn scrub(message: &str, fixed: bool) -> String {
    let mut out = String::new();
    let mut rest = message;
    while let Some(c) = rest.chars().next() {
        if c == '"' || c == '`' || c == '\'' && !fixed {
            // a quoted run, to its closing mark (escapes skipped) or the end
            let mut end = rest.len();
            let mut escaped = false;
            for (i, d) in rest.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if d == '\\' {
                    escaped = true;
                } else if d == c {
                    end = i + d.len_utf8();
                    break;
                }
            }
            let inner = rest[c.len_utf8()..end].strip_suffix(c).unwrap_or(&rest[c.len_utf8()..end]);
            if c == '`' && TICKED.contains(&inner) {
                out.push('`');
                out.push_str(inner);
                out.push('`');
            } else {
                gone(&mut out);
            }
            rest = &rest[end..];
        } else if c.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            rest = &rest[c.len_utf8()..];
        } else {
            let end = rest.find(|d: char| d.is_whitespace() || d == '"' || d == '`').unwrap_or(rest.len());
            chunk(&mut out, &rest[..end], fixed);
            rest = &rest[end..];
        }
    }
    let mut out = out.trim().to_string();
    if out.chars().count() > MOST_MESSAGE {
        out = out.chars().take(MOST_MESSAGE - 1).collect::<String>() + GONE;
    }
    out
}

// one run of text without spaces: punctuation around it kept, the word in
// it kept or gone
fn chunk(out: &mut String, text: &str, fixed: bool) {
    const AROUND: &[char] = &['(', ')', '[', ']', '{', '}', ',', ';', ':', '.', '!', '?', '='];
    let core = text.trim_matches(AROUND);
    let lead = &text[..text.find(core).filter(|_| !core.is_empty()).unwrap_or(text.len())];
    let tail = &text[lead.len() + core.len()..];
    out.push_str(lead);
    if !core.is_empty() {
        if keep(core, fixed) && (fixed || !is_number(core) || after_word(out)) {
            out.push_str(core);
        } else {
            gone(out);
        }
    }
    out.push_str(tail);
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b == b'.') && word.bytes().any(|b| b.is_ascii_digit())
}

// a number with values is kept only straight after one of Rust's words
// ("the len is 3", "code: 2"), so never a run of numbers (a phone's)
fn after_word(out: &str) -> bool {
    out.trim_end().chars().last().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || ":([{=".contains(c))
}

fn keep(word: &str, fixed: bool) -> bool {
    let digits = word.bytes().filter(u8::is_ascii_digit).count();
    if is_number(word) {
        return digits <= MOST_DIGITS;
    }
    if fixed {
        // written in the code: only what looks like a path, an address, a
        // link or a key could be something else
        let hexish = word.len() >= 16 && word.bytes().all(|b| b.is_ascii_hexdigit());
        return !(word.contains(['/', '\\', '@', '~', '%']) || word.contains("://") || hexish || digits > MOST_DIGITS)
            && word.chars().all(|c| c.is_alphanumeric() || "_-'+*&<>#".contains(c));
    }
    // Rust's own path of names: Option::unwrap, io::Error
    word.split("::").all(|w| WORDS.contains(&w) || ["io", "std", "core", "fmt", "num"].contains(&w))
}

// "…", once for a run of anything gone
fn gone(out: &mut String) {
    let t = out.trim_end();
    if t.ends_with(GONE) {
        out.truncate(t.len());
    } else {
        out.push_str(GONE);
    }
}

/// Where in the source a panic was raised, as the compiler wrote it: inside
/// our repository it is kept as it is; elsewhere (a library, std, a build
/// folder) only from the crate's own folder on (`tokio-1.48.0/src/…`), so
/// no folder of whoever built it
pub fn source_path(file: &str) -> String {
    let file = file.replace('\\', "/");
    let absolute = file.starts_with('/') || file.as_bytes().get(1) == Some(&b':');
    let kept = if !absolute && !file.split('/').any(|p| p == ".." || p.is_empty()) {
        file
    } else if let Some(at) = file.find("/library/").filter(|_| file.contains("/rustc/")) {
        // std's own: core/src/option.rs
        file[at + 9..].to_string()
    } else {
        match file.rfind("/src/") {
            Some(at) => {
                // a library's folder is its name and version; any other
                // folder could be the builder's
                let name = file[..at].rsplit('/').next().unwrap_or_default();
                let versioned = name.rsplit_once('-').is_some_and(|(_, v)| v.split('.').count() >= 3 && v.starts_with(|c: char| c.is_ascii_digit()));
                if versioned { format!("{name}/src/{}", &file[at + 5..]) } else { format!("src/{}", &file[at + 5..]) }
            }
            None => file.rsplit('/').next().unwrap_or_default().to_string(),
        }
    };
    if kept.len() <= MOST_AT && !kept.is_empty() && kept.bytes().all(path_byte) {
        kept
    } else {
        GONE.to_string()
    }
}

fn path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_./+-".contains(&b)
}

/// The system's name and version, cut to what the Worker takes
pub fn os_name(text: &str) -> String {
    let t: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || " ._()+-".contains(c) { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    t.chars().take(MOST_OS).collect()
}

/// A Linux kernel's version, its numbers only: a custom kernel's name
/// could say anything
pub fn kernel_version(release: &str) -> String {
    let mut parts = Vec::new();
    for p in release.trim().split('.').take(3) {
        let n: String = p.chars().take_while(char::is_ascii_digit).collect();
        if n.is_empty() {
            break;
        }
        let whole = n.len() == p.len();
        parts.push(n);
        if !whole {
            break;
        }
    }
    parts.join(".")
}

/// A frame from Java: one of our own classes' methods and its line,
/// nothing else
pub fn java_frame(class: &str, method: &str, line: i64) -> Option<String> {
    let ok = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_$.<>".contains(&b));
    (class.starts_with("org.commonty.") && ok(class) && ok(method))
        .then(|| format!("{class}.{method}:{}", line.clamp(0, 999_999)))
}

/// A report holds only what the design says, in the shape the Worker takes
/// (workers/crash/worker.js `check` holds the same rules)
pub fn check(r: &Report) -> Result<(), String> {
    let digits = |s: &str, most: usize| !s.is_empty() && s.len() <= most && s.bytes().all(|b| b.is_ascii_digit());
    if r.v != FORMAT {
        return Err("not this report format".into());
    }
    let version: Vec<&str> = r.app.split('.').collect();
    if version.len() != 3 || !version.iter().all(|p| digits(p, 4)) {
        return Err("app is a version".into());
    }
    let hex = (7..=40).contains(&r.commit.len()) && r.commit.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !(hex || r.commit == "unknown") {
        return Err("commit is a commit".into());
    }
    if !PLATFORMS.contains(&r.platform.as_str()) || !ARCHES.contains(&r.arch.as_str()) || !KINDS.contains(&r.kind.as_str()) {
        return Err("no such platform, architecture or kind".into());
    }
    if r.os.is_empty() || os_name(&r.os) != r.os {
        return Err("os is a system's name".into());
    }
    if r.message.chars().count() > MOST_MESSAGE || !message_ok(&r.message) {
        return Err("the message holds more than a crash's".into());
    }
    if !r.at.is_empty() {
        let (file, place) = r.at.split_once(':').ok_or("at is a source place")?;
        let place_ok = place.split(':').count() <= 2 && place.split(':').all(|n| digits(n, 6));
        let relative = !file.starts_with('/') && !file.split('/').any(|p| p.is_empty() || p == "..");
        if file.len() > MOST_AT || file.is_empty() || !file.bytes().all(path_byte) || !place_ok || !relative {
            return Err("at is a source place".into());
        }
    }
    if r.frames.len() > MOST_FRAMES || !r.frames.iter().all(|f| frame_ok(f)) {
        return Err("frames are offsets or our own methods".into());
    }
    Ok(())
}

/// What a scrubbed message can hold: never a path, an address or a link
pub fn message_ok(m: &str) -> bool {
    !m.contains(['/', '\\', '@', '"']) && !m.contains("://") && !m.chars().any(char::is_control)
}

fn frame_ok(f: &str) -> bool {
    if let Some(hex) = f.strip_prefix("+0x") {
        return (1..=12).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    }
    let Some((name, line)) = f.rsplit_once(':') else { return false };
    name.starts_with("org.commonty.")
        && name.len() <= MOST_FRAME
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_$.<>".contains(&b))
        && !line.is_empty()
        && line.len() <= 6
        && line.bytes().all(|b| b.is_ascii_digit())
}

/// The report as the person sees it before it goes: exactly what is sent
pub fn shown(r: &Report) -> String {
    serde_json::to_string_pretty(r).unwrap_or_default()
}

/// The reports waiting on this device, one file each, named by when it
/// was written (nanoseconds), oldest first
pub struct Waiting {
    dir: PathBuf,
}

impl Waiting {
    pub fn new(dir: &Path) -> Waiting {
        Waiting { dir: dir.to_path_buf() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Kept to wait; the oldest beyond MOST_WAITING dropped
    pub fn keep(&self, r: &Report, at: u128) -> Result<String, String> {
        check(r)?;
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let mut name = format!("{at:039}.json");
        // two in the same nanosecond: the next name free
        let mut n = at;
        while self.dir.join(&name).exists() {
            n += 1;
            name = format!("{n:039}.json");
        }
        let tmp = self.dir.join(format!("{name}.part"));
        fs::write(&tmp, serde_json::to_vec(r).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        fs::rename(&tmp, self.dir.join(&name)).map_err(|e| e.to_string())?;
        let names = self.names();
        for old in names.iter().take(names.len().saturating_sub(MOST_WAITING)) {
            let _ = fs::remove_file(self.dir.join(old));
        }
        Ok(name)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.strip_suffix(".json").is_some_and(|s| s.len() == 39 && s.bytes().all(|b| b.is_ascii_digit())))
            .collect();
        names.sort();
        names
    }

    /// Every report waiting, oldest first; one that is damaged or holds
    /// more than a report may is thrown away unread
    pub fn list(&self) -> Vec<(String, Report)> {
        let mut out = Vec::new();
        for name in self.names() {
            let path = self.dir.join(&name);
            match fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Report>(&b).ok()).filter(|r| check(r).is_ok()) {
                Some(r) => out.push((name, r)),
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        out
    }

    pub fn count(&self) -> usize {
        self.names().len()
    }

    pub fn remove(&self, name: &str) {
        if self.names().iter().any(|n| n == name) {
            let _ = fs::remove_file(self.dir.join(name));
        }
    }

    /// Everything waiting, and a native crash's file not taken in yet
    pub fn drop_all(&self) {
        for name in self.names() {
            let _ = fs::remove_file(self.dir.join(name));
        }
        let _ = fs::remove_file(self.dir.join(NATIVE));
    }

    /// A native crash's file, written by the signal handler, taken in to
    /// wait like the others (or dropped if it is not a report)
    pub fn adopt_native(&self, at: u128) {
        let path = self.dir.join(NATIVE);
        let Ok(bytes) = fs::read(&path) else { return };
        let _ = fs::remove_file(&path);
        if let Ok(r) = serde_json::from_slice::<Report>(&bytes) {
            let _ = self.keep(&r, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report {
            v: FORMAT,
            app: "0.13.0".into(),
            commit: "b2c5825ac".into(),
            platform: "linux".into(),
            arch: "x86_64".into(),
            os: "Ubuntu 24.04.3 LTS 6.8.0".into(),
            kind: "panic".into(),
            message: "index out of bounds: the len is 3 but the index is 5".into(),
            at: "app/tauri/src/device.rs:120:9".into(),
            frames: vec!["+0x1a2b3c".into(), "+0x44".into()],
        }
    }

    // what a person's things look like inside messages, each of which must
    // never reach a report
    const THEIRS: &[&str] = &[
        "holiday-in-Lisbon.jpg",
        "Tax return 2025.pdf",
        "ann.smith@example.org",
        "/home/ann/Documents/letters/to-bob.txt",
        "C:\\Users\\Ann\\Pictures\\me.png",
        "~/Music/mixtape.mp3",
        "The Grand Budapest Hotel",
        "Eternal Sunshine of the Spotless Mind",
        "https://example.org/private?token=abc",
        "4f3c2a1b9e8d7c6b5a4f3c2a1b9e8d7c6b5a4f3c",
        "+1 617 555 0199",
    ];

    // the words that make a thing someone's own, each checked on its own
    fn distinctive(s: &str) -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 2 && !WORDS.contains(w) && !["the", "of", "Mind"].contains(w))
            .map(str::to_string)
            .collect()
    }

    fn holds_none(out: &str, thing: &str) {
        assert!(!out.contains(thing), "{thing:?} in {out:?}");
        for w in distinctive(thing) {
            assert!(!out.contains(&w), "{w:?} of {thing:?} in {out:?}");
        }
        assert!(message_ok(out), "{out:?}");
    }

    #[test]
    fn values_never_reach_a_report() {
        for thing in THEIRS {
            let messages = [
                format!("could not open {thing}"),
                format!("could not open {thing:?}"),
                format!("called `Result::unwrap()` on an `Err` value: Os {{ code: 2, kind: NotFound, message: {thing:?} }}"),
                format!("no film {thing} in the library"),
                format!("byte index 4 is not a char boundary; it is inside 'é' (bytes 3..5) of `{thing}`"),
                format!("{thing}: Custom {{ kind: Other, error: \"{thing}\" }}"),
                format!("assertion `left == right` failed\n  left: {thing:?}\n right: \"x\""),
            ];
            for m in &messages {
                holds_none(&scrub(m, false), thing);
            }
        }
    }

    #[test]
    fn rusts_own_words_stay() {
        assert_eq!(
            scrub("index out of bounds: the len is 3 but the index is 5", false),
            "index out of bounds: the len is 3 but the index is 5"
        );
        assert_eq!(
            scrub("called `Result::unwrap()` on an `Err` value: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }", false),
            "called `Result::unwrap()` on an `Err` value: Os { code: 2, kind: NotFound, message: … }"
        );
        assert_eq!(scrub("called `Option::unwrap()` on a `None` value", false), "called `Option::unwrap()` on a `None` value");
        assert_eq!(scrub("attempt to subtract with overflow", false), "attempt to subtract with overflow");
        // a run of what goes is one "…"
        assert_eq!(scrub("could not play The Grand Budapest Hotel tonight", false), "… not …");
        // a number only after Rust's own words: never a run of them
        assert_eq!(scrub("call +1 617 555 0199 now", false), "…");
        assert_eq!(scrub("the len is 617 555 0199", false), "the len is 617 …");
    }

    #[test]
    fn fixed_text_stays_but_not_what_looks_like_theirs() {
        assert_eq!(scrub("the catalog is gone", true), "the catalog is gone");
        assert_eq!(scrub("could not read /home/ann/x.txt", true), "could not read …");
        assert_eq!(scrub("write to ann@example.org failed", true), "write to … failed");
        holds_none(&scrub("C:\\Users\\Ann\\notes.txt was \"Ann's\"", true), "C:\\Users\\Ann\\notes.txt");
    }

    #[test]
    fn long_numbers_go() {
        assert_eq!(scrub("len is 123456 but 6175550199", false), "len is 123456 but …");
    }

    #[test]
    fn long_messages_are_cut() {
        let m = scrub(&"the ".repeat(400), false);
        assert!(m.chars().count() <= MOST_MESSAGE);
    }

    #[test]
    fn source_places_keep_no_folder_of_the_builder() {
        assert_eq!(source_path("app/tauri/src/device.rs"), "app/tauri/src/device.rs");
        assert_eq!(
            source_path("/home/ann/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tokio-1.48.0/src/runtime/park.rs"),
            "tokio-1.48.0/src/runtime/park.rs"
        );
        assert_eq!(source_path("/rustc/20ddd0171/library/core/src/option.rs"), "core/src/option.rs");
        assert_eq!(source_path("C:\\Users\\Ann\\work\\Commonty\\app\\tauri\\src\\lib.rs"), "src/lib.rs");
        assert_eq!(source_path("/home/ann/src/x.rs"), "src/x.rs");
        assert_eq!(source_path("/home/ann/build.rs"), "build.rs");
        assert_eq!(source_path("../escape/x.rs"), "x.rs");
        assert_eq!(source_path("/home/ann/My Films.rs"), "…");
    }

    #[test]
    fn systems_and_kernels() {
        assert_eq!(os_name("Ubuntu 24.04.3 LTS\n"), "Ubuntu 24.04.3 LTS");
        assert_eq!(os_name("Fedora Linux 41 (Workstation Edition)"), "Fedora Linux 41 (Workstation Edition)");
        assert_eq!(kernel_version("6.8.0-48-generic"), "6.8.0");
        assert_eq!(kernel_version("6.12.4-ann-laptop"), "6.12.4");
        assert_eq!(kernel_version("6.1annsbox"), "6.1");
        assert_eq!(kernel_version("ann"), "");
    }

    #[test]
    fn java_frames_are_ours() {
        assert_eq!(java_frame("org.commonty.app.Phone", "save", 42).as_deref(), Some("org.commonty.app.Phone.save:42"));
        assert_eq!(java_frame("org.commonty.app.Phone$1", "<init>", 7).as_deref(), Some("org.commonty.app.Phone$1.<init>:7"));
        assert_eq!(java_frame("android.app.Activity", "onCreate", 1), None);
        assert_eq!(java_frame("org.commonty.app.X", "a b", 1), None);
    }

    #[test]
    fn the_shape_is_held() {
        assert_eq!(check(&report()), Ok(()));
        let bad = |f: fn(&mut Report)| {
            let mut r = report();
            f(&mut r);
            check(&r).is_err()
        };
        assert!(bad(|r| r.v = 2));
        assert!(bad(|r| r.app = "0.13".into()));
        assert!(bad(|r| r.commit = "main".into()));
        assert!(bad(|r| r.platform = "beos".into()));
        assert!(bad(|r| r.kind = "usage".into()));
        assert!(bad(|r| r.os = "Ubuntu\nann-laptop".into()));
        assert!(bad(|r| r.message = "open /home/ann/x".into()));
        assert!(bad(|r| r.message = "mail ann@example.org".into()));
        assert!(bad(|r| r.message = "x".repeat(MOST_MESSAGE + 1)));
        assert!(bad(|r| r.at = "/home/ann/x.rs:1".into()));
        assert!(bad(|r| r.at = "src/x.rs".into()));
        assert!(bad(|r| r.frames = vec!["main".into()]));
        assert!(bad(|r| r.frames = vec!["android.app.Activity.onCreate:1".into()]));
        assert!(bad(|r| r.frames = vec!["+0x1".into(); MOST_FRAMES + 1]));
        // nothing but these fields
        let mut v = serde_json::to_value(report()).unwrap();
        v["device"] = "ann-laptop".into();
        assert!(serde_json::from_value::<Report>(v).is_err());
    }

    // the same reports the crash Worker's test reads (workers/crash): both
    // take and refuse the same
    #[test]
    fn the_worker_holds_the_same_shape() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("crash_fixture.json")).unwrap();
        for r in fixture["good"].as_array().unwrap() {
            let r: Report = serde_json::from_value(r.clone()).unwrap();
            assert_eq!(check(&r), Ok(()), "{r:?}");
        }
        for b in fixture["bad"].as_array().unwrap() {
            let refused = serde_json::from_value::<Report>(b["report"].clone()).map(|r| check(&r).is_err()).unwrap_or(true);
            assert!(refused, "{}", b["why"]);
        }
    }

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("crash-{}-{:x}", std::process::id(), rand()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn rand() -> u64 {
        let mut b = [0u8; 8];
        getrandom::getrandom(&mut b).unwrap();
        u64::from_le_bytes(b)
    }

    #[test]
    fn at_most_five_wait_and_damage_is_dropped() {
        let d = dir();
        let w = Waiting::new(&d);
        for at in 0..8u128 {
            let mut r = report();
            r.message = format!("index {at}");
            w.keep(&r, 1000 + at).unwrap();
        }
        let list = w.list();
        assert_eq!(list.len(), MOST_WAITING);
        assert_eq!(list[0].1.message, "index 3", "the oldest go first");
        fs::write(d.join(format!("{:039}.json", 1)), b"{\"v\":1}").unwrap();
        assert_eq!(w.list().len(), MOST_WAITING, "a damaged report is not read");
        assert_eq!(w.count(), MOST_WAITING);
        let mut bad = report();
        bad.message = "/home/ann".into();
        assert!(w.keep(&bad, 5000).is_err(), "never kept outside the shape");
        w.drop_all();
        assert_eq!(w.count(), 0);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_native_crash_is_taken_in() {
        let d = dir();
        let w = Waiting::new(&d);
        let mut r = report();
        r.kind = "crash".into();
        r.message = "SIGSEGV".into();
        r.at = String::new();
        fs::write(d.join(NATIVE), serde_json::to_vec(&r).unwrap()).unwrap();
        w.adopt_native(7);
        assert!(!d.join(NATIVE).exists());
        assert_eq!(w.list().into_iter().map(|(_, r)| r).collect::<Vec<_>>(), vec![r]);
        fs::write(d.join(NATIVE), b"not a report").unwrap();
        w.adopt_native(8);
        assert_eq!(w.count(), 1, "what is not a report is dropped");
        let _ = fs::remove_dir_all(&d);
    }
}
