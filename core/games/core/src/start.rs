//! A game's start line as a server runs it. Two things of it are ours: the
//! programs its egg's own container has, and, for a server whose runner is
//! older, a start line that hears a stop itself.
use crate::catalogue::Recipe;

/// Never the game: what runs it, what reads its output, and Wine's own, by
/// the names the kernel gives them
pub const HELPERS: [&str; 22] = [
    "bwrap", "tail", "sed", "grep", "tee", "cat", "sleep", "stty", "rcon", "Xvfb", "xvfb-run", "wineserver", "services.exe",
    "explorer.exe", "winedevice.exe", "plugplay.exe", "svchost.exe", "rpcss.exe", "conhost.exe", "tabtip.exe", "start.exe", "steam.exe",
];
/// What the older runner says instead of an interrupt
const STOP: &str = "commonty-stop";
const RCON: &str = include_str!("start/rcon.py");
const PROGRAMS: &str = include_str!("start/programs.sh");
const HEARD: &str = include_str!("start/heard.sh");

fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn rcon() -> String {
    format!("rcon() {{ python3 -I -c {} \"$@\"; }}\n", quoted(RCON))
}

/// The start line with the programs it calls that are ours
pub fn with_programs(startup: &str) -> String {
    let calls = |p: &str| startup.contains(&format!("{p} "));
    let (ours, line) = (["proton", "xvfb-run", "nc"].iter().any(|p| calls(p)), calls("telnet"));
    match (ours || line, line || calls("rcon")) {
        (false, false) => startup.into(),
        (ours, line) => format!("{}{}{startup}", if line { rcon() } else { String::new() }, if ours { PROGRAMS } else { "" }),
    }
}

/// Whether the start line has its shell see to an interrupt itself
pub fn shell_ends_it(startup: &str) -> bool {
    startup.split("trap ").skip(1).any(|t| t.split([';', '\n']).next().unwrap_or_default().split_whitespace().skip(1).any(|w| matches!(w, "2" | "INT" | "SIGINT")))
}

/// The start line as a script of its own. A last command would take the
/// shell's place, and nobody would wait for a game started in the background:
/// dead, it would count as alive. One told to end beside another (a coproc,
/// which writes to this shell) is waited for
pub fn script(line: &str) -> String {
    let end = if line.contains("coproc ") { "r=$?; if [ $r = 0 ]; then wait; fi; exit $r" } else { "exit $?" };
    format!("{line}\n{end}")
}

/// The word after `flag`, a setting's place in it
fn setting<'a>(startup: &'a str, flag: &str) -> Option<&'a str> {
    let word = startup.split_once(&format!("{flag} "))?.1.split_whitespace().next()?;
    word.trim_matches('"').strip_prefix("{{")?.strip_suffix("}}")
}

/// The start line and stop for a runner before `ending`: the line hears the
/// stop, asks the game, and goes last. The same as they were for a game that
/// reads its own console
pub fn before(r: &Recipe) -> (String, String) {
    let line = with_programs(&r.startup);
    let stop = r.stop.trim();
    let web = r.startup.contains("+rcon.web true").then(|| Some((setting(&r.startup, "+rcon.port")?, setting(&r.startup, "+rcon.password")?))).flatten();
    let interrupt = matches!(stop, "" | "^C" | "^^C");
    // one started beside another ends after its start line does
    if !interrupt && web.is_none() && !r.startup.contains("coproc ") {
        return (line, r.stop.clone());
    }
    let (mut before, pass) = match web {
        Some((port, password)) => (rcon(), format!("rcon -t web -a \"127.0.0.1:${{{port}}}\" -p \"${{{password}}}\" \"$line\" 7<&- 8>&- &")),
        None => (String::new(), "printf '%s\\n' \"$line\" >&8".into()),
    };
    let end = match interrupt {
        // its trap is set for both, and one in the background takes no interrupt
        true if shell_ends_it(&r.startup) => "kill -TERM \"$P\" 2>/dev/null".into(),
        true => "kill -INT $(playing) 2>/dev/null || kill -INT \"$P\" 2>/dev/null".into(),
        false => format!("line={}; {pass}", quoted(stop)),
    };
    let heard = HEARD.replace("@HELPERS@", &HELPERS.join(" | ")).replace("@STOP@", STOP).replace("@END@", &end).replace("@LINE@", &pass);
    before.push_str(&format!("set -- {}\n{heard}", quoted(&script(&line))));
    (before, STOP.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::bundled;

    // every start line stays a shell script, with nothing in it a runner
    // would take for a setting's place
    #[test]
    fn every_games_line_is_a_script_still() {
        let c = bundled();
        let (mut own, mut same) = (vec![], 0);
        for g in &c.games {
            let r = &g.recipe;
            if shell_ends_it(&r.startup) {
                own.push(g.id.as_str());
            }
            let (old, _) = before(r);
            same += usize::from(old == r.startup);
            for line in [with_programs(&r.startup), old] {
                assert_eq!(line.matches("{{").count(), r.startup.matches("{{").count(), "{}", g.id);
                let bash = std::process::Command::new("bash").args(["-n", "-c", &crate::render::startup(&line, &Default::default()).0]).output().unwrap();
                assert!(bash.status.success(), "{}: {}", g.id, String::from_utf8_lossy(&bash.stderr));
            }
        }
        // Core Keeper's and Wreckfest 2's shells see to other signals only
        assert_eq!(own, ["ark-survival-ascended", "ark-survival-evolved"]);
        assert!(same > 40, "{same}");
        assert_eq!(before(&c.game("minecraft").unwrap().recipe).0, c.game("minecraft").unwrap().recipe.startup);
        assert!(before(&c.game("rust").unwrap().recipe).0.contains("-t web -a \"127.0.0.1:${RCON_PORT}\" -p \"${RCON_PASS}\""));
    }
}
