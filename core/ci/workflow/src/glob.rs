// GitHub's filter patterns for branches, tags and paths ("Filter pattern
// cheat sheet"): `*` any run of characters but `/`, `**` any run, `?` one
// character, `+` one or more of the character before, `[...]` one of a set or
// range, `\` escapes. A leading `!` in a list excludes what the patterns
// before it took in; the last pattern that matches decides.
//
// Workflows are written by whoever can push, so matching is bounded: a
// pattern is at most 1024 characters, a name or path 4096, runs of stars
// collapse, and the matcher keeps two rows the length of the text (no
// backtracking). Each event's filtering has a work budget; past it the
// workflow is refused as too costly.

pub const LONGEST_PATTERN: usize = 1024;
pub const LONGEST_TEXT: usize = 4096;

/// Work left for one event's filters, in matcher cells.
pub struct Budget(u64);

impl Budget {
    pub fn new(cells: u64) -> Budget {
        Budget(cells)
    }
    fn spend(&mut self, cells: u64) -> Result<(), String> {
        self.0 = self.0.checked_sub(cells).ok_or("filters too costly to evaluate")?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Char(char),
    Any,       // ?
    Star,      // *
    StarStar,  // **
    Set(Vec<(char, char)>, bool), // ranges, negated
    Plus(Box<Token>),
}

fn compile(pattern: &str) -> Result<Vec<Token>, String> {
    if pattern.len() > LONGEST_PATTERN {
        return Err("pattern over 1024 characters".into());
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                let next = *chars.get(i + 1).ok_or("pattern ends in a backslash")?;
                out.push(Token::Char(next));
                i += 2;
                continue;
            }
            '*' => {
                let mut j = i;
                while chars.get(j) == Some(&'*') {
                    j += 1;
                }
                let star = if j - i >= 2 { Token::StarStar } else { Token::Star };
                // `*` beside `*` or `**` adds nothing: keep the wider one
                match out.last_mut() {
                    Some(last @ Token::Star) => *last = star,
                    Some(Token::StarStar) => {}
                    _ => out.push(star),
                }
                i = j;
                continue;
            }
            '?' => out.push(Token::Any),
            '+' => {
                let last = out.pop().ok_or("pattern starts with +")?;
                if matches!(last, Token::Star | Token::StarStar | Token::Plus(_)) {
                    return Err("+ after a wildcard".into());
                }
                out.push(Token::Plus(Box::new(last)));
            }
            '[' => {
                let mut j = i + 1;
                let negated = chars.get(j) == Some(&'!') || chars.get(j) == Some(&'^');
                if negated {
                    j += 1;
                }
                let mut ranges = Vec::new();
                let mut first = true;
                while j < chars.len() && (chars[j] != ']' || first) {
                    first = false;
                    let lo = chars[j];
                    if chars.get(j + 1) == Some(&'-') && chars.get(j + 2).is_some_and(|c| *c != ']') {
                        let hi = chars[j + 2];
                        if hi < lo {
                            return Err("a range runs backwards".into());
                        }
                        ranges.push((lo, hi));
                        j += 3;
                    } else {
                        ranges.push((lo, lo));
                        j += 1;
                    }
                }
                if j >= chars.len() {
                    return Err("[ without ]".into());
                }
                out.push(Token::Set(ranges, negated));
                i = j + 1;
                continue;
            }
            _ => out.push(Token::Char(c)),
        }
        i += 1;
    }
    Ok(out)
}

fn one(token: &Token, c: char) -> bool {
    match token {
        Token::Char(x) => *x == c,
        Token::Any => c != '/',
        Token::Set(ranges, negated) => {
            c != '/' && (ranges.iter().any(|(lo, hi)| *lo <= c && c <= *hi) != *negated)
        }
        _ => false,
    }
}

// One row per token: row[p] says the tokens so far can end at text[p].
pub fn matches(pattern: &str, text: &str, budget: &mut Budget) -> Result<bool, String> {
    if text.len() > LONGEST_TEXT {
        return Err("name or path over 4096 characters".into());
    }
    let tokens = compile(pattern)?;
    let text: Vec<char> = text.chars().collect();
    let n = text.len();
    budget.spend((tokens.len() as u64 + 1) * (n as u64 + 1))?;
    let mut row = vec![false; n + 1];
    row[0] = true;
    // the row before a `**` that a `/` follows: `**/x` takes in `x` at the top
    let mut skip: Option<Vec<bool>> = None;
    for (t, token) in tokens.iter().enumerate() {
        let mut next = vec![false; n + 1];
        match token {
            Token::Star => {
                for p in 0..=n {
                    next[p] = row[p] || (p > 0 && next[p - 1] && text[p - 1] != '/');
                }
            }
            Token::StarStar => {
                for p in 0..=n {
                    next[p] = row[p] || (p > 0 && next[p - 1]);
                }
                if tokens.get(t + 1) == Some(&Token::Char('/')) {
                    skip = Some(row.clone());
                }
            }
            Token::Plus(inner) => {
                for p in 1..=n {
                    next[p] = one(inner, text[p - 1]) && (row[p - 1] || next[p - 1]);
                }
            }
            single => {
                for p in 1..=n {
                    next[p] = row[p - 1] && one(single, text[p - 1]);
                }
                if let Some(before) = skip.take() {
                    for p in 0..=n {
                        next[p] |= before[p];
                    }
                }
            }
        }
        row = next;
    }
    Ok(row[n])
}

