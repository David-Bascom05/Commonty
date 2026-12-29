//! Whose a name is: the public suffix list, Mozilla's, of the names under
//! which others get names of their own (`co.uk`, `github.io`). The browser
//! extension has the same one (app/extension/suffixes.js, ownframe.js)

// one to a line, none of them the first
const LIST: &str = include_str!("../pages/suffixes.txt");

fn listed(rule: &str) -> bool {
    LIST.contains(&format!("\n{rule}\n"))
}

/// The site a name belongs to, itself or one above it; None for one like
/// `github.io`, under which others get theirs
pub fn site_of(host: &str) -> Option<&str> {
    // `before`: the name with one part more, whose own the ending below it is
    let (mut before, mut name) = (None, host);
    loop {
        if listed(&format!("!{name}")) {
            return Some(name);
        }
        let above = name.split_once('.').map(|(_, r)| r);
        if above.is_none_or(|a| listed(&format!("*.{a}"))) || listed(name) {
            return before;
        }
        (before, name) = (Some(name), above?);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the same names as in tests/extension/ownframe.test.mjs
    #[test]
    fn the_site_of_a_name() {
        for (host, site) in [
            ("www.shop.example", Some("shop.example")), ("example", None), ("a.b.ck", Some("a.b.ck")), ("www.ck", Some("www.ck")), ("b.ck", None),
            ("x.y.co.uk", Some("y.co.uk")), ("github.io", None), ("ana.github.io", Some("ana.github.io")), ("login.p33.test", Some("p33.test")), ("", None),
        ] {
            assert_eq!(site_of(host), site, "{host}");
        }
        // every one of the list is in JavaScript's tests, on the same list
        let all: Vec<&str> = LIST.lines().filter(|l| !l.starts_with(['/', '!'])).collect();
        assert!(all.len() > 9000);
        for r in all.iter().step_by(20) {
            assert_eq!(site_of(&r.replace('*', "any")), None, "{r} is nobody's");
        }
    }
}
