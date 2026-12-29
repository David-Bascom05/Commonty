// A password, when someone wants one (docs/design/accounts.md, Signing in):
// at least 12 characters, a zxcvbn estimate of at least 10^12 guesses, and
// not on the common and leaked password list shipped with the app
// (`leaked.txt`: every password of 12 characters or more from SecLists' Pwdb
// and xato top million lists and the NCSC top 100,000, lowercased, sorted).

pub const MIN_CHARS: usize = 12;
pub const MIN_GUESSES: u64 = 1_000_000_000_000;

const LEAKED: &str = include_str!("leaked.txt");

fn list() -> &'static [&'static str] {
    static LINES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    LINES.get_or_init(|| LEAKED.lines().collect())
}

pub fn leaked(password: &str) -> bool {
    // sorted by bytes, one per line: a binary search
    list().binary_search(&password.to_lowercase().as_str()).is_ok()
}

/// Easy to guess, for a password somewhere else (Passwords marks those): on the
/// list, or fewer than 10^8 guesses, where zxcvbn itself starts to call one safe;
/// eight random characters are above it. The account's own must be better (`check`)
pub fn easy(password: &str, about: &[&str]) -> bool {
    leaked(password) || zxcvbn::zxcvbn(password, about).guesses() < 100_000_000
}

#[derive(Debug, PartialEq, Eq)]
pub enum Weak {
    TooShort,
    Common,
    Guessable,
}

impl Weak {
    pub fn say(&self) -> &'static str {
        match self {
            Weak::TooShort => "at least 12 characters",
            Weak::Common => "that password is on a list of common or leaked passwords",
            Weak::Guessable => "too easy to guess: longer, or less like words and dates",
        }
    }
}

// `about`: the username and anything else the password should not lean on
pub fn check(password: &str, about: &[&str]) -> Result<(), Weak> {
    if password.chars().count() < MIN_CHARS {
        return Err(Weak::TooShort);
    }
    if leaked(password) {
        return Err(Weak::Common);
    }
    if zxcvbn::zxcvbn(password, about).guesses() < MIN_GUESSES {
        return Err(Weak::Guessable);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easy_ones() {
        for pw in ["1234", "password1", "passwordpassword", "davidexample"] {
            assert!(easy(pw, &["davidexample"]), "{pw}");
        }
        for pw in ["q7#Vw!z2", "violet-tractor-unwinds"] {
            assert!(!easy(pw, &[]), "{pw}");
        }
    }

    #[test]
    fn the_rules() {
        assert_eq!(check("short", &[]), Err(Weak::TooShort));
        assert_eq!(check("passwordpassword", &[]), Err(Weak::Common));
        assert_eq!(check("PasswordPassword", &[]), Err(Weak::Common));
        assert!(!leaked("xkxkxkxkxkxkxkxkxkxk"));
        assert_eq!(check("xkxkxkxkxkxkxkxkxkxk", &[]), Err(Weak::Guessable));
        assert_eq!(check("davidexample2026", &["davidexample"]), Err(Weak::Guessable));
        assert_eq!(check("violet-tractor-unwinds-slowly-42", &[]), Ok(()));
        // the shortest that is allowed
        assert_eq!(check("q7#Vw!z2Lp9@", &[]), Ok(()));
        assert_eq!(check("q7#Vw!z2Lp9", &[]), Err(Weak::TooShort));
        for (why, says) in [(Weak::TooShort, "12 characters"), (Weak::Common, "leaked"), (Weak::Guessable, "too easy")] {
            assert!(why.say().contains(says), "{why:?}");
        }
        let sorted = LEAKED.lines().collect::<Vec<_>>();
        assert!(sorted.windows(2).all(|w| w[0] < w[1]), "the list is sorted");
        assert!(sorted.len() > 50_000);
    }
}