/// A filter list: the last matching pattern decides, `!` patterns exclude.
/// A list of only `!` patterns takes nothing in.
pub fn included(patterns: &[String], text: &str, budget: &mut Budget) -> Result<bool, String> {
    let mut inside = false;
    for pattern in patterns {
        if let Some(negative) = pattern.strip_prefix('!') {
            if inside && matches(negative, text, budget)? {
                inside = false;
            }
        } else if matches(pattern, text, budget)? {
            inside = true;
        }
    }
    Ok(inside)
}

pub fn any(patterns: &[String], text: &str, budget: &mut Budget) -> Result<bool, String> {
    for pattern in patterns {
        if matches(pattern, text, budget)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn check(pattern: &str) -> Result<(), String> {
    compile(pattern.strip_prefix('!').unwrap_or(pattern)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, t: &str) -> bool {
        matches(p, t, &mut Budget::new(u64::MAX)).unwrap()
    }

    // The examples of GitHub's cheat sheet
    #[test]
    fn github_cheat_sheet() {
        assert!(m("feature/*", "feature/my-branch"));
        assert!(!m("feature/*", "feature/your-branch/x"));
        assert!(m("feature/**", "feature/beta-a/my-branch"));
        assert!(m("main", "main"));
        assert!(!m("main", "mains"));
        assert!(m("*", "main"));
        assert!(!m("*", "releases/v1"));
        assert!(m("**", "releases/v1"));
        assert!(m("*feature", "mona-feature"));
        assert!(m("v2*", "v2.0.0"));
        assert!(m("v[12].[0-9]+.[0-9]+", "v1.10.1"));
        assert!(m("v[12].[0-9]+.[0-9]+", "v2.0.0"));
        assert!(!m("v[12].[0-9]+.[0-9]+", "v3.0.0"));
        assert!(m("**.js", "app.js"));
        assert!(m("**.js", "js/index.js"));
        assert!(m("docs/*", "docs/README.md"));
        assert!(!m("docs/*", "docs/mona/octocat.txt"));
        assert!(m("docs/**", "docs/mona/octocat.txt"));
        assert!(m("docs/**/*.md", "docs/a/b/c.md"));
        assert!(m("**/docs/**", "a/b/docs/c.md"));
        assert!(m("**/README.md", "README.md"));
        assert!(m("**/*src/**", "a/src/b"));
        assert!(m("**/*-post.md", "my-post.md"));
        assert!(m("**/*-post.md", "path/their-post.md"));
        assert!(m("*.md", "README.md"));
        assert!(!m("*.md", "docs/file.md"));
        assert!(m("\\*", "*"));
        assert!(!m("\\*", "a"));
        assert!(m("ab?", "abc"));
        assert!(m("a[!b]c", "aXc"));
        assert!(!m("a[!b]c", "abc"));
    }

    #[test]
    fn last_match_decides() {
        let mut b = Budget::new(u64::MAX);
        let p = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let list = p(&["releases/**", "!releases/**-alpha"]);
        assert!(included(&list, "releases/v1", &mut b).unwrap());
        assert!(!included(&list, "releases/beta/3-alpha", &mut b).unwrap());
        let list = p(&["sub-project/**", "!sub-project/docs/**", "sub-project/docs/keep.md"]);
        assert!(included(&list, "sub-project/a.rs", &mut b).unwrap());
        assert!(!included(&list, "sub-project/docs/x.md", &mut b).unwrap());
        assert!(included(&list, "sub-project/docs/keep.md", &mut b).unwrap());
        assert!(!included(&p(&["!x"]), "y", &mut b).unwrap());
    }

    #[test]
    fn hostile_patterns_stay_cheap() {
        // stars collapse; a long run of them is one token
        assert_eq!(compile(&"*".repeat(1000)).unwrap(), vec![Token::StarStar]);
        assert_eq!(compile("a***b*").unwrap().len(), 4);
        let star_a = "*a".repeat(500);
        let text = "a".repeat(4000) + "b";
        let start = std::time::Instant::now();
        assert!(!m(&star_a, &text));
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert!(check(&"a".repeat(1025)).is_err());
        assert!(matches("a", &"a".repeat(4097), &mut Budget::new(u64::MAX)).is_err());
        // the budget runs out instead of the clock
        let mut small = Budget::new(10_000);
        assert!(matches(&star_a, &text, &mut small).is_err());
        assert!(m("a+b", "aaab") && !m("a+b", "b") && m("**/x/**", "x/y"));
    }

    #[test]
    fn bad_patterns_are_refused() {
        for bad in ["[abc", "+a", "a\\", "*+", "[z-a]"] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
