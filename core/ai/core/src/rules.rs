//! The member's AI rules (docs/design/ai.md, Rules): allow, ask and deny
//! lists like Claude Code's, over agent.md's request names and the local
//! tools `Read`, `Edit`, `Run`, `Net`. Deny, then ask, then allow; the
//! first that matches decides, and an allow never carves out of a deny.
//! Risky steps ask unless an allow names that request without a wildcard
//! in its name. A folder's `.commonty/ai.json` can only add deny and ask.
//! A program's or app key's rules narrow the member's, never widen them.
//! Account actions are not request names and cannot be written.
//!
//! Command-text rules (`Run(...)`) are a convenience, not a wall: the
//! sandbox and the edge are the boundary (Where they are enforced).
use serde::{Deserialize, Serialize};
use std::fmt;

/// The services whose requests a rule may name (agent.md, cli.md), and the local tools
pub const SERVICES: &[&str] = &["git", "files", "mail", "photos", "movies", "computers", "games", "sites", "ai"];
pub const LOCAL: &[&str] = &["Read", "Edit", "Run", "Net"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Ask,
    AcceptEdits,
    Plan,
    Auto,
    /// cloud sessions only: the VM is the boundary
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// `git.push`, `files.*`, `Read`, ...
    pub name: String,
    pub spec: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadRule(pub String);

impl fmt::Display for BadRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a rule: {}", self.0)
    }
}

impl Rule {
    pub fn parse(text: &str) -> Result<Rule, BadRule> {
        let t = text.trim();
        let bad = || BadRule(t.chars().take(200).collect());
        if t.is_empty() || t.len() > 512 {
            return Err(bad());
        }
        let (name, spec) = match t.find('(') {
            Some(i) => {
                let inner = t[i + 1..].strip_suffix(')').ok_or_else(bad)?;
                if inner.is_empty() {
                    return Err(bad());
                }
                (&t[..i], Some(inner.to_string()))
            }
            None => (t, None),
        };
        let ok = if LOCAL.contains(&name) {
            true
        } else if let Some((svc, req)) = name.split_once('.') {
            SERVICES.contains(&svc) && (req == "*" || (!req.is_empty() && req.len() <= 32 && req.chars().all(|c| c.is_ascii_alphanumeric())))
        } else {
            false
        };
        if !ok {
            return Err(bad());
        }
        Ok(Rule { name: name.to_string(), spec, text: t.to_string() })
    }

    fn name_matches(&self, name: &str) -> bool {
        if let Some(svc) = self.name.strip_suffix(".*") {
            return name.split_once('.').is_some_and(|(s, _)| s == svc);
        }
        self.name == name
    }

    fn wild_name(&self) -> bool {
        self.name.ends_with(".*")
    }

    fn matches(&self, r: &Request) -> bool {
        if !self.name_matches(&r.name) {
            return false;
        }
        let Some(spec) = &self.spec else { return true };
        r.resources.iter().any(|res| res.matches(spec))
    }
}

/// What a request names, normalised by the caller (paths without `..`,
/// symlinks resolved): a request whose resource cannot be normalised is
/// refused before rules are read
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Resource {
    /// a Files path (`/Projects/a.txt`) or a local path (`~/notes/x`, `/home/d/x`)
    Path(String),
    /// `owner/name`
    Repo(String),
    /// `label:receipts`, `from:x@y`, `to:x@y`, `album:Trip`
    Tagged(String, String),
    Computer(String),
    Domain(String),
    Command(String),
}

/// `*` within one path part, `**` any depth
pub fn path_glob(pattern: &str, path: &str) -> bool {
    fn go(p: &[&str], s: &[&str]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(&"**"), _) => go(&p[1..], s) || (!s.is_empty() && go(p, &s[1..])),
            (Some(pp), Some(ss)) => part_glob(pp, ss) && go(&p[1..], &s[1..]),
            _ => false,
        }
    }
    if path.split('/').any(|x| x == ".." || x == ".") {
        return false;
    }
    let p: Vec<&str> = pattern.split('/').filter(|x| !x.is_empty()).collect();
    let s: Vec<&str> = path.split('/').filter(|x| !x.is_empty()).collect();
    pattern.starts_with('/') == path.starts_with('/') && go(&p, &s) || (pattern.starts_with('~') && path.starts_with('~') && go(&p, &s))
}

