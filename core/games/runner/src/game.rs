//! One game server's life inside its VM: install with the egg's script
//! (SteamCMD inside it), rewrite its config files, run its startup line,
//! know when it is ready, take commands, and stop it the egg's way.
use crate::confined::Folder;
use crate::console::Console;
use crate::{ending, exchange, files, ids, players, shipped, world};
use commonty_games_core::render;
use commonty_games_core::settings::Env;
use commonty_games_core::start;
use commonty_games_core::state::Status;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use commonty_games_core::spec::Spec;

/// Where things are, and the commands the image provides.
#[derive(Clone, Debug)]
pub struct Layout {
    // the runner's own folder: status, tries, the log
    pub state: PathBuf,
    // the egg's /home/container
    pub server: PathBuf,
    // run before every install and startup line (steam-run on NixOS: SteamCMD
    // and the games want a usual Linux's libraries)
    pub wrap: Vec<String>,
    // a virtual display for Windows servers
    pub xvfb: Option<String>,
}

pub const TRIES_MAX: u32 = 3;
// a game saves in this, and all of a stop ends within the 90 s its box gives
// the VM to go off
const STOP_GRACE: Duration = Duration::from_secs(60);
// what the start line does after its game
const TIDY: Duration = Duration::from_secs(5);

pub struct Running {
    child: Child,
    stdin: Option<ChildStdin>,
    xvfb: Option<Child>,
}

pub struct Server {
    pub spec: Spec,
    pub layout: Layout,
    pub console: Console,
    pub folder: Folder,
    status: Arc<Mutex<Status>>,
    running: Arc<Mutex<Option<Running>>>,
    stopping: Arc<Mutex<bool>>,
}

impl Server {
    pub fn new(spec: Spec, layout: Layout) -> std::io::Result<Server> {
        std::fs::create_dir_all(&layout.state)?;
        std::fs::create_dir_all(&layout.server)?;
        let console = Console::with_log(layout.state.join("game.log"))?;
        let folder = Folder::open(&layout.server)?;
        match crate::mods::undo(&folder) {
            Ok(true) => console.push("== mods a change of a mod was cut off: the one before is back, so add the new one again"),
            Ok(false) => {}
            Err(e) => console.push(&format!("== mods a change of a mod was cut off and is not undone: {e}")),
        }
        match exchange::half_undone(&folder) {
            Ok(true) => console.push("== a roll back was cut off: the world from before it is back"),
            Ok(false) => {}
            Err(e) => console.push(&format!("== a roll back was cut off and is not undone: {e}")),
        }
        Ok(Server {
            spec,
            layout,
            console,
            folder,
            status: Arc::new(Mutex::new(Status::Starting)),
            running: Arc::new(Mutex::new(None)),
            stopping: Arc::new(Mutex::new(false)),
        })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    fn say(&self, s: Status) {
        let _ = std::fs::write(self.layout.state.join("status.json"), serde_json::to_vec(&s).unwrap_or_default());
        *self.status.lock().unwrap() = s;
    }

    /// The game's environment: the server's settings and what eggs expect of
    /// the panel. Only these reach the game: none of the runner's own.
    pub fn environment(&self) -> Env {
        let mut env = self.spec.env.clone();
        let home = self.layout.server.to_string_lossy().into_owned();
        // the world this server has, whatever name its settings give a new one
        match world::played(&self.spec.game, &self.spec.env, &self.folder) {
            Ok(Some((var, name))) => _ = env.insert(var.into(), name),
            Ok(None) => {}
            Err(e) => self.console.push(&format!("== which world is played was not read: {e}")),
        }
        env.insert("SERVER_IP".into(), "0.0.0.0".into());
        env.insert("SERVER_MEMORY".into(), self.spec.memory_mib.to_string());
        env.insert("HOME".into(), home.clone());
        env.insert("USER".into(), "container".into());
        env.insert("TZ".into(), "UTC".into());
        env.insert("PATH".into(), std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()));
        env.insert("STARTUP".into(), self.spec.game.recipe.startup.clone());
        if self.spec.game.wine {
            env.insert("WINEPREFIX".into(), format!("{home}/.wine"));
            env.insert("WINEDEBUG".into(), "-all".into());
            env.insert("DISPLAY".into(), ":99".into());
        }
        if let Some(i) = self.by_id() {
            ids::variables(&self.folder, i, &mut env);
        }
        env
    }

    fn by_id(&self) -> Option<&commonty_games_core::catalogue::ModIds> {
        self.spec.game.mods.as_ref()?.ids.as_ref()
    }

