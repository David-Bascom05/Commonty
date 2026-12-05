//! The commands put where a terminal finds them (docs/design/agent.md, Where
//! the commands go): copies of the app's own, in this user's own folder, and
//! that folder on the user's PATH. Only what the app put there is ever
//! replaced or taken away
use std::io;
use std::path::{Path, PathBuf};

/// Each command: the app's own file, and its name on PATH
pub const COMMANDS: [(&str, &str); 3] =
    [("commonty-cli", "commonty"), ("git-remote-commonty", "git-remote-commonty"), ("git-lfs-commonty", "git-lfs-commonty")];

/// Every command embeds this, so a file is known as the app's own
pub const MARK: &str = "commonty-agent-command:7f1c2e9a4b";

#[cfg(unix)]
const LINE_MARK: &str = "# commonty-path";

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// This user's home folder
pub fn home() -> io::Result<PathBuf> {
    let h = if cfg!(windows) { std::env::var_os("USERPROFILE") } else { std::env::var_os("HOME") };
    h.map(PathBuf::from).filter(|p| p.is_absolute()).ok_or_else(|| io::Error::other("no home folder"))
}

/// Linux and Mac: `~/.local/bin`; Windows: `%LOCALAPPDATA%\Commonty\bin`
pub fn bin_dir() -> io::Result<PathBuf> {
    if cfg!(windows) {
        let l = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or_else(|| io::Error::other("no LOCALAPPDATA"))?;
        Ok(l.join("Commonty").join("bin"))
    } else {
        Ok(home()?.join(".local").join("bin"))
    }
}

/// Where the app keeps its own copies: beside its executable, or in
/// `../libexec/commonty` (the Nix build)
pub fn source_dir() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let dir = me.parent()?;
    [dir.to_path_buf(), dir.join("../libexec/commonty")]
        .into_iter()
        .find(|d| COMMANDS.iter().all(|(f, _)| d.join(exe(f)).is_file()))
}

fn ours(file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|b| b.windows(MARK.len()).any(|w| w == MARK.as_bytes()))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// files put in place now (new, or changed since)
    pub put: Vec<String>,
    /// names taken by a file the app did not put there, left alone
    pub left: Vec<String>,
    /// start files given the PATH line
    pub path_lines: Vec<String>,
}

/// The commands from `from` into `to`, each written whole then renamed into
/// place; one already the same is not touched. `to` goes on PATH
pub fn install(from: &Path, to: &Path, home: &Path) -> io::Result<Installed> {
    std::fs::create_dir_all(to)?;
    let mut done = Installed::default();
    for (file, name) in COMMANDS {
        let src = from.join(exe(file));
        let dst = to.join(exe(name));
        let bytes = std::fs::read(&src)?;
        if !bytes.windows(MARK.len()).any(|w| w == MARK.as_bytes()) {
            return Err(io::Error::other(format!("{} is not one of the app's commands", src.display())));
        }
        if dst.exists() {
            if !ours(&dst) {
                done.left.push(name.to_string());
                continue;
            }
            if std::fs::read(&dst).is_ok_and(|b| b == bytes) {
                continue;
            }
        }
        let tmp = to.join(format!(".{name}.commonty-new"));
        std::fs::write(&tmp, &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        }
        if let Err(e) = std::fs::rename(&tmp, &dst) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        done.put.push(name.to_string());
    }
    done.path_lines = on_path(to, home)?;
    Ok(done)
}

/// The commands the app put in `to` taken away, and the PATH lines with them
pub fn uninstall(to: &Path, home: &Path) -> io::Result<()> {
    for (_, name) in COMMANDS {
        let dst = to.join(exe(name));
        if dst.exists() && ours(&dst) {
            std::fs::remove_file(&dst)?;
        }
    }
    off_path(to, home)
}

fn in_path(dir: &Path) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d == dir))
}

#[cfg(unix)]
fn start_files(h: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for f in [".bashrc", ".zshrc", ".bash_profile", ".zprofile"] {
        if h.join(f).is_file() {
            out.push(h.join(f));
        }
    }
    // a Mac's terminals start zsh as a login shell; elsewhere bash
    let fallback = if cfg!(target_os = "macos") { ".zprofile" } else { ".bashrc" };
    if !out.iter().any(|p| p.ends_with(fallback)) && (cfg!(target_os = "macos") || out.is_empty()) {
        out.push(h.join(fallback));
    }
    out
}

