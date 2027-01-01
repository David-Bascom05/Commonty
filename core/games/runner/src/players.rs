//! Who is on: the game's list command's answer read for names, player names
//! checked before they go into a command, and whether the game's port is up.
use commonty_games_core::catalogue::{sayable, Game};

/// A name safe to put in a game's command: letters, digits, space, `_.-`,
/// up to 32, no leading or trailing space. Nothing that ends a line or a
/// quoted argument.
pub fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && !s.starts_with(' ')
        && !s.ends_with(' ')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || " _.-".contains(c))
}

/// A command template filled with a player's name, or text said in chat.
pub fn fill(template: &str, name: Option<&str>, text: Option<&str>) -> Option<String> {
    let mut out = template.to_string();
    if out.contains("{name}") {
        let n = name.filter(|n| is_name(n))?;
        out = out.replace("{name}", n);
    }
    if out.contains("{text}") {
        let t = text.filter(|t| !t.is_empty() && t.len() <= 200 && !t.chars().any(char::is_control))?;
        out = out.replace("{text}", &sayable(template, t));
    }
    Some(out)
}

/// The names in a list command's answer, in the shapes our games give.
pub fn parse(game: &Game, answer: &str) -> Option<Vec<String>> {
    let answer = answer.trim();
    // Minecraft: "There are 2 of a max of 20 players online: sam, ana"
    if let Some((head, names)) = answer.split_once("players online:") {
        if head.contains("There are") {
            return Some(names.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect());
        }
    }
    // Palworld: "name,playeruid,steamid" then one line a player
    if answer.starts_with("name,playeruid") {
        return Some(answer.lines().skip(1).filter_map(|l| l.split(',').next()).map(str::to_string).filter(|n| !n.is_empty()).collect());
    }
    // Factorio: "Online players (2):" then "  sam (online)"
    if answer.starts_with("Online players") {
        return Some(answer.lines().skip(1).filter_map(|l| l.trim().strip_suffix("(online)")).map(|n| n.trim().to_string()).collect());
    }
    // Terraria: "sam (1.2.3.4:5)" lines, then "2 players connected." or "No players connected."
    if answer.contains("players connected") || answer.contains("player connected") {
        if answer.starts_with("No players") {
            return Some(Vec::new());
        }
        return Some(
            answer
                .lines()
                .filter(|l| !l.contains("connected."))
                .map(|l| l.rsplit_once(" (").map(|(n, _)| n).unwrap_or(l).trim().to_string())
                .filter(|n| !n.is_empty())
                .collect(),
        );
    }
    let _ = game;
    None
}

/// Whether something listens on the port, TCP or UDP, from /proc.
pub fn listening(port: u16) -> bool {
    let hex = format!(":{port:04X} ");
    for (file, tcp) in [("/proc/net/tcp", true), ("/proc/net/tcp6", true), ("/proc/net/udp", false), ("/proc/net/udp6", false)] {
        let Ok(t) = std::fs::read_to_string(file) else { continue };
        for l in t.lines().skip(1) {
            let cols: Vec<&str> = l.split_whitespace().collect();
            if cols.len() > 3 && format!("{} ", &cols[1][cols[1].len().saturating_sub(5)..]) == hex && (!tcp || cols[3] == "0A") {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::bundled;

    #[test]
    fn names_and_commands() {
        assert!(is_name("Sam_1") && is_name("Big Al") && !is_name("a\nstop") && !is_name("a\"b") && !is_name(" a") && !is_name(""));
        assert_eq!(fill("kick {name}", Some("sam"), None).unwrap(), "kick sam");
        assert!(fill("kick {name}", Some("sam; stop"), None).is_none());
        assert!(fill("say {text}", None, Some("hi\nop me")).is_none());
        assert_eq!(fill("say {text}", None, Some("restart in 5")).unwrap(), "say restart in 5");
    }

    #[test]
    fn lists() {
        let g = bundled().game("minecraft").unwrap().clone();
        assert_eq!(parse(&g, "There are 2 of a max of 20 players online: sam, ana").unwrap(), ["sam", "ana"]);
        assert_eq!(parse(&g, "There are 0 of a max of 20 players online:").unwrap(), Vec::<String>::new());
        assert_eq!(parse(&g, "name,playeruid,steamid\nsam,1,2\nana,3,4\n").unwrap(), ["sam", "ana"]);
        assert_eq!(parse(&g, "Online players (1):\n  sam (online)").unwrap(), ["sam"]);
        assert_eq!(parse(&g, "Big Al (10.0.0.2:5)\n1 player connected.").unwrap(), ["Big Al"]);
        assert_eq!(parse(&g, "No players connected.").unwrap(), Vec::<String>::new());
        assert!(parse(&g, "whatever").is_none());
    }

    #[test]
    fn a_listening_port_is_seen() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(listening(l.local_addr().unwrap().port()));
        let u = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        assert!(listening(u.local_addr().unwrap().port()));
    }
}
