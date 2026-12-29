//! What the host asks of the runner, one JSON request a line on its control
//! socket or the VM's game channel (serve.rs), and the server's life between
//! asks: install, configure, start, retry, back the world up on a period,
//! stop when empty (asleep, for the box to stop the VM). Who may ask what is
//! decided by the host from the server's record (commonty-games-core's
//! access); the socket and the channel are the host's alone.
use crate::confined::Folder;
use crate::game::Server;
use crate::rcon::Rcon;
use crate::query::{self, Online};
use crate::{exchange, mods, players, world};
use commonty_games_core::idle::{AutoStop, Decision, Watch};
use commonty_games_core::spec::Purpose;
use commonty_games_core::state::Status;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{Read, Seek, Write};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Request {
    // the box's, once a boot: taken by serve.rs before anything else
    Spec { spec: Box<crate::game::Spec> },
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
    // one of any size, a piece at a time; the last says the whole's sha256
    ModWrite { name: String, offset: u64, bytes_b64: String, end: bool, #[serde(default)] sha256: String, #[serde(default)] replace: bool, #[serde(default)] over: bool, #[serde(default)] instead: Vec<String> },
    // what each is, by its file: a runner that answers takes `instead`
    // one the game fetches itself, by its id at the catalogue's site; `names`
    // as its page says it goes by in the game. Not `id`: that is the request's own
    ModId { #[serde(rename = "mod")] id: String, #[serde(default)] title: String, #[serde(default)] names: Vec<String> },
    ModSums,
    ModSwitch { name: String, on: bool },
    ModRemove { name: String },
    // all of them, in the order the game is to load them
    ModOrder { names: Vec<String> },
    AutoStop { enabled: bool, after_secs: u64 },
    // the saves kept here, read out and put in a piece at a time, and one
    // put back over the world with the server stopped and started again
    Backups,
    BackupRead { save: u64, offset: u64 },
    // the last may say the whole's sha256
    BackupWrite { offset: u64, bytes_b64: String, end: bool, #[serde(default)] sha256: String },
    Rollback { save: u64 },
    // a server from another box: the save that came is its world, read back
    // from the disk; status says when it is whole
    MoveIn { save: u64 },
}

/// How far a server from another box is
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Arrival {
    #[default]
    Installing,
    /// the game is there: its world may be put in
    Ready,
    Putting,
    Whole,
}

/// A piece of a backup's archive, either way
pub const PIECE: u64 = 4 << 20;
const OUT: &str = "out.zip";
const IN: &str = "in.zip";
const MOD: &str = "mod.part";
// how long a game must be up with a world put back before the one it had goes:
// some say they are ready before they have read their world
const HOLDS: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });

pub struct Control {
    pub server: Arc<Server>,
    pub saves: Folder,
    next_save: AtomicU64,
    pub auto: Mutex<AutoStop>,
    watch: Mutex<Watch>,
    // the owner's word: run, or stay stopped
    pub want: Mutex<bool>,
    // auto-stop stopped the game: the box stops the VM, and a join wakes it
    pub asleep: AtomicBool,
    // whether its query has counted a player since the game came up
    counts: AtomicBool,
    lock: Mutex<()>,
    // the backup archives on their way out and in, beside the saves
    transfer: Folder,
    outbox: Mutex<Option<u64>>,
    // why the last backup failed; none since one was made
    failed: Mutex<Option<String>>,
    // why the last roll back did not last; none since one was begun
    moved_back: Mutex<Option<String>>,
    // what the owner was told that backups leave out
    left_out: Mutex<Vec<&'static str>>,
    // one mod comes in at a time
    incoming: Mutex<()>,
    arrival: Mutex<Arrival>,
    // why its world was not whole, until it is put in again
    not_whole: Mutex<String>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A piece added to what has come in of a file so far, which it follows on
fn put_piece(transfer: &Folder, at: &str, what: &str, most: u64, offset: u64, bytes_b64: &str) -> Result<cap_std::fs::File, String> {
    let io = |e: std::io::Error| e.to_string();
    let bytes = base64_decode(bytes_b64).ok_or("not base64")?;
    if bytes.len() as u64 > PIECE {
        return Err("a piece is at most 4 MiB".into());
    }
    let mut f = if offset == 0 { transfer.create(at) } else { transfer.open_file(at, true) }.map_err(|_| format!("put a {what} from its start"))?;
    let have = f.seek(std::io::SeekFrom::End(0)).map_err(io)?;
    if have != offset {
        return Err(format!("the {what} so far is {have} bytes, not {offset}"));
    }
    if have + bytes.len() as u64 > most {
        let _ = transfer.remove(at);
        return Err(format!("a {what} too large to put {}", if what == "mod" { "in" } else { "back" }));
    }
    f.write_all(&bytes).map_err(io)?;
    Ok(f)
}

impl Control {
    pub fn new(server: Arc<Server>, saves: Folder) -> std::io::Result<Control> {
        let last = saves.top().unwrap_or_default().iter().filter_map(|d| d.parse::<u64>().ok()).max().unwrap_or(0);
        let transfer = Folder::open(&server.layout.state.join("transfer"))?;
        let _ = transfer.remove(OUT);
        let _ = transfer.remove(IN);
        let auto = server.spec.auto_stop;
        let play = server.spec.purpose == Purpose::Play;
        if server.spec.purpose == Purpose::Leave {
            server.mark(Status::Stopped);
        }
        Ok(Control {
            server,
            saves,
            next_save: AtomicU64::new(last + 1),
            auto: Mutex::new(AutoStop { after_secs: auto.after_secs.max(60), ..auto }),
            watch: Mutex::new(Watch::started(now())),
            // a server between two boxes has its game kept off
            want: Mutex::new(play),
            asleep: AtomicBool::new(false),
            counts: AtomicBool::new(false),
            lock: Mutex::new(()),
            transfer,
            outbox: Mutex::new(None),
            failed: Mutex::new(None),
            moved_back: Mutex::new(None),
            left_out: Mutex::new(vec![]),
            incoming: Mutex::new(()),
            arrival: Mutex::new(Arrival::default()),
            not_whole: Mutex::new(String::new()),
        })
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
        if let Some(r) = self.server.web_command(line) {
            return r;
        }
        if let Some(mut r) = self.rcon() {
            return r.command(line).map_err(|e| e.to_string());
        }
        let at = self.server.console.next();
        self.server.send(line)?;
        std::thread::sleep(Duration::from_millis(1500));
        Ok(self.server.console.since(at).0.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n"))
    }

    /// Who is on: by the game's own list, else by the query Steam games
    /// answer; None where it tells neither way
    pub fn players(&self) -> Option<Online> {
        self.who().map(|w| w.0)
    }

    // and whether it was the game's own list that said it
    fn who(&self) -> Option<(Online, bool)> {
        let game = &self.server.spec.game;
        if let Some(list) = &game.commands.list {
            if let Some(names) = self.game_command(list).ok().and_then(|a| players::parse(game, &a)) {
                return Some((Online { on: names.len() as u32, names }, true));
            }
        }
        query::ports(game, &self.server.spec.env).into_iter().find_map(query::ask).map(|o| (o, false))
    }

    fn templated(&self, which: Option<&String>, name: Option<&str>, text: Option<&str>) -> Result<String, String> {
        let t = which.ok_or("this game has no such command")?;
        let line = players::fill(t, name, text).ok_or("not a name or text a command can carry")?;
        self.game_command(&line)
    }

    /// Ask the game to save, wait for it, then copy the world out.
    pub fn save(&self) -> Result<Value, String> {
        let running = self.server.status() == Status::Running;
        let r = self.saved(running);
        match &r {
            Ok(_) => *self.failed.lock().unwrap() = None,
            // of a game that is not up there may be no world yet
            Err(e) if running => {
                self.server.console.push(&format!("== the save failed: {e}"));
                *self.failed.lock().unwrap() = Some(e.clone());
            }
            Err(_) => {}
        }
        r
    }

    fn saved(&self, running: bool) -> Result<Value, String> {
        let _one = self.lock.lock().unwrap();
        if let Some(open) = exchange::open(&self.server.folder).map_err(|e| e.to_string())? {
            if running {
                self.settle().map_err(|e| e.to_string())?;
            } else if open.whole {
                // no game has run with it: the server's world is that save,
                // and no save goes before the world aside does
                let files = world::backups(&self.server.spec.game, &self.saves).map_err(|e| e.to_string())?.iter().find(|b| b.save == open.save).map_or(0, |b| b.files);
                return Ok(json!({"save": open.save, "files": files}));
            } else {
                return Err("the world from before a roll back is not back yet".into());
            }
        }
        if running {
            let c = &self.server.spec.game.commands;
            if let Some(cmd) = &c.save {
                self.server.mark(Status::BackingUp);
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
        let game = &self.server.spec.game;
        // room first: a game that saves on a full disk could break its world
        if let Some(same) = world::make_room(game, &self.server.folder, &self.saves, None).map_err(|e| e.to_string())? {
            return Ok(json!({"save": same.0, "files": same.1}));
        }
        let (n, files) = world::save(game, &self.server.folder, &self.saves, n).map_err(|e| e.to_string())?;
        let n = world::once(game, &self.saves, n).map_err(|e| e.to_string())?;
        world::prune(game, &self.saves, None).map_err(|e| e.to_string())?;
        // said when it changes, not at every backup; the backup is made
        let left = world::left_out(game, &self.server.folder).unwrap_or_default();
        let mut said = self.left_out.lock().unwrap();
        if *said != left && !left.is_empty() {
            self.server.console.push(&format!("== backups leave out these folders: {}", left.join(", ")));
        }
        *said = left;
        Ok(json!({"save": n, "files": files}))
    }

    /// The game stopped, its world kept as a save, save n put in its place
    /// and the game started again. The world it had lies aside until the game
    /// has started with the other (`run`)
    fn rollback(&self, n: u64) -> Result<Value, String> {
        world::can_restore(&self.server.spec.game, &self.server.spec.env, &self.saves, n).map_err(|e| e.to_string())?;
        *self.want.lock().unwrap() = false;
        let r = self.put_in(n);
        // one that failed left the world it had: it plays on
        self.asleep.store(false, Ordering::SeqCst);
        *self.want.lock().unwrap() = true;
        r
    }

    fn put_in(&self, n: u64) -> Result<Value, String> {
        let (game, folder) = (&self.server.spec.game, &self.server.folder);
        let io = |e: std::io::Error| e.to_string();
        let _one = self.lock.lock().unwrap();
        self.server.stop();
        *self.moved_back.lock().unwrap() = None;
        // one that no game has started with yet gives way to the world before it
        exchange::undo(folder).map_err(io)?;
        let next = self.next_save.fetch_add(1, Ordering::SeqCst);
        let before = world::keep_present(game, folder, &self.saves, n, next).map_err(io)?;
        let r = world::put_in(game, &self.server.spec.env, folder, &self.saves, n, false).map_err(io)?;
        if !r.aside.is_empty() {
            self.server.console.push(&format!("== what this server had of its own is kept in {}", r.aside.join(", ")));
        }
        Ok(json!({"before": before, "files": r.files}))
    }

    /// The game has started with the world put back: the one before it goes,
    /// which a save holds
    fn settle(&self) -> std::io::Result<()> {
        let Some(open) = exchange::open(&self.server.folder)? else { return Ok(()) };
        exchange::settle(&self.server.folder)?;
        world::prune(&self.server.spec.game, &self.saves, Some(open.save))
    }

    /// The game did not start with the world put back: the one before it is
    /// moved back, to be started. False if there is none
    fn move_back(&self, why: &str) -> bool {
        let _one = self.lock.lock().unwrap();
        // the owner stopped it, or rolls back once more
        if !*self.want.lock().unwrap() {
            return false;
        }
        match exchange::undo(&self.server.folder) {
            Ok(false) => false,
            Ok(true) => {
                self.server.console.push(&format!("== {why}"));
                let said = format!("the game did not start with that world ({why}), so the one before it is back");
                self.server.console.push(&format!("== {said}"));
                *self.moved_back.lock().unwrap() = Some(said);
                self.server.mark(Status::Stopped);
                true
            }
            Err(e) => {
                self.server.console.push(&format!("== the world from before the roll back is not back: {e}"));
                false
            }
        }
    }

    /// A piece of save n's archive from `offset`; the archive is made when
    /// the first piece is asked for.
    fn backup_read(&self, n: u64, offset: u64) -> Result<Value, String> {
        let io = |e: std::io::Error| e.to_string();
        let mut out = self.outbox.lock().unwrap();
        if offset == 0 || *out != Some(n) {
            if offset != 0 {
                return Err("read a backup from its start".into());
            }
            *out = None;
            let f = self.transfer.create(OUT).map_err(io)?;
            world::archive(&self.server.spec.game, &self.saves, n, f).map_err(io)?;
            *out = Some(n);
        }
        let mut f = self.transfer.open_file(OUT, false).map_err(io)?;
        let total = f.seek(std::io::SeekFrom::End(0)).map_err(io)?;
        if offset > total {
            return Err("past the backup's end".into());
        }
        f.seek(std::io::SeekFrom::Start(offset)).map_err(io)?;
        let mut piece = Vec::new();
        f.take(PIECE).read_to_end(&mut piece).map_err(io)?;
        let end = offset + piece.len() as u64 >= total;
        if end {
            *out = None;
            let _ = self.transfer.remove(OUT);
        }
        Ok(json!({"save": n, "offset": offset, "total": total, "bytes_b64": base64_encode(&piece), "end": end}))
    }

    /// A piece of an archive coming in at `offset`; the last one makes it a
    /// new save, to roll back to.
    fn backup_write(&self, offset: u64, bytes_b64: &str, end: bool, sha256: &str) -> Result<Value, String> {
        let io = |e: std::io::Error| e.to_string();
        let mut f = put_piece(&self.transfer, IN, "backup", world::ARCHIVE_MAX, offset, bytes_b64)?;
        if !end {
            return Ok(json!({"offset": f.seek(std::io::SeekFrom::End(0)).map_err(io)?}));
        }
        if !sha256.is_empty() {
            let mut sum = Sha256::new();
            f.rewind().and_then(|()| std::io::copy(&mut f, &mut sum)).map_err(io)?;
            let got: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if !got.eq_ignore_ascii_case(sha256) {
                let _ = self.transfer.remove(IN);
                return Err("the backup did not come whole: its hash is another".into());
            }
        }
        f.rewind().map_err(io)?;
        let _one = self.lock.lock().unwrap();
        let n = self.next_save.fetch_add(1, Ordering::SeqCst);
        let put = world::put(&self.server.spec.game, &self.saves, n, f);
        let _ = self.transfer.remove(IN);
        let files = put.map_err(io)?;
        Ok(json!({"save": n, "files": files}))
    }

    /// A piece of a mod coming in at `offset`; the last one, with the whole's
    /// sha256, puts it in the mod folder. `replace`: one added here, and one
    /// a person laid there themselves
    fn mod_write(&self, name: &str, offset: u64, bytes_b64: &str, sha256: Option<&str>, replace: (bool, bool), instead: &[String]) -> Result<Value, String> {
        let io = |e: std::io::Error| e.to_string();
        let m = self.mods_of()?;
        let _one = self.incoming.lock().unwrap();
        let mut f = put_piece(&self.transfer, MOD, "mod", mods::MAX_FILE, offset, bytes_b64)?;
        let Some(want) = sha256 else {
            return Ok(json!({"offset": f.seek(std::io::SeekFrom::End(0)).map_err(io)?}));
        };
        let put = (|| {
            let mut sum = Sha256::new();
            f.rewind().and_then(|()| std::io::copy(&mut f, &mut sum)).map_err(io)?;
            let got: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if !got.eq_ignore_ascii_case(want) {
                return Err("the mod did not come whole: its hash is another".to_string());
            }
            f.rewind().map_err(io)?;
            mods::install_instead(&self.server.folder, m, name, f, replace, instead).map_err(io)
        })();
        let _ = self.transfer.remove(MOD);
        let put = put?;
        Ok(json!({"installed": put.installed, "left_out": put.left_out, "restart": true}))
    }

    fn mods_of(&self) -> Result<&commonty_games_core::catalogue::Mods, String> {
        self.server.spec.game.mods.as_ref().ok_or_else(|| "this game takes no mods".to_string())
    }

    /// The world that came put in and read back from the disk
    fn move_in(self: &Arc<Self>, n: u64) -> Result<Value, String> {
        if self.server.spec.purpose != Purpose::Arrive {
            return Err("this server did not come from another box".into());
        }
        {
            let mut a = self.arrival.lock().unwrap();
            match *a {
                Arrival::Installing => return Err("the game is not installed yet".into()),
                Arrival::Putting | Arrival::Whole => return Ok(json!({"arrival": *a})),
                Arrival::Ready => *a = Arrival::Putting,
            }
        }
        self.not_whole.lock().unwrap().clear();
        let me = self.clone();
        std::thread::spawn(move || {
            let _one = me.lock.lock().unwrap();
            let put = world::restore_whole(&me.server.spec.game, &me.server.spec.env, &me.server.folder, &me.saves, n);
            // its folders and names too
            unsafe { libc::sync() };
            *me.arrival.lock().unwrap() = match put {
                Ok(files) => {
                    me.server.console.push(&format!("== the world is here: {files} files, each read back"));
                    Arrival::Whole
                }
                Err(e) => {
                    me.server.console.push(&format!("== the world is not whole: {e}"));
                    *me.not_whole.lock().unwrap() = e.to_string();
                    Arrival::Ready
                }
            };
        });
        Ok(json!({"arrival": Arrival::Putting}))
    }

    /// A server from another box: its game installed, and nothing run
    fn arrive(&self) {
        loop {
            match self.server.install() {
                Ok(()) => break,
                Err(why) => {
                    if !self.server.failed_try(&why) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(15));
                }
            }
        }
        self.server.configure();
        self.server.mark(Status::Stopped);
        *self.arrival.lock().unwrap() = Arrival::Ready;
    }

    pub fn handle(self: &Arc<Self>, req: Request) -> Result<Value, String> {
        let s = &self.server;
        if s.spec.purpose != Purpose::Play && matches!(req, Request::Start | Request::Rollback { .. } | Request::Restore { .. }) {
            return Err("that server is moving to another box".into());
        }
        let game = &s.spec.game;
        let io = |e: std::io::Error| e.to_string();
        Ok(match req {
            Request::Spec { .. } => json!({"held": true}),
            Request::Status => {
                let mut v = json!({"spec": true, "status": s.status(), "want_running": *self.want.lock().unwrap(),
                    "asleep": self.asleep.load(Ordering::SeqCst)});
                if s.spec.purpose == Purpose::Arrive {
                    v["arrival"] = json!(*self.arrival.lock().unwrap());
                    v["notWhole"] = json!(*self.not_whole.lock().unwrap());
                }
                v
            }
            Request::MoveIn { save } => self.move_in(save)?,
            Request::Console { after } => {
                let (lines, next) = s.console.since(after);
                json!({"lines": lines, "next": next})
            }
            Request::Command { line } => json!({"answer": self.game_command(&line)?}),
            Request::Players => {
                let p = self.players();
                json!({"players": p.as_ref().map(|p| &p.names), "on": p.as_ref().map(|p| p.on)})
            }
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
            Request::Backups => json!({"backups": world::handed_out(game, &self.saves).map_err(io)?, "failed": *self.failed.lock().unwrap(), "moved_back": *self.moved_back.lock().unwrap()}),
            Request::BackupRead { save, offset } => self.backup_read(save, offset)?,
            Request::BackupWrite { offset, bytes_b64, end, sha256 } => self.backup_write(offset, &bytes_b64, end, &sha256)?,
            Request::Rollback { save } => self.rollback(save)?,
            Request::Restore { save } => {
                if s.status() != Status::Stopped {
                    return Err("stop the server before putting a save back".into());
                }
                json!({"files": self.put_in(save)?["files"]})
            }
            Request::Stop => {
                *self.want.lock().unwrap() = false;
                self.asleep.store(false, Ordering::SeqCst);
                let _ = self.save();
                let itself = s.stop();
                json!({"status": s.status(), "itself": itself})
            }
            Request::Start => {
                s.try_anew();
                *self.want.lock().unwrap() = true;
                self.asleep.store(false, Ordering::SeqCst);
                json!({"status": s.status()})
            }
            // `pieces`: it takes mods with mod-write; `files`: as the
            // catalogue says they lie, those a person puts in too; `ids`: mod-id
            Request::Mods => json!({"mods": mods::list(&s.folder, self.mods_of()?).map_err(io)?, "build": mods::build(&s.folder, self.mods_of()?), "pieces": true, "files": true, "updates": true, "ids": true}),
            Request::ModWrite { name, offset, bytes_b64, end, sha256, replace, over, instead } => self.mod_write(&name, offset, &bytes_b64, end.then_some(sha256.as_str()), (replace, over), &instead)?,
            Request::ModSums => json!({"sums": mods::sums(&s.folder, self.mods_of()?).map_err(io)?}),
            Request::ModInstall { name, bytes_b64 } => {
                let bytes = base64_decode(&bytes_b64).ok_or("not base64")?;
                let _one = self.incoming.lock().unwrap();
                let put = mods::install(&s.folder, self.mods_of()?, &name, &bytes).map_err(io)?;
                json!({"installed": put.installed.first(), "restart": true})
            }
            Request::ModId { id, title, names } => {
                let _one = self.incoming.lock().unwrap();
                let by_id = self.mods_of()?.ids.as_ref().ok_or("this game's mods are not added by id")?;
                crate::ids::add(&s.folder, by_id, &id, &title, &names).map_err(io)?;
                json!({"restart": true})
            }
            Request::ModSwitch { name, on } => {
                let _one = self.incoming.lock().unwrap();
                mods::switch(&s.folder, self.mods_of()?, &name, on).map_err(io)?;
                json!({"restart": true})
            }
            Request::ModRemove { name } => {
                let _one = self.incoming.lock().unwrap();
                mods::remove(&s.folder, self.mods_of()?, &name).map_err(io)?;
                json!({"restart": true})
            }
            Request::ModOrder { names } => {
                let _one = self.incoming.lock().unwrap();
                mods::order(&s.folder, self.mods_of()?, &names).map_err(io)?;
                json!({"restart": true})
            }
            Request::AutoStop { enabled, after_secs } => {
                *self.auto.lock().unwrap() = AutoStop { enabled, after_secs: after_secs.max(60) };
                json!({"ok": true})
            }
        })
    }

    /// The VM goes off: the game ends its own way first. No backup is made:
    /// there are 90 seconds for all of it, and the world is on the disk
    pub fn off(&self) {
        *self.want.lock().unwrap() = false;
        self.server.stop();
    }

    /// One look at the player count; true when the server should save and stop.
    pub fn idle_look(&self) -> bool {
        if self.server.status() != Status::Running {
            return false;
        }
        // a query's nobody counts once it has counted somebody since the game
        // came up: some games answer it and always say none
        let who = self.who();
        if who.as_ref().is_some_and(|w| w.0.on > 0) {
            self.counts.store(true, Ordering::SeqCst);
        }
        let n = who.filter(|(o, listed)| o.on > 0 || *listed || self.counts.load(Ordering::SeqCst)).map(|w| w.0.on);
        let rule = *self.auto.lock().unwrap();
        self.watch.lock().unwrap().look(now(), n, rule) == Decision::BackUpAndStop
    }

    /// The server's life: run while wanted, retry a few times, save on a period.
    pub fn run(self: &Arc<Self>, save_every: Duration) {
        match self.server.spec.purpose {
            Purpose::Play => {}
            Purpose::Arrive => return self.arrive(),
            Purpose::Leave => return,
        }
        let mut last_save = std::time::Instant::now();
        let mut started = std::time::Instant::now();
        loop {
            if !*self.want.lock().unwrap() || matches!(self.server.status(), Status::Failed { .. }) {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            // started only when its process is not up: a save or a stop
            // in progress changes the status, not the game
            if !self.server.up() {
                let up = self.server.install().and_then(|_| {
                    let ready = {
                        // never while a world is being put in
                        let _one = self.lock.lock().unwrap();
                        if !*self.want.lock().unwrap() {
                            return Ok(false);
                        }
                        self.server.configure();
                        self.server.launch()?
                    };
                    self.server.wait_ready(&ready, Duration::from_secs(30 * 60)).map(|()| true)
                });
                match up {
                    // stopped while it installed
                    Ok(false) => {
                        self.server.mark(Status::Stopped);
                        continue;
                    }
                    Ok(true) => {
                        started = std::time::Instant::now();
                        self.counts.store(false, Ordering::SeqCst);
                        *self.watch.lock().unwrap() = Watch::started(now());
                    }
                    Err(why) => {
                        self.server.stop();
                        if self.move_back(&why) {
                            continue;
                        }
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
                    if self.move_back(&format!("the game exited ({code})")) {
                        continue;
                    }
                    self.server.failed_try(&format!("the game exited ({code})"));
                    self.server.mark(Status::Stopped);
                }
                continue;
            }
            if started.elapsed() >= HOLDS {
                let _one = self.lock.lock().unwrap();
                // stopped or rolled back meanwhile, it proves nothing
                if self.server.up() && *self.want.lock().unwrap() {
                    if let Err(e) = self.settle() {
                        self.server.console.push(&format!("== the world from before the roll back stays aside: {e}"));
                    }
                }
            }
            if last_save.elapsed() >= save_every {
                last_save = std::time::Instant::now();
                let _ = self.save();
            }
            if self.idle_look() {
                self.server.console.push("== nobody on: saving and stopping");
                let _ = self.handle(Request::Stop);
                self.server.mark(Status::Stopped);
                self.asleep.store(true, Ordering::SeqCst);
            }
        }
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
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
        control_with(dir, rcon_port, "There are 1 of a max of 20 players online: sam")
    }

    fn control_with(dir: &std::path::Path, rcon_port: Option<u16>, list: &str) -> Arc<Control> {
        control_of(dir, rcon_port, list, |_| {})
    }

    fn control_of(dir: &std::path::Path, rcon_port: Option<u16>, list: &str, change: impl FnOnce(&mut commonty_games_core::catalogue::Game)) -> Arc<Control> {
        let mut game = bundled().game("minecraft").unwrap().clone();
        game.recipe.install = "mkdir -p world; echo v1 > world/level.dat".into();
        game.recipe.startup = format!("echo Done; while read l; do case \"$l\" in 'save-all flush') echo 'Saved the game';; list) echo '{list}';; stop) exit 0;; *) echo \"? $l\";; esac; done");
        game.recipe.ready = Some("Done".into());
        game.recipe.files = json!({});
        game.mods = bundled().game("satisfactory").unwrap().mods.clone();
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
        change(&mut game);
        let spec = Spec { game, env, update_on_start: false, memory_mib: 1024, auto_stop: Default::default(), backup_every_secs: 3600, purpose: Default::default() };
        let layout = Layout { state: dir.join("state"), server: dir.join("server"), wrap: vec![], xvfb: None };
        let server = Arc::new(Server::new(spec, layout).unwrap());
        Arc::new(Control::new(server, Folder::open(&dir.join("saves")).unwrap()).unwrap())
    }

    #[test]
    fn a_mod_comes_in_pieces_and_goes_in_only_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in [("SML.uplugin", &br#"{"SemVersion":"3.12.1"}"#[..]), ("Binaries/Linux/libSML.so", b"so")] {
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(bytes).unwrap();
        }
        let file = z.finish().unwrap().into_inner();
        let sum: String = Sha256::digest(&file).iter().map(|b| format!("{b:02x}")).collect();
        let (a, b) = file.split_at(file.len() / 2);
        let put = |offset: usize, bytes: &[u8], end: bool, sha256: &str| {
            c.handle(Request::ModWrite { name: "SML.zip".into(), offset: offset as u64, bytes_b64: base64_encode(bytes), end, sha256: sha256.into(), replace: true, over: false, instead: vec![] })
        };
        let on = || c.handle(Request::Mods).unwrap();
        assert_eq!(on(), json!({"mods": [], "build": null, "pieces": true, "files": true, "ids": true, "updates": true}));
        // the build not known: refused whole, and nothing in the mod folder
        put(0, a, false, "").unwrap();
        assert_eq!(put(a.len(), b, true, &sum).unwrap_err(), mods::NO_BUILD);
        assert!(!tmp.path().join("server/FactoryGame").exists());
        c.server.folder.write("Engine/Binaries/Linux/FactoryServer-Linux-Shipping.version", br#"{"Changelist":520140}"#).unwrap();
        assert!(put(9, b, true, &sum).is_err(), "not from its start");
        put(0, a, false, "").unwrap();
        assert!(put(a.len(), b"another end", true, &sum).unwrap_err().contains("whole"));
        assert_eq!(on()["mods"], json!([]));
        // the pieces of a bad one are gone: it is sent again from its start
        assert!(put(a.len(), b, true, &sum).is_err());
        put(0, a, false, "").unwrap();
        assert_eq!(put(a.len(), b, true, &sum).unwrap()["restart"], true);
        assert_eq!(on()["mods"], json!([{"name": "SML", "on": true, "version": "3.12.1"}]));
        assert!(tmp.path().join("server/FactoryGame/Mods/SML/Binaries/Linux/libSML.so").exists());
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
        assert_eq!(c.players().unwrap().names, ["sam"]);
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

    // the page's Stop stops the game first (app/games): the box then finds
    // nobody to tell, and its order waits for no one
    #[test]
    fn a_stopped_game_has_nobody_on() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        c.handle(Request::Stop).unwrap();
        assert_eq!(c.handle(Request::Players).unwrap()["players"], Value::Null);
    }

    // from another box: the game is installed and never run, and the world is
    // whole only once every file of it was read back
    #[test]
    fn a_server_from_another_box_runs_nothing_until_its_world_is_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = control(tmp.path(), None);
        let (one, dir) = (Arc::get_mut(&mut c).unwrap(), tmp.path().to_path_buf());
        let mut spec = one.server.spec.clone();
        spec.purpose = Purpose::Arrive;
        spec.game.recipe.install = "sleep 1; mkdir -p world; echo made > world/level.dat; echo here > game".into();
        let layout = Layout { state: dir.join("state2"), server: dir.join("server2"), wrap: vec![], xvfb: None };
        let c = Arc::new(Control::new(Arc::new(Server::new(spec, layout).unwrap()), Folder::open(&dir.join("saves2")).unwrap()).unwrap());
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in [("world/level.dat", &b"theirs"[..]), ("world/region/r.0.0.mca", b"region")] {
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(bytes).unwrap();
        }
        let file = z.finish().unwrap().into_inner();
        let sum: String = Sha256::digest(&file).iter().map(|b| format!("{b:02x}")).collect();
        let put = |sha256: &str| c.handle(Request::BackupWrite { offset: 0, bytes_b64: base64_encode(&file), end: true, sha256: sha256.into() });
        assert!(put(&"0".repeat(64)).unwrap_err().contains("whole"));
        let save = put(&sum).unwrap()["save"].as_u64().unwrap();
        assert!(c.handle(Request::MoveIn { save }).unwrap_err().contains("not installed yet"));
        let runner = c.clone();
        std::thread::spawn(move || runner.run(Duration::from_secs(60)));
        let until = |want: &str| {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let st = c.handle(Request::Status).unwrap();
                if st["arrival"] == want {
                    return st;
                }
                assert!(std::time::Instant::now() < deadline, "{st}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        assert_eq!(until("ready")["want_running"], false);
        for req in [Request::Start, Request::Rollback { save }, Request::Restore { save }] {
            assert!(c.handle(req).unwrap_err().contains("moving"));
        }
        // a world that is not here is not whole, and may be put in again
        c.handle(Request::MoveIn { save: save + 9 }).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.handle(Request::Status).unwrap()["notWhole"] == "" {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(50));
        }
        until("ready");
        c.handle(Request::MoveIn { save }).unwrap();
        assert_eq!(until("whole")["notWhole"], "");
        let read = |p: &str| std::fs::read_to_string(dir.join("server2").join(p)).unwrap();
        assert_eq!((read("world/level.dat"), read("world/region/r.0.0.mca"), read("game")), ("theirs".into(), "region".into(), "here\n".into()));
        assert!(!c.server.up() && c.server.console.since(0).0.iter().all(|(_, l)| l != "== starting"));
    }

    #[test]
    fn commands_go_over_rcon_when_the_game_has_it() {
        let addr = crate::rcon::fake::serve("pw", |c| if c == "list" { "There are 2 of a max of 5 players online: a, b".into() } else { format!("ran {c}") });
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), Some(addr.port()));
        assert_eq!(c.players().unwrap().names, ["a", "b"]);
        assert_eq!(c.handle(Request::Ban { name: "a".into() }).unwrap()["answer"], "ran ban a");
    }

    // cut short with the old world taken out and the new one not all in (here
    // a file where the save wants a folder): the copy made first puts it back
    #[test]
    fn a_roll_back_cut_short_keeps_the_world_it_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        let level = tmp.path().join("server/world/level.dat");
        std::fs::create_dir_all(level.parent().unwrap()).unwrap();
        std::fs::write(&level, "v1").unwrap();
        std::fs::write(tmp.path().join("server/blocker"), "a file").unwrap();
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for name in ["world/level.dat", "blocker/inside"] {
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut z, b"v2").unwrap();
        }
        let bytes = z.finish().unwrap().into_inner();
        let put = c.handle(Request::BackupWrite { offset: 0, bytes_b64: base64_encode(&bytes), end: true, sha256: String::new() }).unwrap();
        assert!(c.handle(Request::Rollback { save: put["save"].as_u64().unwrap() }).is_err());
        assert_eq!(std::fs::read_to_string(&level).unwrap(), "v1", "the world it had is back by itself");
        assert_eq!(c.handle(Request::Status).unwrap()["want_running"], true, "and played on");
        let before = c.handle(Request::Backups).unwrap()["backups"].as_array().unwrap().iter().map(|b| b["save"].as_u64().unwrap()).max().unwrap();
        assert!(before > put["save"].as_u64().unwrap());
        c.handle(Request::Restore { save: before }).unwrap();
        assert_eq!(std::fs::read_to_string(&level).unwrap(), "v1");
    }

    #[test]
    fn backups_out_and_in_by_pieces_and_a_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        let runner = c.clone();
        std::thread::spawn(move || runner.run(Duration::from_secs(3600)));
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.server.status() != Status::Running {
            assert!(std::time::Instant::now() < deadline, "{:?}", c.server.status());
            std::thread::sleep(Duration::from_millis(100));
        }
        let first = c.handle(Request::Save).unwrap()["save"].as_u64().unwrap();
        let list = c.handle(Request::Backups).unwrap();
        assert_eq!(list["backups"][0]["save"], first);
        // out, a piece at a time, from the start only
        assert!(c.handle(Request::BackupRead { save: first, offset: 10 }).is_err());
        let mut zip = Vec::new();
        loop {
            let p = c.handle(Request::BackupRead { save: first, offset: zip.len() as u64 }).unwrap();
            zip.extend(base64_decode(p["bytes_b64"].as_str().unwrap()).unwrap());
            if p["end"] == true {
                assert_eq!(p["total"], zip.len());
                break;
            }
        }
        // in, a piece at a time, each where the last ended
        let (a, b) = zip.split_at(zip.len() / 2);
        assert!(c.handle(Request::BackupWrite { offset: 5, bytes_b64: base64_encode(a), end: false, sha256: String::new() }).is_err());
        c.handle(Request::BackupWrite { offset: 0, bytes_b64: base64_encode(a), end: false, sha256: String::new() }).unwrap();
        assert!(c.handle(Request::BackupWrite { offset: 1, bytes_b64: base64_encode(b), end: true, sha256: String::new() }).is_err());
        let put = c.handle(Request::BackupWrite { offset: a.len() as u64, bytes_b64: base64_encode(b), end: true, sha256: String::new() }).unwrap();
        let back = put["save"].as_u64().unwrap();
        assert!(back > first);
        std::fs::write(tmp.path().join("server/world/level.dat"), "v2").unwrap();
        let r = c.handle(Request::Rollback { save: back }).unwrap();
        assert_eq!(std::fs::read_to_string(tmp.path().join("server/world/level.dat")).unwrap(), "v1\n");
        // the world before the rollback was kept, and the game runs again
        assert!(c.handle(Request::Backups).unwrap()["backups"].as_array().unwrap().iter().any(|b| b["save"] == r["before"]));
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.server.status() != Status::Running {
            assert!(std::time::Instant::now() < deadline, "{:?}", c.server.status());
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(c.handle(Request::Rollback { save: 999 }).is_err());
    }

    fn soon(what: &str, is: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(40);
        while !is() {
            assert!(std::time::Instant::now() < deadline, "not in time: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    // the world it had goes only once the game has held with the old one; a
    // game that does not start with it, or falls soon after, gets its own back
    #[test]
    fn the_world_a_roll_back_replaces_goes_only_once_the_game_has_started() {
        for bad in ["", "exit 1", "echo Done; sleep 1; exit 1"] {
            let tmp = tempfile::tempdir().unwrap();
            let c = control_of(tmp.path(), None, "", |g| {
                g.recipe.startup = format!("if grep -q old world/level.dat; then true; {bad}\nfi; {}", g.recipe.startup);
            });
            let level = tmp.path().join("server/world/level.dat");
            std::fs::create_dir_all(level.parent().unwrap()).unwrap();
            std::fs::write(&level, "old").unwrap();
            let old = world::save(&c.server.spec.game, &c.server.folder, &c.saves, 1).unwrap().0;
            c.next_save.store(2, Ordering::SeqCst);
            let runner = c.clone();
            std::fs::write(&level, "now").unwrap();
            c.server.folder.write(".commonty-installed", b"").unwrap();
            std::thread::spawn(move || runner.run(Duration::from_secs(3600)));
            soon("the game runs", || c.server.status() == Status::Running);
            let r = c.handle(Request::Rollback { save: old }).unwrap();
            assert_eq!(std::fs::read_to_string(&level).unwrap(), "old");
            let aside = tmp.path().join("server/.commonty/world-before");
            if bad.is_empty() {
                assert_eq!(std::fs::read_to_string(aside.join("world/level.dat")).unwrap(), "now");
                soon("what lay aside goes", || !aside.exists());
                assert_eq!(std::fs::read_to_string(&level).unwrap(), "old");
                assert!(c.handle(Request::Backups).unwrap()["moved_back"].is_null());
            } else {
                soon("it is moved back", || c.handle(Request::Backups).unwrap()["moved_back"].is_string());
                soon("the game runs again", || c.server.status() == Status::Running);
                assert_eq!(std::fs::read_to_string(&level).unwrap(), "now");
                assert!(!aside.exists());
            }
            let kept = format!("{:012}/world/level.dat", r["before"].as_u64().unwrap());
            assert_eq!(c.saves.read(&kept).unwrap(), b"now", "and it is a save too");
            c.handle(Request::Stop).unwrap();
        }
    }

    // stopped before its game ran with the old world: a save asked for then is
    // that world, nothing goes, and a second roll back starts from the first's
    #[test]
    fn a_roll_back_no_game_has_run_with_stays_open() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        c.server.folder.write("world/level.dat", b"old").unwrap();
        let old = c.handle(Request::Save).unwrap()["save"].as_u64().unwrap();
        c.server.folder.write("world/level.dat", b"now").unwrap();
        c.handle(Request::Rollback { save: old }).unwrap();
        c.handle(Request::Stop).unwrap();
        assert_eq!(c.handle(Request::Save).unwrap(), json!({"save": old, "files": 1}));
        assert!(exchange::open(&c.server.folder).unwrap().is_some_and(|o| o.whole));
        let r = c.handle(Request::Rollback { save: old }).unwrap();
        assert_eq!(c.saves.read(&format!("{:012}/world/level.dat", r["before"].as_u64().unwrap())).unwrap(), b"now");
        assert_eq!(c.server.folder.read("world/level.dat").unwrap(), b"old");
    }

    // a running game whose world is not found: the save fails, on a period,
    // asked for or at a stop, and says so until one is made
    #[test]
    fn a_save_without_the_world_fails_and_is_told() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        let life = c.clone();
        std::thread::spawn(move || life.run(Duration::from_secs(3600)));
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.server.status() != Status::Running {
            assert!(std::time::Instant::now() < deadline, "{:?}", c.server.status());
            std::thread::sleep(Duration::from_millis(100));
        }
        let good = c.handle(Request::Save).unwrap()["save"].as_u64().unwrap();
        assert!(c.handle(Request::Backups).unwrap()["failed"].is_null());
        std::fs::rename(tmp.path().join("server/world"), tmp.path().join("server/elsewhere")).unwrap();
        assert!(c.handle(Request::Save).unwrap_err().contains("no world found in world"));
        let l = c.handle(Request::Backups).unwrap();
        assert!(l["failed"].as_str().unwrap().contains("no world found"), "{l}");
        assert_eq!(l["backups"].as_array().unwrap().last().unwrap()["save"], good, "the good one stays the newest");
        std::fs::rename(tmp.path().join("server/elsewhere"), tmp.path().join("server/world")).unwrap();
        c.handle(Request::Save).unwrap();
        assert!(c.handle(Request::Backups).unwrap()["failed"].is_null());
        // at a stop too, which auto-stop is
        std::fs::rename(tmp.path().join("server/world"), tmp.path().join("server/elsewhere")).unwrap();
        c.handle(Request::Stop).unwrap();
        assert!(c.handle(Request::Backups).unwrap()["failed"].is_string());
        // an empty save of before is refused before the game stops for it
        c.saves.write("000000000900/.complete", b"1700000000").unwrap();
        *c.want.lock().unwrap() = true;
        assert!(c.handle(Request::Rollback { save: 900 }).is_err());
        assert!(*c.want.lock().unwrap());
        // a good one goes back where there is no world to keep first
        assert!(c.handle(Request::Rollback { save: good }).unwrap()["before"].is_null());
        assert_eq!(std::fs::read_to_string(tmp.path().join("server/world/level.dat")).unwrap(), "v1\n");
    }

    // a stop is the running runner's to remember, not the disk's: after its
    // VM boots again (a restart, or Start) the game comes back by itself
    #[test]
    fn a_stopped_game_runs_again_after_the_next_boot() {
        let tmp = tempfile::tempdir().unwrap();
        let before = control(tmp.path(), None);
        before.handle(Request::Stop).unwrap();
        assert_eq!(before.handle(Request::Status).unwrap()["want_running"], false);
        drop(before);
        let c = control(tmp.path(), None);
        assert_eq!(c.handle(Request::Status).unwrap()["want_running"], true);
        let runner = c.clone();
        std::thread::spawn(move || runner.run(Duration::from_secs(3600)));
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.server.status() != Status::Running {
            assert!(std::time::Instant::now() < deadline, "{:?}", c.server.status());
            std::thread::sleep(Duration::from_millis(100));
        }
        c.handle(Request::Stop).unwrap();
    }

    #[test]
    fn auto_stop_says_asleep() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control_with(tmp.path(), None, "There are 0 of a max of 20 players online:");
        assert_eq!(*c.auto.lock().unwrap(), AutoStop::default(), "the spec's rule");
        *c.auto.lock().unwrap() = AutoStop { enabled: true, after_secs: 0 };
        let runner = c.clone();
        std::thread::spawn(move || runner.run(Duration::from_secs(3600)));
        let deadline = std::time::Instant::now() + Duration::from_secs(40);
        while c.handle(Request::Status).unwrap()["asleep"] != true {
            assert!(std::time::Instant::now() < deadline, "{:?}", c.server.status());
            std::thread::sleep(Duration::from_millis(200));
        }
        assert_eq!(c.server.status(), Status::Stopped);
        c.handle(Request::Start).unwrap();
        assert_eq!(c.handle(Request::Status).unwrap()["asleep"], false);
    }

    // one that gave up is started again by Start, with all its tries, and
    // nothing else restarts it
    #[test]
    fn start_tries_a_failed_game_again() {
        let tmp = tempfile::tempdir().unwrap();
        let c = control(tmp.path(), None);
        while c.server.failed_try("the game exited") {}
        assert!(matches!(c.server.status(), Status::Failed { .. }));
        let runner = c.clone();
        std::thread::spawn(move || runner.run(Duration::from_secs(3600)));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(matches!(c.server.status(), Status::Failed { .. }), "by itself it stays so");
        c.handle(Request::Start).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.server.status() != Status::Running {
            assert!(std::time::Instant::now() < deadline, "{:?}", c.server.status());
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(c.server.failed_try("x"), "its tries are counted anew");
        c.handle(Request::Stop).unwrap();
    }

    // a game with no list of its own is counted by its query; one that has only
    // ever said nobody is never stopped for it, one that counted somebody is
    #[test]
    fn a_query_stops_a_server_only_once_it_has_counted_somebody() {
        let said = Arc::new(Mutex::new((0u8, vec![])));
        let port = crate::query::fake::serve(said.clone());
        let tmp = tempfile::tempdir().unwrap();
        let c = control_of(tmp.path(), None, "", |g| {
            g.commands.list = None;
            g.ports.insert("QUERY_PORT".into(), port);
        });
        *c.auto.lock().unwrap() = AutoStop { enabled: true, after_secs: 0 };
        c.server.install().unwrap();
        c.server.start(Duration::from_secs(30)).unwrap();
        assert_eq!(c.handle(Request::Players).unwrap(), json!({ "players": [], "on": 0 }));
        assert!(!c.idle_look(), "it has never counted anybody");
        *said.lock().unwrap() = (2, vec!["ana"]);
        assert_eq!(c.handle(Request::Players).unwrap(), json!({ "players": ["ana"], "on": 2 }));
        assert!(!c.idle_look(), "somebody plays");
        *said.lock().unwrap() = (0, vec![]);
        assert!(c.idle_look(), "they left");
        c.server.stop();
        // nothing answers: not known, never a reason to stop
        let quiet = tempfile::tempdir().unwrap();
        let c = control_of(quiet.path(), None, "", |g| g.commands.list = None);
        assert_eq!(c.handle(Request::Players).unwrap(), json!({ "players": null, "on": null }));
    }

    #[test]
    fn base64() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        for raw in [&b""[..], b"a", b"ab", b"abc", b"\xff\x00\x10\x80"] {
            assert_eq!(base64_decode(&base64_encode(raw)).unwrap(), raw);
        }
        assert_eq!(base64_decode("aGk").unwrap(), b"hi");
        assert!(base64_decode("a$").is_none());
    }
}
