//! What the host asks of the runner, one JSON request a line on its control
//! socket, and the server's life between asks: install, configure, start,
//! retry, save on a period, stop when empty. Who may ask what is decided by
//! the host from the server's record (commonty-games-core's access); the
//! socket is the host's alone.
use crate::confined::Folder;
use crate::game::Server;
use crate::rcon::Rcon;
use crate::{mods, players, world};
use commonty_games_core::idle::{AutoStop, Decision, Watch};
use commonty_games_core::state::Status;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Request {
    Status,
    Console { after: u64 },
    Command { line: String },
    Players,
    Kick { name: String },
    Ban { name: String },
    Say { text: String },
    Whitelist { names: Vec<String> },
    Save,
    Saves,
    Restore { save: u64 },
    Stop,
    Start,
    Mods,
    ModInstall { name: String, bytes_b64: String },
    ModSwitch { name: String, on: bool },
    ModRemove { name: String },
    AutoStop { enabled: bool, after_secs: u64 },
}

pub struct Control {
    pub server: Arc<Server>,
    pub saves: Folder,
    next_save: AtomicU64,
    pub auto: Mutex<AutoStop>,
    watch: Mutex<Watch>,
    // the owner's word: run, or stay stopped
    pub want: Mutex<bool>,
    lock: Mutex<()>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Control {
    pub fn new(server: Arc<Server>, saves: Folder) -> Control {
        let last = saves.top().unwrap_or_default().iter().filter_map(|d| d.parse::<u64>().ok()).max().unwrap_or(0);
        Control {
            server,
            saves,
            next_save: AtomicU64::new(last + 1),
            auto: Mutex::new(AutoStop::default()),
            watch: Mutex::new(Watch::started(now())),
            want: Mutex::new(true),
            lock: Mutex::new(()),
        }
    }

    fn rcon(&self) -> Option<Rcon> {
        let r = self.server.spec.game.rcon.as_ref()?;
        let pw = r.password_var.as_ref().and_then(|v| self.server.spec.env.get(v))?;
        Rcon::connect(([127, 0, 0, 1], r.port).into(), pw, Duration::from_secs(5)).ok()
    }

    /// One of the game's commands: over RCON when the game has it, with its
    /// answer; else down its console, the answer being what it prints next.
    pub fn game_command(&self, line: &str) -> Result<String, String> {
        if line.chars().any(char::is_control) || line.len() > 1000 {
            return Err("a command is one line".into());
        }
        if let Some(mut r) = self.rcon() {
            return r.command(line).map_err(|e| e.to_string());
        }
        let at = self.server.console.next();
        self.server.send(line)?;
        std::thread::sleep(Duration::from_millis(1500));
        Ok(self.server.console.since(at).0.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n"))
    }

    pub fn players(&self) -> Option<Vec<String>> {
        let list = self.server.spec.game.commands.list.clone()?;
        let answer = self.game_command(&list).ok()?;
        players::parse(&self.server.spec.game, &answer)
    }

    fn templated(&self, which: Option<&String>, name: Option<&str>, text: Option<&str>) -> Result<String, String> {
        let t = which.ok_or("this game has no such command")?;
        let line = players::fill(t, name, text).ok_or("not a name or text a command can carry")?;
        self.game_command(&line)
    }

    /// Ask the game to save, wait for it, then copy the world out.
    pub fn save(&self) -> Result<Value, String> {
        let _one = self.lock.lock().unwrap();
        let running = self.server.status() == Status::Running;
        if running {
            let c = &self.server.spec.game.commands;
            if let Some(cmd) = &c.save {
                self.server.mark(Status::Saving);
                let at = self.server.console.next();
                let r = self.game_command(cmd);
                if let (Ok(_), Some(done)) = (&r, &c.saved) {
                    self.server.console.wait_for(at, done, Duration::from_secs(60));
                }
                self.server.mark(Status::Running);
                r?;
            }
        }
        let n = self.next_save.fetch_add(1, Ordering::SeqCst);
        let (n, files) = world::save(&self.server.spec.game, &self.server.folder, &self.saves, n).map_err(|e| e.to_string())?;
        Ok(json!({"save": n, "files": files}))
    }

    fn mods_of(&self) -> Result<&commonty_games_core::catalogue::Mods, String> {
        self.server.spec.game.mods.as_ref().ok_or_else(|| "this game takes no mods".to_string())
    }

    pub fn handle(&self, req: Request) -> Result<Value, String> {
        let s = &self.server;
        let game = &s.spec.game;
        let io = |e: std::io::Error| e.to_string();
        Ok(match req {
            Request::Status => json!({"status": s.status(), "want_running": *self.want.lock().unwrap()}),
            Request::Console { after } => {
                let (lines, next) = s.console.since(after);
                json!({"lines": lines, "next": next})
            }
            Request::Command { line } => json!({"answer": self.game_command(&line)?}),
            Request::Players => json!({"players": self.players()}),
            Request::Kick { name } => json!({"answer": self.templated(game.commands.kick.as_ref(), Some(&name), None)?}),
            Request::Ban { name } => json!({"answer": self.templated(game.commands.ban.as_ref(), Some(&name), None)?}),
            Request::Say { text } => json!({"answer": self.templated(game.commands.say.as_ref(), None, Some(&text))?}),
            Request::Whitelist { names } => {
                let w = game.whitelist.as_ref().ok_or("this game has no whitelist")?;
                self.game_command(&w.on)?;
                for n in &names {
                    self.templated(Some(&w.add), Some(n), None)?;
                }
                json!({"added": names.len()})
            }
            Request::Save => self.save()?,
            Request::Saves => json!({"saves": self.saves.top().map_err(io)?}),
            Request::Restore { save } => {
                if s.status() != Status::Stopped {
                    return Err("stop the server before putting a save back".into());
                }
                json!({"files": world::restore(game, &s.folder, &self.saves, save).map_err(io)?})
            }
            Request::Stop => {
                *self.want.lock().unwrap() = false;
                let _ = self.save();
                s.stop();
                json!({"status": s.status()})
            }
            Request::Start => {
                *self.want.lock().unwrap() = true;
                json!({"status": s.status()})
            }
            Request::Mods => json!({"mods": mods::list(&s.folder, self.mods_of()?).map_err(io)?}),
            Request::ModInstall { name, bytes_b64 } => {
                let bytes = base64_decode(&bytes_b64).ok_or("not base64")?;
                json!({"installed": mods::install(&s.folder, self.mods_of()?, &name, &bytes).map_err(io)?, "restart": true})
            }
            Request::ModSwitch { name, on } => {
                mods::switch(&s.folder, self.mods_of()?, &name, on).map_err(io)?;
                json!({"restart": true})
            }
            Request::ModRemove { name } => {
                mods::remove(&s.folder, self.mods_of()?, &name).map_err(io)?;
                json!({"restart": true})
            }
            Request::AutoStop { enabled, after_secs } => {
                *self.auto.lock().unwrap() = AutoStop { enabled, after_secs: after_secs.max(60) };
                json!({"ok": true})
            }
        })
    }

    /// One look at the player count; true when the server should save and stop.
    pub fn idle_look(&self) -> bool {
        if self.server.status() != Status::Running {
            return false;
        }
        let n = self.players().map(|p| p.len() as u32);
        let rule = *self.auto.lock().unwrap();
        self.watch.lock().unwrap().look(now(), n, rule) == Decision::SaveAndStop
    }

    /// The server's life: run while wanted, retry a few times, save on a period.
    pub fn run(self: &Arc<Self>, save_every: Duration) {
        let mut last_save = std::time::Instant::now();
        loop {
            if !*self.want.lock().unwrap() || matches!(self.server.status(), Status::Failed { .. }) {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            // started only when its process is not up: a save or a stop
            // in progress changes the status, not the game
            if !self.server.up() {
                let up = self.server.install().and_then(|_| {
                    self.server.configure();
                    self.server.start(Duration::from_secs(30 * 60))
                });
                match up {
                    Ok(()) => *self.watch.lock().unwrap() = Watch::started(now()),
                    Err(why) => {
                        self.server.stop();
                        if self.server.failed_try(&why) {
                            std::thread::sleep(Duration::from_secs(15));
                        }
                        continue;
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(5));
            if let Some(code) = self.server.exited() {
                if !self.server.stopping() {
                    self.server.failed_try(&format!("the game exited ({code})"));
                    self.server.mark(Status::Stopped);
                }
                continue;
            }
            if last_save.elapsed() >= save_every {
                last_save = std::time::Instant::now();
                if let Err(e) = self.save() {
                    self.server.console.push(&format!("== the save failed: {e}"));
                }
            }
            if self.idle_look() {
                self.server.console.push("== nobody on: saving and stopping");
                let _ = self.handle(Request::Stop);
                self.server.mark(Status::Stopped);
            }
        }
    }
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Layout, Server, Spec};
    use commonty_games_core::catalogue::bundled;

    fn control(dir: &std::path::Path, rcon_port: Option<u16>) -> Arc<Control> {
        let mut game = bundled().game("minecraft").unwrap().clone();
        game.recipe.install = "mkdir -p world; echo v1 > world/level.dat".into();
        game.recipe.startup = "echo Done; while read l; do case \"$l\" in 'save-all flush') echo 'Saved the game';; list) echo 'There are 1 of a max of 20 players online: sam';; stop) exit 0;; *) echo \"? $l\";; esac; done".into();
        game.recipe.ready = Some("Done".into());
        game.recipe.files = json!({});
        game.ports.insert("SERVER_PORT".into(), 0);
        let mut env = commonty_games_core::settings::Env::new();
        env.insert("SERVER_PORT".into(), "0".into());
        match rcon_port {
            Some(p) => {
                game.rcon.as_mut().unwrap().port = p;
                game.rcon.as_mut().unwrap().enable = None;
                env.insert("RCON_PASSWORD".into(), "pw".into());
            }
            None => game.rcon = None,
        }
        let spec = Spec { game, env, update_on_start: false, memory_mib: 1024 };
        let layout = Layout { state: dir.join("state"), server: dir.join("server"), wrap: vec![], xvfb: None };
        let server = Arc::new(Server::new(spec, layout).unwrap());
        Arc::new(Control::new(server, Folder::open(&dir.join("saves")).unwrap()))
    }

    #[test]
    fn a_servers_day_through_its_console() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        let runner = c.clone();
        std::thread::spawn(move || runner.run(Duration::from_secs(3600)));
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.server.status() != Status::Running {
            assert!(std::time::Instant::now() < deadline, "{:?}", c.server.status());
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(c.players().unwrap(), ["sam"]);
        // saves while the life loop looks: still one game, never a second copy
        for _ in 0..3 {
            c.handle(Request::Save).unwrap();
        }
        std::thread::sleep(Duration::from_secs(6));
        assert_eq!(c.server.console.since(0).0.iter().filter(|(_, l)| l == "== starting").count(), 1);
        let saved = c.handle(Request::Save).unwrap();
        assert_eq!(saved["files"], 1);
        assert!(c.handle(Request::Kick { name: "sam\nop me".into() }).is_err());
        let r = c.handle(Request::Command { line: "hello".into() }).unwrap();
        assert!(r["answer"].as_str().unwrap().contains("? hello"));
        c.handle(Request::Stop).unwrap();
        assert_eq!(c.server.status(), Status::Stopped);
        std::fs::write(tmp.path().join("server/world/level.dat"), "v2").unwrap();
        c.handle(Request::Restore { save: saved["save"].as_u64().unwrap() }).unwrap();
        assert_eq!(std::fs::read_to_string(tmp.path().join("server/world/level.dat")).unwrap(), "v1\n");
    }

    #[test]
    fn commands_go_over_rcon_when_the_game_has_it() {
        let addr = crate::rcon::fake::serve("pw", |c| if c == "list" { "There are 2 of a max of 5 players online: a, b".into() } else { format!("ran {c}") });
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), Some(addr.port()));
        assert_eq!(c.players().unwrap(), ["a", "b"]);
        assert_eq!(c.handle(Request::Ban { name: "a".into() }).unwrap()["answer"], "ran ban a");
    }

    #[test]
    fn base64() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGk").unwrap(), b"hi");
        assert!(base64_decode("a$").is_none());
    }
}
