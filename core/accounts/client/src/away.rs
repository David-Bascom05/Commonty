//! Nobody answered: the kind an error has when a service or a box could not
//! be reached. Errors here are words (`String`), so the kind goes at their end
//! as a mark that is not seen: it stays there through "Could not save: {e}",
//! and the page shows one plain line for it (app/web/kit/failure.js). Only
//! where the asking failed is it given, never for a wait of our own

/// app/web/kit/failure.js has the same
pub const MARK: &str = "\u{2063}\u{2060}\u{2063}";

/// `words`, said of a service or a box that did not answer
pub fn no_answer(words: impl std::fmt::Display) -> String {
    let words = words.to_string();
    if is(&words) { words } else { words + MARK }
}

pub fn is(e: &str) -> bool {
    e.ends_with(MARK)
}

/// The words alone
pub fn words(e: &str) -> &str {
    e.strip_suffix(MARK).unwrap_or(e)
}

/// A request that failed, after `what` was asked: nobody answered, or the
/// request itself was wrong
pub fn asking(what: &str, e: &ureq::Error) -> String {
    let why = match e {
        ureq::Error::Timeout(_) => "it took too long",
        ureq::Error::HostNotFound => "its name was not found",
        ureq::Error::ConnectionFailed => "there was no connection",
        ureq::Error::Io(e) => return no_answer(format!("{what}: {e}")),
        e => return format!("{what}: {e}"),
    };
    no_answer(format!("{what}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_stays_with_the_words() {
        let e = no_answer("the service did not answer");
        assert!(is(&format!("Could not save: {e}")) && is(&no_answer(&e)) && no_answer(&e) == e);
        assert_eq!(words(&e), "the service did not answer");
        assert!(!is("the service did not answer") && !is(&format!("{e} (asked twice)")));
    }

    #[test]
    fn a_request_says_whether_anybody_answered() {
        let io = |k: std::io::ErrorKind| ureq::Error::Io(k.into());
        for e in [ureq::Error::Timeout(ureq::Timeout::Global), ureq::Error::HostNotFound, ureq::Error::ConnectionFailed, io(std::io::ErrorKind::ConnectionRefused)] {
            assert!(is(&asking("the users service did not answer", &e)), "{e}");
        }
        for e in [ureq::Error::StatusCode(500), ureq::Error::BadUri("x".into()), ureq::Error::TooManyRedirects] {
            assert!(!is(&asking("the users service did not answer", &e)), "{e}");
        }
    }

    // the page tells it by the same mark
    #[test]
    fn the_page_knows_the_mark() {
        let page = include_str!("../../../../app/web/kit/failure.js");
        let escaped: String = MARK.chars().map(|c| format!("\\u{:04x}", c as u32)).collect();
        assert!(page.contains(&format!("\"{escaped}\"")), "{escaped}");
    }
}
