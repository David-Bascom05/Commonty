//! The desktop file that KDE's portal asks for before it gives a shortcut, where no package installed one (an AppImage;
//! docs/design/dictation.md, The global hotkey). It is put into the person's own folder when they press the button in Settings, taken
//! away by the button's opposite, and by nothing else; a file there that this did not write is left as it is.
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Hidden from the menu, as the packages' (app/tauri/known.desktop). `Exec` is the line that differs: a portal does not know an app
/// whose program is gone.
const FILE: &str = "# Made by Commonty when its Dictation shortcut was set up. Dictation settings takes it away again.
[Desktop Entry]
Type=Application
Name=Commonty
Exec=
Icon=org.commonty.app
Terminal=false
NoDisplay=true
";

/// What Settings shows of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    /// the file is there, and this app's
    pub set: bool,
    /// the desktop gives the shortcut
    pub works: bool,
}

/// Where it stands: ~/.local/share/applications/org.commonty.app.desktop
pub fn path() -> Option<PathBuf> {
    let set = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    Some(set("XDG_DATA_HOME").or_else(|| Some(set("HOME")?.join(".local/share")))?.join("applications").join(format!("{}.desktop", super::wayland::APP_ID)))
}

/// As the person reads it: `~` for their home.
pub fn shown(path: &Path) -> String {
    match std::env::var_os("HOME").and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// `program` as an `Exec` line has it.
fn exec(program: &str) -> Result<String, String> {
    if program.chars().any(char::is_control) {
        return Err("the program's path cannot be written into a desktop file".into());
    }
    let mut quoted = String::new();
    for c in program.chars() {
        match c {
            // once for the quotes, once for the file
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    Ok(format!("Exec=\"{quoted}\"\n"))
}

/// Whether the file there is one this app wrote, and nobody changed. Err: there is one, and it cannot be told.
pub fn ours(path: &Path) -> Result<bool, String> {
    let failed = |e: std::io::Error| format!("{} could not be read, so nothing was changed: {e}", path.display());
    match std::fs::symlink_metadata(path) {
        // a link is somebody's, wherever it leads
        Ok(m) if !m.is_file() => return Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        other => other.map_err(failed)?,
    };
    let text = std::fs::read(path).map_err(failed)?;
    let Ok(text) = String::from_utf8(text) else { return Ok(false) };
    Ok(text.split_inclusive('\n').map(|l| if l.starts_with("Exec=") { "Exec=\n" } else { l }).collect::<String>() == FILE)
}

/// Writes it for `program`, in the place of an older one of ours.
pub fn set_up(path: &Path, program: &str) -> Result<(), String> {
    let text = FILE.replace("Exec=\n", &exec(program)?);
    let at = path.display();
    let failed = |e: std::io::Error| format!("{at} could not be written: {e}");
    remove(path)?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => format!("There is a file {at} already that Commonty did not make, so nothing was changed."),
        _ => failed(e),
    })?;
    file.write_all(text.as_bytes()).map_err(|e| {
        // half of it would not be known as ours
        let _ = std::fs::remove_file(path);
        failed(e)
    })
}

/// Takes it away, if it is ours.
pub fn remove(path: &Path) -> Result<(), String> {
    if !ours(path)? {
        return Ok(());
    }
    std::fs::remove_file(path).map_err(|e| format!("{} could not be taken away: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_written_changed_and_taken_away() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("share/applications/org.commonty.app.desktop");
        assert!(!ours(&at).unwrap());
        remove(&at).unwrap();
        assert!(!at.parent().unwrap().exists(), "nothing is made before it is asked for");
        set_up(&at, "/home/me/My Apps/Commonty_1.AppImage").unwrap();
        let text = std::fs::read_to_string(&at).unwrap();
        assert!(text.contains("\nExec=\"/home/me/My Apps/Commonty_1.AppImage\"\n") && text.contains("\nNoDisplay=true\n"), "{text}");
        assert!(ours(&at).unwrap());
        // the AppImage stands somewhere else now
        set_up(&at, "/home/me/Commonty_2.AppImage").unwrap();
        assert!(ours(&at).unwrap() && std::fs::read_to_string(&at).unwrap().contains("Commonty_2.AppImage"));
        remove(&at).unwrap();
        assert!(!at.exists());
    }

    #[test]
    fn a_file_that_is_not_ours_stays_as_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("org.commonty.app.desktop");
        let mine = tmp.path().join("mine");
        set_up(&mine, "/a").unwrap();
        let changed = std::fs::read_to_string(&mine).unwrap().replace("NoDisplay=true", "NoDisplay=false");
        for theirs in ["", "[Desktop Entry]\nType=Application\nName=Commonty\nExec=/a\n", changed.as_str()] {
            std::fs::write(&at, theirs).unwrap();
            assert!(!ours(&at).unwrap());
            assert!(set_up(&at, "/b").unwrap_err().contains("did not make"));
            remove(&at).unwrap();
            assert_eq!(std::fs::read_to_string(&at).unwrap(), theirs);
        }
        // a link, also to one of ours
        std::fs::remove_file(&at).unwrap();
        std::os::unix::fs::symlink(&mine, &at).unwrap();
        assert!(set_up(&at, "/b").is_err());
        remove(&at).unwrap();
        assert!(at.is_symlink() && ours(&mine).unwrap());
    }

    #[test]
    fn a_path_is_written_as_a_desktop_file_quotes_it() {
        assert_eq!(exec("/a b/$x\"%.AppImage").unwrap(), "Exec=\"/a b/\\\\$x\\\\\"%%.AppImage\"\n");
        assert!(exec("/a\nExec=evil").is_err());
    }
}