    fn command(&self, script: &str) -> Command {
        let mut argv: Vec<&str> = self.layout.wrap.iter().map(String::as_str).collect();
        argv.extend(["bash", "-c", script]);
        let mut c = Command::new(argv[0]);
        c.args(&argv[1..])
            .env_clear()
            .envs(self.environment())
            .current_dir(&self.layout.server)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        c
    }

    fn pipe_output(&self, child: &mut Child, ready: Option<Arc<Mutex<bool>>>, ready_line: Option<String>) -> Vec<std::thread::JoinHandle<()>> {
        let mut handles = Vec::new();
        let outs: Vec<Box<dyn std::io::Read + Send>> = [
            child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
            child.stderr.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        .collect();
        for out in outs {
            let console = self.console.clone();
            let ready = ready.clone();
            let line = ready_line.clone();
            handles.push(std::thread::spawn(move || {
                let mut r = BufReader::new(out);
                let mut buf = Vec::new();
                while r.read_until(b'\n', &mut buf).map(|n| n > 0).unwrap_or(false) {
                    let s = String::from_utf8_lossy(&buf);
                    let s = s.trim_end_matches(['\n', '\r']);
                    if let (Some(ready), Some(line)) = (&ready, &line) {
                        if s.contains(line.as_str()) {
                            *ready.lock().unwrap() = true;
                        }
                    }
                    console.push(s);
                    buf.clear();
                }
            }));
        }
        handles
    }

    const INSTALLED: &'static str = ".commonty-installed";

    /// The egg's install script, once, and again only when the owner asks
    /// for updates on start or the mods it fetches changed. `chown`, `apt` and `apt-get` do nothing and
    /// `sudo` runs its command: the VM is the game's alone, already set up.
    pub fn install(&self) -> Result<(), String> {
        let anew = match self.by_id() {
            Some(i) => ids::refetch(&self.folder, i).map_err(|e| e.to_string())?,
            None => false,
        };
        if !anew && self.folder.exists(Self::INSTALLED) && !self.spec.update_on_start {
            // one the power cut short ends here: the game runs next, and what
            // that makes is not the install's
            shipped::end(&self.folder).map_err(|e| e.to_string())?;
            return Ok(());
        }
        self.say(Status::Installing);
        let script = self.spec.game.recipe.install.replace("\r\n", "\n").replace('\r', "\n");
        let stubs = "chown() { :; }; apt() { :; }; apt-get() { :; }; sudo() { \"$@\"; }\nexport -f chown apt apt-get sudo\n";
        self.console.push("== installing");
        shipped::begin(&self.folder).map_err(|e| e.to_string())?;
        let mut child = self.command(&format!("{stubs}{script}")).stdin(Stdio::null()).spawn().map_err(|e| format!("the install could not start: {e}"))?;
        let readers = self.pipe_output(&mut child, None, None);
        let status = child.wait().map_err(|e| e.to_string())?;
        for r in readers {
            let _ = r.join();
        }
        // what a failed one fetched is the install's as well
        let noted = shipped::end(&self.folder);
        if !status.success() {
            return Err(format!("the install script failed ({status})"));
        }
        noted.map_err(|e| e.to_string())?;
        self.folder.write(Self::INSTALLED, b"").map_err(|e| e.to_string())?;
        if let Some(i) = self.by_id() {
            ids::fetched(&self.folder, i).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn configure(&self) {
        let env = self.environment();
        if let Some(i) = self.by_id() {
            for p in ids::tell(&self.folder, i, &env) {
                self.console.push(&format!("== mods {p}"));
            }
        }
        if let Some(m) = self.spec.game.mods.as_ref().filter(|m| !m.tell.is_empty()) {
            for p in ids::tell_names(&self.folder, &m.tell, &crate::mods::on(&self.folder, m), &env) {
                self.console.push(&format!("== mods {p}"));
            }
        }
        for p in files::rewrite_all(&self.folder, &self.spec.game.recipe.files, &env) {
            self.console.push(&format!("== config {p}"));
        }
        // after the settings, which name the world
        if self.spec.game.mods.as_ref().is_some_and(|m| m.kind == commonty_games_core::catalogue::Lies::Packs) {
            for p in crate::packs::tell(&self.folder) {
                self.console.push(&format!("== mods {p}"));
            }
        }
        if let Some(enable) = self.spec.game.rcon.as_ref().and_then(|r| r.enable.as_ref()) {
            for p in files::rewrite_all(&self.folder, enable, &env) {
                self.console.push(&format!("== config {p}"));
            }
        }
    }

    /// Start the game and wait until it is ready, or exits, or `timeout`.
    pub fn start(&self, timeout: Duration) -> Result<(), String> {
        let ready = self.launch()?;
        self.wait_ready(&ready, timeout)
    }

    /// The game's process, up; what comes back turns true at its ready line
    pub fn launch(&self) -> Result<Arc<Mutex<bool>>, String> {
        // never a second copy beside one that runs
        if self.up() && self.exited().is_none() {
            return Ok(Arc::new(Mutex::new(true)));
        }
        // nor on half a world
        exchange::half_undone(&self.folder).map_err(|e| format!("the world from before a roll back is not back: {e}"))?;
        *self.stopping.lock().unwrap() = false;
        self.say(Status::Starting);
        world::mark_played(&self.spec.game, &self.spec.env, &self.folder).map_err(|e| format!("which world is played: {e}"))?;
        let env = self.environment();
        let (line, missing) = render::startup(&start::with_programs(&self.spec.game.recipe.startup), &env);
        for m in missing {
            self.console.push(&format!("== the startup line names {m}, which is not set"));
        }
        let xvfb = match (&self.layout.xvfb, self.spec.game.wine) {
            (Some(x), true) => Command::new(x)
                .args([":99", "-screen", "0", "1024x768x16", "-nolisten", "tcp"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok(),
            _ => None,
        };
        self.console.push("== starting");
        let mut child = self.command(&start::script(&line)).stdin(Stdio::piped()).spawn().map_err(|e| format!("the game could not start: {e}"))?;
        let ready = Arc::new(Mutex::new(self.spec.game.recipe.ready.is_none()));
        self.pipe_output(&mut child, Some(ready.clone()), self.spec.game.recipe.ready.clone());
        let stdin = child.stdin.take();
        *self.running.lock().unwrap() = Some(Running { child, stdin, xvfb });
        Ok(ready)
    }

    pub fn wait_ready(&self, ready: &Mutex<bool>, timeout: Duration) -> Result<(), String> {
        let env = self.environment();
        let port: u16 = env.get("SERVER_PORT").and_then(|p| p.parse().ok()).unwrap_or(0);
        let deadline = Instant::now() + timeout;
        loop {
            // some eggs' ready lines are stale: the port bound counts too
            if *ready.lock().unwrap() || (port != 0 && players::listening(port)) {
                self.say(Status::Running);
                let _ = std::fs::remove_file(self.layout.state.join("tries"));
                return Ok(());
            }
            if let Some(code) = self.exited() {
                return Err(format!("the game exited before it was ready ({code})"));
            }
            if Instant::now() >= deadline {
                return Err("the game was not ready in time".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Whether the game's process is up (whatever the status says: a save
    /// or a stop in progress is still the same game).
    pub fn up(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    fn pid(&self) -> Option<u32> {
        self.running.lock().unwrap().as_ref().map(|r| r.child.id())
    }

    /// The game's exit, if it has exited.
    pub fn exited(&self) -> Option<String> {
        let mut r = self.running.lock().unwrap();
        let run = r.as_mut()?;
        match run.child.try_wait() {
            Ok(Some(s)) => {
                // its start line can end first: a game being stopped still saves
                if *self.stopping.lock().unwrap() && ending::plays(run.child.id() as i32) {
                    return None;
                }
                // what the game started and left behind goes with it: the
                // whole group, so a stopped server holds no port and no file
                unsafe { libc::kill(-(run.child.id() as i32), libc::SIGKILL) };
                if let Some(mut x) = run.xvfb.take() {
                    let _ = x.kill();
                    let _ = x.wait();
                }
                *r = None;
                Some(s.to_string())
            }
            _ => None,
        }
    }

    /// One line down the game's own console.
    pub fn send(&self, line: &str) -> Result<(), String> {
        if line.chars().any(char::is_control) || line.len() > 1000 {
            return Err("a command is one line".into());
        }
        let mut r = self.running.lock().unwrap();
        let stdin = r.as_mut().and_then(|r| r.stdin.as_mut()).ok_or("the game is not running")?;
        stdin.write_all(format!("{line}\n").as_bytes()).and_then(|_| stdin.flush()).map_err(|e| e.to_string())
    }

    /// A command over the game's websocket, for one that reads no console;
    /// None for the others
    pub fn web_command(&self, line: &str) -> Option<Result<String, String>> {
        let (port, password) = crate::webrcon::named(&self.spec.game.recipe.startup, &self.spec.env)?;
        Some(crate::webrcon::command(([127, 0, 0, 1], port).into(), password, line, Duration::from_secs(5)))
    }

    /// The egg's stop: its command, or ^C as an interrupt; then a minute,
    /// then an interrupt for one that did not hear its command, then
    /// terminate, then kill. False if the game had to be ended, so what it
    /// had not saved is lost
    pub fn stop(&self) -> bool {
        *self.stopping.lock().unwrap() = true;
        self.exited();
        let Some(going) = self.pid() else {
            self.say(Status::Stopped);
            return true;
        };
        let group = going as i32;
        self.say(Status::Stopping);
        let recipe = &self.spec.game.recipe;
        let stop = recipe.stop.trim();
        let shell = ending::shell_ends_it(&recipe.startup);
        let mut played = ending::plays(group);
        let told = stop != "^C" && stop != "^^C" && !stop.is_empty() && self.told(stop);
        let mut itself = told || ending::ask(group, shell);
        // the shell sees to it, or the game was asked already
        let mut asked = !told && !shell;
        let mut over: Option<Instant> = None;
        for (wait, then) in [(STOP_GRACE, libc::SIGINT), (Duration::from_secs(15), libc::SIGTERM), (Duration::from_secs(5), libc::SIGKILL)] {
            let deadline = Instant::now() + wait;
            while Instant::now() < deadline {
                // whoever saw it go: the runner's loop looks too, and one
                // started since is not this one's to end
                self.exited();
                let now = self.running.lock().unwrap();
                match now.as_ref().map(|r| r.child.id()) {
                    Some(pid) if pid == going => {}
                    Some(_) => return itself,
                    // said with the lock held, so before a next one runs
                    None => {
                        self.say(Status::Stopped);
                        drop(now);
                        return self.ended(itself);
                    }
                }
                let left = ending::of(group);
                let plays = left.iter().any(|p| p.kind == ending::Kind::Game);
                played |= plays;
                if played && !plays {
                    // the game has gone: only its start line is left
                    if over.get_or_insert_with(Instant::now).elapsed() >= TIDY {
                        ending::send(group, libc::SIGKILL);
                    }
                } else if shell && !asked && !left.iter().any(|p| p.kind == ending::Kind::Shell) {
                    asked = true;
                    itself = ending::ask(group, false);
                }
                drop(now);
                std::thread::sleep(Duration::from_millis(200));
            }
            match then {
                libc::SIGINT if asked => {}
                libc::SIGINT => itself = ending::ask(group, false),
                _ => {
                    itself = false;
                    ending::send(group, then);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(200));
        let _ = self.exited();
        self.say(Status::Stopped);
        self.ended(itself)
    }

    fn ended(&self, itself: bool) -> bool {
        if !itself {
            self.console.push("== the game did not end by itself, so it was ended: what was played since its last save may be lost");
        }
        itself
    }

    fn told(&self, stop: &str) -> bool {
        matches!(self.web_command(stop), Some(Ok(_))) || self.send(stop).is_ok()
    }

    pub fn stopping(&self) -> bool {
        *self.stopping.lock().unwrap()
    }

    /// One that gave up may be started again, with all its tries
    pub fn try_anew(&self) {
        if matches!(self.status(), Status::Failed { .. }) {
            let _ = std::fs::remove_file(self.layout.state.join("tries"));
            self.say(Status::Stopped);
        }
    }

    /// A try that came to nothing; true while another is allowed.
    pub fn failed_try(&self, why: &str) -> bool {
        let path = self.layout.state.join("tries");
        let tries = std::fs::read_to_string(&path).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0) + 1;
        let _ = std::fs::write(&path, tries.to_string());
        self.console.push(&format!("== {why}"));
        if tries >= TRIES_MAX {
            self.say(Status::Failed { why: format!("{why}, {tries} times") });
            false
        } else {
            self.say(Status::Retrying { why: why.to_string(), tries });
            true
        }
    }

    pub fn server_dir(&self) -> &Path {
        &self.layout.server
    }

    pub fn mark(&self, s: Status) {
        self.say(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::bundled;

    pub fn probe(dir: &Path, startup: &str, install: &str, ready: Option<&str>, stop: &str) -> Server {
        let mut game = bundled().game("terraria").unwrap().clone();
        game.recipe.startup = startup.into();
        game.recipe.install = install.into();
        game.recipe.ready = ready.map(str::to_string);
        game.recipe.stop = stop.into();
        game.recipe.files = serde_json::json!({"serverconfig.txt": {"parser": "properties", "find": {"motd": "{{server.build.env.SERVER_MOTD}}"}}});
        game.ports.insert("SERVER_PORT".into(), 0);
        let env: Env = [("SERVER_MOTD", "hello; rm -rf /"), ("SERVER_PORT", "0"), ("WORLD_NAME", "w")]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let spec = Spec { game, env, update_on_start: false, memory_mib: 1024, auto_stop: Default::default(), backup_every_secs: 900, purpose: Default::default() };
        let layout = Layout { state: dir.join("state"), server: dir.join("server"), wrap: vec![], xvfb: None };
        Server::new(spec, layout).unwrap()
    }

    #[test]
    fn install_once_configure_run_and_stop_by_command() {
        let dir = tempfile::tempdir().unwrap();
        let s = probe(
            dir.path(),
            "echo booting; echo \"motd ${SERVER_MOTD}\"; echo ready now; while read l; do echo \"got $l\"; [ \"$l\" = exit ] && exit 0; done",
            "apt-get install -y x; chown 1:1 .; echo installed > made-by-install",
            Some("ready now"),
            "exit",
        );
        s.install().unwrap();
        assert!(dir.path().join("server/made-by-install").exists());
        std::fs::write(dir.path().join("server/made-by-install"), "kept").unwrap();
        s.install().unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("server/made-by-install")).unwrap(), "kept", "installed once");
        s.configure();
        assert_eq!(std::fs::read_to_string(dir.path().join("server/serverconfig.txt")).unwrap(), "motd=hello; rm -rf /\n");
        s.start(Duration::from_secs(20)).unwrap();
        assert_eq!(s.status(), Status::Running);
        let at = s.console.next();
        s.send("say hi").unwrap();
        assert!(s.console.wait_for(at, "got say hi", Duration::from_secs(10)));
        assert!(s.send("two\nlines").is_err());
        assert!(s.console.wait_for(0, "motd hello; rm -rf /", Duration::from_secs(5)), "the value reached the game as data");
        s.stop();
        assert_eq!(s.status(), Status::Stopped);
        assert!(s.console.wait_for(0, "got exit", Duration::from_secs(5)));
    }

    #[test]
    fn interrupt_stop_and_failed_tries() {
        let dir = tempfile::tempdir().unwrap();
        let s = probe(dir.path(), "trap 'echo bye; exit 0' INT; echo up; while :; do sleep 0.1; done", "", Some("up"), "^C");
        s.install().unwrap();
        s.start(Duration::from_secs(20)).unwrap();
        s.stop();
        assert!(s.console.wait_for(0, "bye", Duration::from_secs(5)));
        // a helper the game left running goes with it
        let left = probe(dir.path(), "sleep 300 & echo $! > helper.pid; echo up; read l; exit 0", "", Some("up"), "stop");
        left.start(Duration::from_secs(20)).unwrap();
        let pid: i32 = std::fs::read_to_string(dir.path().join("server/helper.pid")).unwrap().trim().parse().unwrap();
        left.stop();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while unsafe { libc::kill(pid, 0) } == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the game's helper outlived it");
        let bad = probe(dir.path(), "exit 3", "", Some("never"), "^C");
        let err = bad.start(Duration::from_secs(20)).unwrap_err();
        assert!(err.contains("exited"), "{err}");
        assert!(bad.failed_try(&err));
        assert!(bad.failed_try(&err));
        assert!(!bad.failed_try(&err));
        assert!(matches!(bad.status(), Status::Failed { .. }));
    }

    // a game that saves for a second when it is asked to end
    const SAVES: &str = "#!/usr/bin/env python3\nimport signal, sys, time\ndef end(*_):\n    time.sleep(1)\n    open('saved', 'a').write('x')\n    sys.exit(0)\nsignal.signal(signal.SIGINT, end)\nprint('up', flush=True)\nwhile True:\n    time.sleep(0.05)\n";

    fn put_game(s: &Server) {
        s.folder.write("game", SAVES.as_bytes()).unwrap();
        std::fs::set_permissions(s.server_dir().join("game"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }

    // each way the start lines run theirs
    #[test]
    fn a_game_saves_before_it_ends_however_its_start_line_runs_it() {
        let two = "coproc other ( ./game ); ./game; echo over";
        for (how, line, times) in [
            ("alone", "./game", 1),
            ("read by another", "./game | sed -u s/a/b/", 1),
            ("in the background", "./game & P=$!; tail -c0 -F log --pid=$P", 1),
            ("its shell ends first", "./game & sleep 1", 1),
            ("its shell sees to it", "end() { kill -2 $P; wait $P; echo over; exit; }; trap end 15 2; ./game & P=$!; until false; do sleep 1 & wait $!; done", 1),
            ("two of them", two, 2),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let s = probe(dir.path(), line, "", Some("up"), "^C");
            put_game(&s);
            s.launch().unwrap();
            assert!(s.console.wait_for(0, "up", Duration::from_secs(20)), "{how}");
            std::thread::sleep(Duration::from_millis(600));
            let from = Instant::now();
            assert!(s.stop(), "{how}");
            assert_eq!(s.folder.read("saved").map(|b| b.len()).unwrap_or(0), times, "{how}");
            assert!(from.elapsed() < Duration::from_secs(12), "{how}: {:?}", from.elapsed());
            assert_eq!(s.status(), Status::Stopped);
        }
    }

    // the runner of box release 0.48, whose start and stop are these few
    // lines: the box's words for it (`start::before`) save there as well
    #[test]
    fn a_game_saves_on_a_server_of_0_48() {
        let lines = "#!/usr/bin/env python3\nimport sys, time\nprint('up', flush=True)\nfor l in sys.stdin:\n    print('heard', l.strip(), flush=True)\n    if l.strip() == 'end':\n        break\ntime.sleep(1)\nopen('saved', 'a').write('x')\n";
        let ways = [
            ("alone", "./game", "^C", SAVES, "x"),
            ("read by another", "./game | sed -u s/a/b/", "^^C", SAVES, "x"),
            ("in the background", "./game & P=$!; tail -c0 -F log --pid=$P", "^C", SAVES, "x"),
            ("its shell sees to it", "end() { kill -2 $P; wait $P; exit; }; trap end 15 2; ./game & P=$!; until false; do sleep 1 & wait $!; done", "^C", SAVES, "x"),
            ("two of them", "coproc other ( ./game ); ./game && echo end >&\"${other[1]}\"", "end", lines, "xx"),
        ];
        std::thread::scope(|all| {
            for (how, line, stop, game, saved) in ways {
                all.spawn(move || {
                    let dir = tempfile::tempdir().unwrap();
                    let s = probe(dir.path(), line, "", Some("up"), stop);
                    s.folder.write("game", game.as_bytes()).unwrap();
                    std::fs::set_permissions(s.server_dir().join("game"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
                    let (line, stop) = start::before(&s.spec.game.recipe);
                    let mut child = s.command(&render::startup(&line, &s.environment()).0).stdin(Stdio::piped()).spawn().unwrap();
                    let mut stdin = child.stdin.take().unwrap();
                    s.pipe_output(&mut child, None, None);
                    assert!(s.console.wait_for(0, "up", Duration::from_secs(20)), "{how}");
                    std::thread::sleep(Duration::from_secs(1));
                    if stop == "commonty-stop" && game == lines {
                        writeln!(stdin, "say hi").unwrap();
                        assert!(s.console.wait_for(0, "heard say hi", Duration::from_secs(5)), "{how}");
                    }
                    writeln!(stdin, "{stop}").unwrap();
                    let from = Instant::now();
                    while child.try_wait().unwrap().is_none() {
                        assert!(from.elapsed() < Duration::from_secs(30), "{how}");
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                    assert_eq!(s.folder.read("saved").map(|b| String::from_utf8(b).unwrap()).unwrap_or_default(), saved, "{how}");
                });
            }
        });
    }

    // the programs a start line's own container has: here, they are ours
    #[test]
    fn the_programs_start_lines_call_are_there() {
        let dir = tempfile::tempdir().unwrap();
        let addr = crate::rcon::fake::serve("pw", |cmd| format!("did {cmd}"));
        let (web, told) = crate::webrcon::fake::serve("pw");
        let port = addr.port();
        let line = format!(
            "wine() {{ echo \"wine $* on $DISPLAY\"; }}; export DISPLAY=:99; xvfb-run -a -s '-screen 0' --auto-servernum proton run ./x.exe -log; nc -z -v -w5 127.0.0.1 {port} && echo there; nc -z 127.0.0.1 1 || echo not there; \
             rcon -t rcon -a localhost:{port} -p pw save all; rcon -a 127.0.0.1:{port} -p no x || echo refused; echo hello | rcon -t rcon -a 127.0.0.1:{port} -p pw; rcon -t web -a 127.0.0.1:{} -p pw quit && echo over",
            web.port()
        );
        let s = probe(dir.path(), &line, "", None, "^C");
        s.launch().unwrap();
        assert!(s.console.wait_for(0, "over", Duration::from_secs(20)), "{:?}", s.console.since(0));
        let all: Vec<String> = s.console.since(0).0.into_iter().map(|l| l.1).collect();
        for want in ["wine ./x.exe -log on :99", "there", "not there", "did save all", "rcon: the game refused the password", "refused", &format!("Waiting commands for 127.0.0.1:{port} (or type :q to exit)"), "did hello"] {
            assert!(all.iter().any(|l| l == want), "{want}: {all:?}");
        }
        assert_eq!(told.recv_timeout(Duration::from_secs(5)).unwrap(), "quit");
        // Rust reads no console: on a server of 0.48 its lines go there too
        let mut s = probe(dir.path(), "sleep 60 +rcon.web true +rcon.port {{RCON_PORT}} +rcon.password \"{{RCON_PASS}}\" || sleep 60", "", None, "quit");
        s.spec.env.extend([("RCON_PORT".to_string(), web.port().to_string()), ("RCON_PASS".to_string(), "pw".to_string())]);
        let (line, stop) = start::before(&s.spec.game.recipe);
        let mut child = s.command(&render::startup(&line, &s.environment()).0).stdin(Stdio::piped()).spawn().unwrap();
        for (line, want) in [("say it's \"on\"", "say it's \"on\""), (&stop, "quit")] {
            writeln!(child.stdin.as_mut().unwrap(), "{line}").unwrap();
            assert_eq!(told.recv_timeout(Duration::from_secs(10)).unwrap(), want);
        }
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        child.wait().unwrap();
    }

    // what runs the game is sent no interrupt. A copy of the shell stands for
    // it, as nothing else has its name
    #[test]
    fn what_runs_the_game_is_not_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let bash = std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|p| p.join("bash")).find(|p| p.exists()).unwrap();
        let wrap = dir.path().join("bwrap");
        std::fs::copy(bash, &wrap).unwrap();
        let mut s = probe(dir.path(), "./game", "", Some("up"), "^C");
        put_game(&s);
        // dies at an interrupt, and its child with it
        s.layout.wrap = vec![wrap.to_string_lossy().into_owned(), "-c".into(), "trap 'kill -9 $!; exit 130' INT; \"$@\" & wait $!".into(), "x".into()];
        s.start(Duration::from_secs(20)).unwrap();
        assert!(s.stop());
        assert_eq!(s.folder.read("saved").unwrap(), b"x");
    }

    // by hand, with a real wrapper and a real game: COMMONTY_TRY_WRAP, _LINE
    // and _SAVED, the file it writes last
    #[test]
    #[ignore]
    fn a_real_game_saves_before_it_ends() {
        let var = |k: &str| std::env::var(k).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = probe(dir.path(), &var("COMMONTY_TRY_LINE"), "", None, "^C");
        s.layout.wrap = var("COMMONTY_TRY_WRAP").split_whitespace().map(str::to_string).collect();
        s.start(Duration::from_secs(20)).unwrap();
        std::thread::sleep(Duration::from_secs(12));
        let from = Instant::now();
        let itself = s.stop();
        println!("itself {itself}, {:?}, {:?}", from.elapsed(), s.folder.read(&var("COMMONTY_TRY_SAVED")).map(|b| String::from_utf8_lossy(&b).into_owned()));
    }

    #[test]
    fn a_game_with_no_hand_for_a_stop_is_said_to_have_been_ended() {
        let dir = tempfile::tempdir().unwrap();
        let s = probe(dir.path(), "echo up; exec -a game perl -e 'sleep 300'", "", Some("up"), "^C");
        s.start(Duration::from_secs(20)).unwrap();
        assert!(!s.stop());
        assert!(s.console.wait_for(0, "did not end by itself", Duration::from_secs(5)));
    }

    #[test]
    fn a_failing_install_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let s = probe(dir.path(), "true", "exit 4", None, "^C");
        assert!(s.install().unwrap_err().contains("install script failed"));
        assert!(!dir.path().join("server/.commonty-installed").exists());
    }

    // from one server's backup to what another starts
    #[test]
    fn a_server_starts_the_world_put_back_on_it() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let server = |dir: &str, given: &str| {
            let mut game = commonty_games_core::catalogue::bundled().game("project-zomboid").unwrap().clone();
            // the game itself: says its name, and makes that world if it is not there
            game.recipe.startup = "echo \"plays {{SERVER_NAME}}\"; mkdir -p \".cache/Saves/Multiplayer/{{SERVER_NAME}}\"; echo m >> \".cache/Saves/Multiplayer/{{SERVER_NAME}}/map.bin\"; echo SERVER STARTED; read quit".into();
            let spec = Spec { game, env: [("SERVER_NAME".to_string(), given.to_string())].into(), update_on_start: false, memory_mib: 1024, auto_stop: Default::default(), backup_every_secs: 3600, purpose: Default::default() };
            Server::new(spec, Layout { state: tmp.path().join(format!("{dir}-state")), server: tmp.path().join(dir), wrap: vec![], xvfb: None }).unwrap()
        };
        let said = |s: &Server, line: &str| s.console.since(0).0.iter().any(|(_, l)| l == line);
        let old = server("old", "Knox County's");
        old.start(Duration::from_secs(30)).unwrap();
        old.stop();
        assert!(said(&old, "plays Knox County's"));
        // written down at the start, so every backup says it
        assert_eq!(old.folder.read(".cache/Server/.commonty-world").unwrap(), b"Knox County's");
        world::save(&old.spec.game, &old.folder, &saves, 1).unwrap();
        let new = server("new", "Pelican");
        world::restore(&new.spec.game, &new.spec.env, &new.folder, &saves, 1).unwrap();
        new.start(Duration::from_secs(30)).unwrap();
        new.stop();
        assert!(said(&new, "plays Knox County's"));
        assert_eq!(new.folder.read(".cache/Saves/Multiplayer/Knox County's/map.bin").unwrap(), b"m\nm\n");
        assert!(!new.folder.exists(".cache/Saves/Multiplayer/Pelican"));
    }

    // the runner's loop looks for the game's exit too, and may see it first
    #[test]
    fn a_stop_ends_when_someone_else_saw_the_exit() {
        let dir = tempfile::tempdir().unwrap();
        let s = Arc::new(probe(dir.path(), "echo up; read l; exit 0", "", Some("up"), "stop"));
        s.start(Duration::from_secs(20)).unwrap();
        let (other, over) = (s.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let done = over.clone();
        let t = std::thread::spawn(move || {
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                other.exited();
            }
        });
        let from = Instant::now();
        s.stop();
        over.store(true, std::sync::atomic::Ordering::SeqCst);
        t.join().unwrap();
        assert!(from.elapsed() < Duration::from_secs(10), "{:?}", from.elapsed());
        assert_eq!(s.status(), Status::Stopped);
    }

    // one started as soon as the other had gone is left alone
    #[test]
    fn a_stop_leaves_the_next_game_alone() {
        let dir = tempfile::tempdir().unwrap();
        let s = Arc::new(probe(dir.path(), "echo up; read l; exit 0", "", Some("up"), "stop"));
        s.start(Duration::from_secs(20)).unwrap();
        let next = s.clone();
        let t = std::thread::spawn(move || {
            while next.exited().is_none() {}
            next.start(Duration::from_secs(20)).unwrap();
        });
        let from = Instant::now();
        s.stop();
        assert!(from.elapsed() < Duration::from_secs(10), "{:?}", from.elapsed());
        t.join().unwrap();
        assert!(s.up() && s.exited().is_none());
        assert_eq!(s.status(), Status::Running);
        s.stop();
    }

    // an update that failed half way, one with nothing left to do, play, then
    // a good one: what was made while playing is the world's, what any of
    // them fetched is not, before the good one too
    #[test]
    fn what_was_made_while_playing_is_backed_up_after_a_failed_install() {
        use crate::{confined::Folder, world};
        let dir = tempfile::tempdir().unwrap();
        let at = |update: bool, script: &str| {
            let mut s = probe(dir.path(), "true", script, None, "^C");
            s.spec.game.world.clear();
            s.spec.game.mods = None;
            s.spec.update_on_start = update;
            s
        };
        at(false, "echo 1 > game.bin").install().unwrap();
        assert!(at(true, "echo 2 > new.bin; exit 1").install().is_err());
        // "update on start" turned off: nothing to install, and the game runs
        let s = at(false, "exit 1");
        s.install().unwrap();
        s.folder.write("Saved/day.sav", b"played").unwrap();
        s.folder.write("Saved/base/walls.sav", b"built").unwrap();
        s.folder.write("settings.cfg", b"mine").unwrap();
        let held = |n: u64| {
            let saves = Folder::open(&dir.path().join("saves")).unwrap();
            world::save(&s.spec.game, &s.folder, &saves, n).unwrap();
            let mut all: Vec<String> = saves.files_under(&format!("{n:012}")).unwrap().into_iter().map(|f| f.0[13..].to_string()).collect();
            all.retain(|p| p != ".complete");
            all.sort();
            all
        };
        let played = ["Saved/base/walls.sav", "Saved/day.sav", "settings.cfg"];
        assert_eq!(held(7), played);
        // one that fails on a file of the server's own leaves it that
        assert!(at(true, "echo theirs > settings.cfg; echo 4 > game.bin; exit 1").install().is_err());
        assert_eq!(held(8), played);
        // and a good update after it, tried twice
        assert!(at(true, "echo 3 > later.bin; exit 1").install().is_err());
        let s = at(true, "echo 3 > last.bin");
        s.install().unwrap();

        let saves = Folder::open(&dir.path().join("saves")).unwrap();
        world::save(&s.spec.game, &s.folder, &saves, 1).unwrap();
        let other = Folder::open(&dir.path().join("other")).unwrap();
        world::restore(&s.spec.game, &s.spec.env, &other, &saves, 1).unwrap();
        for (path, bytes) in [("Saved/day.sav", "played"), ("Saved/base/walls.sav", "built")] {
            assert!(other.exists(path), "{path} is in no backup");
            assert_eq!(other.read(path).unwrap(), bytes.as_bytes());
        }
        // the install's own stays out, a retry's too
        for path in ["game.bin", "new.bin", "later.bin", "last.bin"] {
            assert!(!other.exists(path), "{path}");
        }
    }
}
