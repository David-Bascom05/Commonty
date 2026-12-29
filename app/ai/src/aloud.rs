//! An answer read aloud on Linux by the desktop's own speech service,
//! speech-dispatcher, where the window itself has no voice
//! (docs/design/ai.md, Voice). Spoken to over its socket in the person's own
//! folder: the words are on no command line and in none of its logs. Nothing
//! of it comes with the app; not installed, there is no voice
use commonty_app_device::desktop_env::desktop_env;
use commonty_app_device::device::Device;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// The service's modules that speak on this computer alone, and by
/// themselves: one ending in `-generic` starts another program with the words
/// on its command line. It accepts any name and goes on with another module
/// when one fails, so with a module it has that is not among these it is not used at all
const HERE: &[&str] = &["espeak-ng", "espeak-ng-mbrola", "espeak", "espeak-mbrola", "flite", "pico", "rhvoice", "openjtalk", "cicero"];
/// A person listens to a piece for longer; a reply to a question comes at once
const REPLY: Duration = Duration::from_secs(3);
/// How soon it is silent after a lock
const LOOK: Duration = Duration::from_millis(50);
/// Of a module that crashed the service says nothing: a piece that has not
/// begun by then, or has not ended in the time the slowest voice needs, is given up
const BEGINS: Duration = Duration::from_secs(8);
const fn longest(bytes: usize) -> Duration {
    Duration::from_millis(5000 + 250 * bytes as u64)
}
const MOST: usize = 4000;

/// The readings that are over, up to this one: what comes late for one of them is not said
static OVER: AtomicU64 = AtomicU64::new(0);

struct Talk {
    from: BufReader<UnixStream>,
    line: Vec<u8>,
}

impl Talk {
    /// The next line, or None if none came by the socket's own limit
    fn next(&mut self) -> Result<Option<String>, String> {
        match self.from.read_until(b'\n', &mut self.line) {
            Ok(0) => Err("the speech service ended".into()),
            Ok(_) => Ok(Some(String::from_utf8_lossy(&std::mem::take(&mut self.line)).trim_end().to_string())),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn send(&mut self, text: &str) -> Result<(), String> {
        self.from.get_mut().write_all(text.as_bytes()).map_err(|e| e.to_string())
    }

    /// Asks, and gives the lines before its last one, which says whether it was done
    fn ask(&mut self, what: &str) -> Result<Vec<String>, String> {
        self.send(&format!("{what}\r\n"))?;
        let (mut all, until) = (vec![], Instant::now() + REPLY);
        while Instant::now() < until {
            let Some(line) = self.next()? else { continue };
            let Some((code, rest)) = line.split_at_checked(3) else { continue };
            match rest.strip_prefix('-') {
                Some(more) => all.push(more.to_string()),
                None if code.starts_with('2') => return Ok(all),
                None => return Err(line),
            }
        }
        Err("the speech service does not answer".into())
    }

    /// The modules it has, if each of them speaks on this computer alone
    fn modules(&mut self) -> Result<Vec<String>, String> {
        let all = self.ask("LIST OUTPUT_MODULES")?;
        Ok(if all.iter().all(|m| HERE.contains(&m.as_str())) { all } else { vec![] })
    }
}

fn socket() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?).join("speech-dispatcher/speechd.sock"))
}

/// To the service, started as its own library does where it does not run yet. It ends by itself when nobody needs it
fn connect() -> Result<Talk, String> {
    let at = socket().ok_or("no folder for this sitting")?;
    let s = UnixStream::connect(&at).or_else(|_| {
        let (vars, _) = desktop_env(std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))));
        let mut run = Command::new("speech-dispatcher");
        run.args(["--spawn", "--communication-method", "unix_socket", "--socket-path"]).arg(&at).env_clear().envs(vars);
        run.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
        UnixStream::connect(&at)
    });
    let s = s.map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(LOOK)).and_then(|()| s.set_write_timeout(Some(REPLY))).map_err(|e| e.to_string())?;
    let mut t = Talk { from: BufReader::new(s), line: vec![] };
    t.ask("SET SELF CLIENT_NAME person:commonty:aloud")?;
    Ok(t)
}