#[cfg(unix)]
fn line(to: &Path, h: &Path) -> String {
    let shown = match to.strip_prefix(h).ok() {
        Some(rel) => format!("$HOME/{}", rel.display()),
        None => to.display().to_string(),
    };
    format!("export PATH=\"{shown}:$PATH\"  {LINE_MARK}\n")
}

// a start file's lines as bytes: never read as text, so no byte of it is
// lost however it is encoded
#[cfg(unix)]
fn marked(line: &[u8]) -> bool {
    let l = line.strip_suffix(b"\r").unwrap_or(line);
    l.ends_with(LINE_MARK.as_bytes())
}

// Written whole beside it, made with its mode from the start, then
// renamed over it; nothing left behind on failure. A start file that is a
// link (a dotfile manager's) is not rewritten: the line is left to the
// person, and said
#[cfg(unix)]
fn replace(f: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if std::fs::symlink_metadata(f).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(io::Error::other(format!("{} is a link, left as it is", f.display())));
    }
    let mode = std::fs::metadata(f).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o600) | 0o600;
    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = f.with_file_name(format!(".{name}.commonty-new"));
    let _ = std::fs::remove_file(&tmp);
    let r = (|| {
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        std::fs::rename(&tmp, f)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// A marked line in the shells' start files, where `to` is not on PATH yet.
/// A file that cannot be read is left alone
#[cfg(unix)]
fn on_path(to: &Path, h: &Path) -> io::Result<Vec<String>> {
    if in_path(to) {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for f in start_files(h) {
        let mut bytes = match std::fs::read(&f) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(_) => continue,
        };
        if bytes.split(|b| *b == b'\n').any(marked) {
            continue;
        }
        if !bytes.is_empty() && !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        bytes.extend_from_slice(line(to, h).as_bytes());
        match replace(&f, &bytes) {
            Ok(()) => out.push(f.display().to_string()),
            Err(e) => eprintln!("developer settings: {e}"),
        }
    }
    Ok(out)
}

#[cfg(unix)]
fn off_path(_to: &Path, h: &Path) -> io::Result<()> {
    for f in [".bashrc", ".zshrc", ".bash_profile", ".zprofile"] {
        let f = h.join(f);
        let Ok(bytes) = std::fs::read(&f) else { continue };
        if !bytes.split(|b| *b == b'\n').any(marked) {
            continue;
        }
        let mut kept = Vec::with_capacity(bytes.len());
        let mut parts = bytes.split(|b| *b == b'\n').peekable();
        while let Some(l) = parts.next() {
            if marked(l) {
                continue;
            }
            kept.extend_from_slice(l);
            if parts.peek().is_some() {
                kept.push(b'\n');
            }
        }
        if let Err(e) = replace(&f, &kept) {
            eprintln!("developer settings: {e}");
        }
    }
    Ok(())
}

#[cfg(windows)]
mod winpath {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_EXPAND_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ,
        RRF_RT_REG_SZ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

    fn w(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    /// The user's own PATH; empty only when there is none. Any other
    /// failure is an error, so the PATH is never written over from nothing
    pub fn get() -> io::Result<String> {
        const NOT_FOUND: u32 = 2;
        unsafe {
            let (key, name) = (w("Environment"), w("Path"));
            let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
            for _ in 0..4 {
                let mut len = 0u32;
                let r = RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), flags, None, None, Some(&mut len));
                if r.0 == NOT_FOUND {
                    return Ok(String::new());
                }
                if r.is_err() {
                    return Err(io::Error::from_raw_os_error(r.0 as i32));
                }
                let mut buf = vec![0u16; len as usize / 2 + 1];
                let mut got = (buf.len() * 2) as u32;
                let r = RegGetValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(key.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    flags,
                    None,
                    Some(buf.as_mut_ptr() as *mut _),
                    Some(&mut got),
                );
                // changed between the two reads: read it again
                if r.0 == 234 {
                    continue;
                }
                if r.is_err() {
                    return Err(io::Error::from_raw_os_error(r.0 as i32));
                }
                let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                return Ok(String::from_utf16_lossy(&buf[..n]));
            }
            Err(io::Error::other("the user's PATH kept changing"))
        }
    }

    pub fn set(v: &str) -> io::Result<()> {
        unsafe {
            let (key, name, val) = (w("Environment"), w("Path"), w(v));
            let r = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                REG_EXPAND_SZ.0,
                Some(val.as_ptr() as *const _),
                (val.len() * 2) as u32,
            );
            if r.is_err() {
                return Err(io::Error::from_raw_os_error(r.0 as i32));
            }
            let env = w("Environment");
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(env.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                2000,
                None,
            );
            Ok(())
        }
    }
}