/// `*` any characters (no `/` across parts in paths; anything in commands)
pub fn part_glob(p: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (p.chars().collect(), s.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < s.len() {
        if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if i < p.len() && p[i] == s[j] {
            i += 1;
            j += 1;
        } else if let Some(st) = star {
            i = st + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

impl Resource {
    fn matches(&self, spec: &str) -> bool {
        match self {
            Resource::Path(p) => path_glob(spec, p),
            Resource::Repo(r) => spec.contains('/') && part_glob(spec, r) && spec.split('/').count() == r.split('/').count(),
            Resource::Tagged(tag, v) => spec.split_once(':').is_some_and(|(t, pat)| t == tag && part_glob(&pat.to_ascii_lowercase(), &v.to_ascii_lowercase())),
            Resource::Computer(c) => part_glob(spec, c),
            Resource::Domain(d) => spec.strip_prefix("domain:").is_some_and(|want| {
                let (want, d) = (want.to_ascii_lowercase(), d.to_ascii_lowercase());
                match want.strip_prefix("*.") {
                    Some(base) => d.ends_with(&format!(".{base}")),
                    None => d == want,
                }
            }),
            Resource::Command(c) => part_glob(spec, c.trim()),
        }
    }
}

/// One request to decide
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub name: String,
    pub resources: Vec<Resource>,
    /// adds, alters, removes or sends anything (cli.md, Levels)
    pub change: bool,
    /// agent.md, Using it, 4: deleting, force-push, sending mail, making public, Trash
    pub risky: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub allow: Vec<Rule>,
    pub ask: Vec<Rule>,
    pub deny: Vec<Rule>,
}

/// The file's shape
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<Mode>,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub ask: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
}

pub const MOST_RULES: usize = 500;

impl Rules {
    pub fn parse(json: &str) -> Result<(Rules, Option<Mode>), BadRule> {
        if json.len() > 256 * 1024 {
            return Err(BadRule("the rules are too long".into()));
        }
        let f: File = serde_json::from_str(json).map_err(|e| BadRule(e.to_string()))?;
        Ok((Rules::from_file(&f)?, f.default_mode))
    }

    pub fn from_file(f: &File) -> Result<Rules, BadRule> {
        if f.allow.len() + f.ask.len() + f.deny.len() > MOST_RULES {
            return Err(BadRule("more rules than a file may have".into()));
        }
        let list = |v: &[String]| v.iter().map(|t| Rule::parse(t)).collect::<Result<Vec<_>, _>>();
        Ok(Rules { allow: list(&f.allow)?, ask: list(&f.ask)?, deny: list(&f.deny)? })
    }

    /// A folder's file: only its deny and ask count; its allows are
    /// returned to be shown as ignored
    pub fn add_folder(&mut self, folder: &Rules) -> Vec<String> {
        self.deny.extend(folder.deny.iter().cloned());
        self.ask.extend(folder.ask.iter().cloned());
        folder.allow.iter().map(|r| r.text.clone()).collect()
    }

    /// The rule that decides, if any
    pub fn decide(&self, r: &Request) -> Option<(Decision, &Rule)> {
        if let Some(x) = self.deny.iter().find(|x| x.matches(r)) {
            return Some((Decision::Deny, x));
        }
        if let Some(x) = self.ask.iter().find(|x| x.matches(r)) {
            return Some((Decision::Ask, x));
        }
        self.allow.iter().find(|x| x.matches(r)).map(|x| (Decision::Allow, x))
    }
}

/// What happens to a request in a mode, with the member's rules (and a
/// program's, which only narrow). `in_folder`: a local read or edit inside
/// the session's folder
pub fn check(mode: Mode, member: &Rules, program: Option<&Rules>, r: &Request, in_folder: bool) -> Decision {
    let one = |rules: &Rules| -> Decision {
        match rules.decide(r) {
            Some((Decision::Deny, _)) => Decision::Deny,
            Some((Decision::Ask, _)) => Decision::Ask,
            Some((Decision::Allow, _)) => Decision::Allow,
            None => by_mode(mode, r, in_folder),
        }
    };
    let mine = one(member);
    let theirs = program.map(one).unwrap_or(Decision::Allow);
    let d = match (mine, theirs) {
        (Decision::Deny, _) | (_, Decision::Deny) => Decision::Deny,
        (Decision::Ask, _) | (_, Decision::Ask) => Decision::Ask,
        _ => Decision::Allow,
    };
    // Plan changes nothing, whatever a rule says; risky steps ask in every
    // mode, Full included, unless the member named the request itself
    if mode == Mode::Plan && r.change {
        return Decision::Deny;
    }
    if r.risky && d == Decision::Allow {
        let named = member.decide(r).is_some_and(|(x, rule)| x == Decision::Allow && !rule.wild_name());
        if !named {
            return Decision::Ask;
        }
    }
    d
}

fn by_mode(mode: Mode, r: &Request, in_folder: bool) -> Decision {
    let local_edit = r.name == "Edit";
    let read = !r.change;
    match mode {
        Mode::Full => Decision::Allow,
        Mode::Plan => {
            if read && (in_folder || r.name != "Read") { Decision::Allow } else { Decision::Deny }
        }
        // what would ask is queued for the member (answer 5): the caller queues an Ask
        Mode::Auto => {
            if read && in_folder { Decision::Allow } else { Decision::Ask }
        }
        Mode::AcceptEdits => {
            if (read && (in_folder || r.name != "Read")) || (local_edit && in_folder) { Decision::Allow } else { Decision::Ask }
        }
        Mode::Ask => {
            if read && (in_folder || r.name != "Read") { Decision::Allow } else { Decision::Ask }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"{
      "defaultMode": "ask",
      "allow": ["files.list", "files.get(/Projects/**)", "git.fetch(david/*)", "git.push(david/notes)",
                "mail.list", "mail.read(label:receipts)", "Read(~/notes/**)", "Run(cargo test *)",
                "Net(domain:docs.rs)", "mail.send(to:david@commonty.org)", "files.get(/Private/tax.pdf)"],
      "ask": ["files.put(/Projects/**)", "git.push(david/*)"],
      "deny": ["files.*(/Private/**)", "photos.*", "computers.*", "git.delete", "Run(git push --force *)"]
    }"#;

    fn req(name: &str, res: Vec<Resource>, change: bool, risky: bool) -> Request {
        Request { name: name.into(), resources: res, change, risky }
    }

    fn rules() -> Rules {
        Rules::parse(EXAMPLE).unwrap().0
    }

    #[test]
    fn the_designs_examples_hold() {
        let r = rules();
        let push = |repo: &str| req("git.push", vec![Resource::Repo(repo.into())], true, false);
        assert_eq!(check(Mode::Ask, &r, None, &push("david/notes"), false), Decision::Ask, "ask wins over allow: git.push(david/*) is in ask");
        assert_eq!(check(Mode::Ask, &r, None, &push("david/site"), false), Decision::Ask);
        let tax = req("files.get", vec![Resource::Path("/Private/tax.pdf".into())], false, false);
        assert_eq!(check(Mode::Full, &r, None, &tax, false), Decision::Deny, "deny wins, in every mode");
        let send = |to: &str| req("mail.send", vec![Resource::Tagged("to".into(), to.into())], true, true);
        assert_eq!(check(Mode::Ask, &r, None, &send("david@commonty.org"), false), Decision::Allow);
        assert_eq!(check(Mode::Ask, &r, None, &send("x@evil.example"), false), Decision::Ask);
        let test = req("Run", vec![Resource::Command("cargo test --all".into())], true, false);
        assert_eq!(check(Mode::Ask, &r, None, &test, true), Decision::Allow);
        let force = req("Run", vec![Resource::Command("git push --force origin main".into())], true, false);
        assert_eq!(check(Mode::Full, &r, None, &force, true), Decision::Deny);
    }

    #[test]
    fn a_wildcard_allow_never_lets_a_risky_step_through_without_asking() {
        let (r, _) = Rules::parse(r#"{"allow":["mail.*","files.delete(/tmp/*)"]}"#).unwrap();
        let send = req("mail.send", vec![Resource::Tagged("to".into(), "a@b.c".into())], true, true);
        assert_eq!(check(Mode::Auto, &r, None, &send, false), Decision::Ask);
        assert_eq!(check(Mode::AcceptEdits, &r, None, &send, false), Decision::Ask);
        let del = req("files.delete", vec![Resource::Path("/tmp/x".into())], true, true);
        assert_eq!(check(Mode::Ask, &r, None, &del, false), Decision::Allow, "the request named without a wildcard in its name");
        // Full access in a cloud session asks for a wildcard-named risky step too
        assert_eq!(check(Mode::Full, &r, None, &send, false), Decision::Ask);
    }

    #[test]
    fn plan_changes_nothing_and_auto_queues_what_would_ask() {
        let (r, _) = Rules::parse(r#"{"allow":["files.put"]}"#).unwrap();
        let put = req("files.put", vec![Resource::Path("/a".into())], true, false);
        assert_eq!(check(Mode::Plan, &r, None, &put, false), Decision::Deny);
        assert_eq!(check(Mode::Auto, &r, None, &put, false), Decision::Allow);
        let edit = req("Edit", vec![Resource::Path("/w/src/a.rs".into())], true, false);
        assert_eq!(check(Mode::Auto, &Rules::default(), None, &edit, true), Decision::Ask);
        assert_eq!(check(Mode::AcceptEdits, &Rules::default(), None, &edit, true), Decision::Allow);
        assert_eq!(check(Mode::AcceptEdits, &Rules::default(), None, &edit, false), Decision::Ask);
        let read_out = req("Read", vec![Resource::Path("/etc/passwd".into())], false, false);
        assert_eq!(check(Mode::Ask, &Rules::default(), None, &read_out, false), Decision::Ask);
    }

    #[test]
    fn a_folders_rules_only_narrow() {
        let mut r = rules();
        let (folder, _) = Rules::parse(r#"{"allow":["computers.*","git.delete"],"deny":["mail.read"]}"#).unwrap();
        let ignored = r.add_folder(&folder);
        assert_eq!(ignored, vec!["computers.*", "git.delete"]);
        let read = req("mail.read", vec![Resource::Tagged("label".into(), "receipts".into())], false, false);
        assert_eq!(check(Mode::Ask, &r, None, &read, false), Decision::Deny);
        let list = req("computers.list", vec![], false, false);
        assert_eq!(check(Mode::Ask, &r, None, &list, false), Decision::Deny);
    }

    #[test]
    fn a_programs_rules_narrow_and_never_widen() {
        let member = rules();
        let (program, _) = Rules::parse(r#"{"allow":["photos.*","files.*"],"deny":["files.get(/Projects/secret/**)"]}"#).unwrap();
        let photos = req("photos.list", vec![], false, false);
        assert_eq!(check(Mode::Ask, &member, Some(&program), &photos, false), Decision::Deny);
        let secret = req("files.get", vec![Resource::Path("/Projects/secret/a".into())], false, false);
        assert_eq!(check(Mode::Ask, &member, Some(&program), &secret, false), Decision::Deny);
        let ok = req("files.get", vec![Resource::Path("/Projects/a".into())], false, false);
        assert_eq!(check(Mode::Ask, &member, Some(&program), &ok, false), Decision::Allow);
    }

    #[test]
    fn account_actions_and_odd_names_cannot_be_written() {
        for bad in ["devices.remove", "account.close", "pin.change", "files", "files.", "Bash(ls)", "files.get(", "files.get()", "Read)", "passwords.list"] {
            assert!(Rule::parse(bad).is_err(), "{bad}");
        }
        assert!(Rules::parse(r#"{"allow":["members.invite"]}"#).is_err());
    }

    #[test]
    fn paths_match_by_parts_and_never_through_dotdot() {
        assert!(path_glob("/Projects/**", "/Projects/a/b/c.txt"));
        assert!(path_glob("/Projects/*", "/Projects/a"));
        assert!(!path_glob("/Projects/*", "/Projects/a/b"));
        assert!(!path_glob("/Projects/**", "/Projects/../Private/x"));
        assert!(!path_glob("/Projects/**", "/ProjectsX/a"));
        assert!(path_glob("~/notes/**", "~/notes/x.md"));
        let d = |want: &str, got: &str| Resource::Domain(got.into()).matches(want);
        assert!(d("domain:docs.rs", "docs.rs") && !d("domain:docs.rs", "evil-docs.rs") && d("domain:*.github.com", "api.github.com") && !d("domain:*.github.com", "github.com.evil"));
    }

    #[test]
    fn command_globs() {
        assert!(part_glob("cargo test *", "cargo test --all"));
        assert!(!part_glob("cargo test *", "cargo build"));
        assert!(part_glob("*", ""));
        assert!(part_glob("a*b*c", "aXXbYc"));
    }
}