/// One voice of each kind of speech, the usual one of a language told by `default`; none where the service is not there
pub fn voices() -> Vec<Value> {
    let all = || -> Result<Vec<Value>, String> {
        let mut t = connect()?;
        let (mut out, mut had) = (vec![], HashSet::new());
        for m in t.modules()? {
            t.ask(&format!("SET SELF OUTPUT_MODULE {m}"))?;
            for v in t.ask("LIST SYNTHESIS_VOICES").unwrap_or_default() {
                // name, language, variant: espeak has each voice again for every way of speaking
                let mut of = v.split('\t');
                let (Some(name), Some(lang), variant) = (of.next(), of.next(), of.next().unwrap_or("none")) else { continue };
                if matches!(variant, "none" | "") && had.insert(lang.to_lowercase()) {
                    let usual = !lang.contains('-') || ["en-us", "fr-fr"].contains(&lang.to_lowercase().as_str());
                    out.push(json!({ "name": name, "lang": lang, "module": m, "default": usual }));
                }
            }
        }
        // for a text whose language nobody knows, and a person whose own it has not
        out.sort_by_key(|v| !v["lang"].as_str().is_some_and(|l| l.eq_ignore_ascii_case("en-US")));
        Ok(out)
    };
    all().unwrap_or_default()
}

/// The readings up to `run` are over, and silent within `LOOK`
pub fn hush(run: u64) {
    OVER.fetch_max(run, SeqCst);
}

/// Says a piece of the reading `run` behind the window, which is told when it is over. A lock ends it, as `hush` does
pub fn say(d: &Device, run: u64, module: &str, voice: &str, text: &str) -> Result<Value, String> {
    if voice.contains(char::is_control) || text.len() > MOST {
        return Err("not a voice, or too long".into());
    }
    // one line: a line with a dot alone would end it early
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let (module, voice, text) = (module.to_string(), voice.to_string(), zeroize::Zeroizing::new(format!("{}{text}\r\n.\r\n", if text.starts_with('.') { "." } else { "" })));
    let began = d.behind(super::APP, move |s| {
        let on = || OVER.load(SeqCst) < run && s.now();
        // it may be over before it begins
        let error = if on() { spoken(&module, &voice, &text, &on).err() } else { None };
        if on() {
            super::tell(&json!({ "aloud": run, "error": error }));
        }
    });
    if began { Ok(json!({ "ok": true })) } else { Err("locked".into()) }
}

fn spoken(module: &str, voice: &str, text: &str, on: &dyn Fn() -> bool) -> Result<(), String> {
    let mut t = connect()?;
    if !t.modules()?.iter().any(|m| m == module) {
        return Err("no such voice".into());
    }
    t.ask(&format!("SET SELF OUTPUT_MODULE {module}"))?;
    t.ask(&format!("SET SELF SYNTHESIS_VOICE {voice}"))?;
    t.ask("SET SELF NOTIFICATION BEGIN ON")?;
    t.ask("SET SELF NOTIFICATION END ON")?;
    t.ask("SET SELF NOTIFICATION CANCEL ON")?;
    if !on() {
        return Ok(());
    }
    t.ask("SPEAK")?;
    t.send(text)?;
    let mut until = Instant::now() + BEGINS;
    while on() {
        if Instant::now() > until {
            let _ = t.send("CANCEL SELF\r\nQUIT\r\n");
            return Err("the voice stopped".into());
        }
        match t.next()? {
            Some(l) if l.starts_with("701 ") => until = Instant::now() + longest(text.len()),
            // ended, or stopped by another program: a screen reader comes first
            Some(l) if l.starts_with("702 ") || l.starts_with("703 ") => return Ok(()),
            Some(l) if l.starts_with(['3', '4', '5']) => return Err(l),
            _ => {}
        }
    }
    t.send("CANCEL SELF\r\nQUIT\r\n")
}
