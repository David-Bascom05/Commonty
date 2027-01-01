//! "Sign in to this Wi-Fi" (docs/design/network-way-out.md): the app begins two
//! programs and ends both. One passes a single window's traffic on, past the
//! rest of the computer, which stays stopped (commonty_network::out::signin).
//! The other is that window (app/tauri's wifi_window.rs). Neither is told
//! anything of the account, and each ends when what it reads from the app does,
//! so also when the app is killed.
use crate::drive::carrying::itself;
use crate::limits;
use commonty_agent::desktop::desktop_env;
use commonty_network::out::{closed, signin};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Why the window closes, as it is told
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    SignedIn,
    Off,
}

/// What the window is told to say as it closes
pub const SIGNED_IN: &str = "signed in";

/// Whether the window's standard input has a word for it, or has ended. Never
/// waits
pub fn told() -> bool {
    let mut from = libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 };
    // SAFETY: one entry, which is ours
    unsafe { libc::poll(&mut from, 1, 0) > 0 }
}

#[derive(Default)]
pub struct SignIn {
    now: Mutex<Option<Arc<AtomicBool>>>,
}

fn password() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(hex::encode(b))
}

// started with its standard input held here: it ends when that does
fn held(c: &mut Command, password: &str) -> Result<(Child, ChildStdin), String> {
    let mut child = limits::hands_nothing_on(c.stdin(Stdio::piped())).spawn().map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("no input")?;
    writeln!(input, "{password}").map_err(|e| e.to_string())?;
    Ok((child, input))
}

// this program again, as one of the desktop's
fn begins(part: &str) -> Result<Command, String> {
    let mut c = Command::new(itself().map_err(|e| e.to_string())?);
    c.arg(part).env_clear().envs(desktop_env(std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))).0);
    Ok(c)
}

// where Commonty's service runs, which the rules let go directly
fn passes(password: &str, homes: &[String]) -> Result<(Child, ChildStdin, u16), String> {
    let this = begins("network-signin")?;
    let mut c = Command::new("systemd-run");
    c.args(["--user", "--scope", "--quiet", "--collect", "--slice", closed::SLICE]).arg(this.get_program()).args(this.get_args()).args(homes);
    c.env_clear().envs(this.get_envs().filter_map(|(k, v)| Some((k, v?))));
    let (mut child, input) = held(c.stdout(Stdio::piped()).stderr(Stdio::null()), password)?;
    let mut said = BufReader::new(child.stdout.take().ok_or("no output")?);
    let (tell, port) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut l = String::new();
        let _ = said.read_line(&mut l);
        let _ = tell.send(l.trim().parse::<u16>());
    });
    match port.recv_timeout(Duration::from_secs(20)) {
        Ok(Ok(p)) => Ok((child, input, p)),
        _ => {
            ended(&mut child);
            Err("the sign-in could not start".into())
        }
    }
}

fn ended(c: &mut Child) {
    let _ = c.kill();
    let _ = c.wait();
}

impl SignIn {
    fn held(&self) -> std::sync::MutexGuard<'_, Option<Arc<AtomicBool>>> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn open(&self) -> bool {
        self.held().as_ref().is_some_and(|s| !s.load(SeqCst))
    }

    pub fn end(&self) {
        if let Some(s) = self.held().take() {
            s.store(true, SeqCst);
        }
    }

    /// One at a time. `over` is asked twice a second whether it is no longer
    /// needed. `homes`: the networks the person's boxes stand in, where the
    /// window may never lead. `sits`: whether the app is unlocked, and has been
    /// since this was asked for; a lock before the place was taken ended nothing
    pub(crate) fn begin(&self, homes: &[String], sits: impl Fn() -> bool + Send + 'static, over: impl Fn() -> Option<Over> + Send + 'static) -> Result<(), String> {
        // the place is taken first and nothing held meanwhile: a lock never waits
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut now = self.held();
            if now.as_ref().is_some_and(|s| !s.load(SeqCst)) {
                return Ok(());
            }
            *now = Some(stop.clone());
        }
        let begun = password().and_then(|p| Ok((passes(&p, homes)?, p))).and_then(|((mut passer, way, port), password)| {
            if stop.load(SeqCst) || !sits() {
                drop(way);
                ended(&mut passer);
                return Err("locked".into());
            }
            let window = begins("network-signin-window").and_then(|mut c| held(c.arg(port.to_string()).stdout(Stdio::null()), &password));
            window.map(|w| (w, way)).inspect_err(|_| ended(&mut passer)).map(|(w, way)| (w, way, passer))
        });
        let ((mut window, mut tells), way, mut passer) = begun.inspect_err(|_| stop.store(true, SeqCst))?;
        std::thread::spawn(move || {
            let mut why = None;
            while !stop.load(SeqCst) && sits() && why.is_none() && matches!(window.try_wait(), Ok(None)) && matches!(passer.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(500));
                why = over();
            }
            // the way first, then the window
            drop(way);
            ended(&mut passer);
            stop.store(true, SeqCst);
            if why == Some(Over::SignedIn) {
                // it says so for a moment, and closes by itself
                let _ = writeln!(tells, "{SIGNED_IN}");
                for _ in 0..20 {
                    if !matches!(window.try_wait(), Ok(None)) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
            drop(tells);
            ended(&mut window);
        });
        Ok(())
    }
}

/// The program's own start, after `network-signin`: says its port, and passes
/// on until its input ends, its time is up or the network is another
pub fn started(homes: &[String]) -> Result<(), String> {
    let homes = homes.iter().map(|h| signin::net(h).ok_or("a network")).collect::<Result<Vec<_>, _>>()?;
    let mut password = String::new();
    // byte by byte, so that what follows stays for the one that waits for the end
    let mut input = std::io::stdin().lock();
    let mut b = [0];
    while input.read(&mut b).map_err(|e| e.to_string())? == 1 && b[0] != b'\n' && password.len() < 200 {
        password.push(b[0] as char);
    }
    drop(input);
    if password.len() < 32 {
        return Err("no password".into());
    }
    let e = |e: std::io::Error| e.to_string();
    // no file of the person's, and no other program: it opens connections alone
    limits::only(&[]).map_err(e)?;
    limits::no_way_to_others().map_err(e)?;
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        std::process::exit(0);
    });
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(e)?;
    let why = rt.block_on(async {
        let l = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        println!("{}", l.local_addr()?.port());
        std::io::stdout().flush()?;
        Ok(signin::serve(l, &password, homes, signin::clock).await)
    });
    why.map(|w| eprintln!("network-signin: {w}")).map_err(e)
}