/// Windows: the folder on the user's own PATH (`HKCU\Environment`)
#[cfg(windows)]
fn on_path(to: &Path, _h: &Path) -> io::Result<Vec<String>> {
    let cur = winpath::get()?;
    let dir = to.display().to_string();
    if cur.split(';').any(|p| p.eq_ignore_ascii_case(&dir)) {
        return Ok(Vec::new());
    }
    let next = if cur.is_empty() { dir } else { format!("{};{dir}", cur.trim_end_matches(';')) };
    winpath::set(&next)?;
    let _ = in_path;
    Ok(vec!["the user's PATH".into()])
}

#[cfg(windows)]
fn off_path(to: &Path, _h: &Path) -> io::Result<()> {
    let cur = winpath::get()?;
    let dir = to.display().to_string();
    if !cur.split(';').any(|p| p.eq_ignore_ascii_case(&dir)) {
        return Ok(());
    }
    let next: Vec<&str> = cur.split(';').filter(|p| !p.eq_ignore_ascii_case(&dir) && !p.is_empty()).collect();
    winpath::set(&next.join(";"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn copies_ours_leaves_others_and_the_path_line_comes_and_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to, h) = (tmp.path().join("app"), tmp.path().join("home/.local/bin"), tmp.path().join("home"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&h).unwrap();
        for (f, _) in COMMANDS {
            std::fs::write(from.join(f), format!("#!{f}\n{MARK}\n")).unwrap();
        }
        // a start file not in UTF-8 keeps every byte
        std::fs::write(h.join(".zshrc"), b"alias x=y # caf\xe9").unwrap();
        let first = install(&from, &to, &h).unwrap();
        assert_eq!(first.put, ["commonty", "git-remote-commonty", "git-lfs-commonty"]);
        assert!(first.path_lines.iter().any(|f| f.ends_with(".zshrc")));
        let zsh = std::fs::read(h.join(".zshrc")).unwrap();
        assert!(zsh.starts_with(b"alias x=y # caf\xe9\nexport PATH=\"$HOME/.local/bin:$PATH\"  # commonty-path\n"), "{zsh:?}");
        let again = install(&from, &to, &h).unwrap();
        assert!(again.put.is_empty() && again.path_lines.is_empty(), "nothing twice: {again:?}");
        // an update: only the changed one is put back
        std::fs::write(from.join("commonty-cli"), format!("#!new\n{MARK}\n")).unwrap();
        assert_eq!(install(&from, &to, &h).unwrap().put, ["commonty"]);
        // someone else's `commonty` is left alone
        std::fs::write(to.join("commonty"), "someone else's").unwrap();
        assert_eq!(install(&from, &to, &h).unwrap().left, ["commonty"]);
        // a start file that is a link is never rewritten
        std::os::unix::fs::symlink(h.join(".zshrc"), h.join(".bashrc")).unwrap();
        uninstall(&to, &h).unwrap();
        assert!(std::fs::symlink_metadata(h.join(".bashrc")).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(to.join("commonty")).unwrap(), "someone else's");
        assert!(!to.join("git-remote-commonty").exists());
        assert_eq!(std::fs::read(h.join(".zshrc")).unwrap(), b"alias x=y # caf\xe9\n");
        // not one of the app's
        std::fs::write(from.join("git-lfs-commonty"), "plain").unwrap();
        assert!(install(&from, &tmp.path().join("other"), &h).is_err());
    }
}
