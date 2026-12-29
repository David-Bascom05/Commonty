//! How much a browser may ask for before the person is asked
//! (docs/design/extension.md, Safety). A person fills one form after another;
//! a program inside the browser goes through many. Only what is new counts:
//! a site or a login asked for again is the same one
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Different sites asked about in a minute
pub const SITES: usize = 30;
/// Different logins filled in an hour
pub const LOGINS: usize = 30;
/// Different logins filled in a minute, and logins sent on one site that are
/// compared: over it, refused without a question
pub const AT_ONCE: usize = 10;
/// Different logins a search shows in an hour, beside those of the site open
pub const SHOWN: usize = 100;
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
/// How long a PIN given for one login waits for that login to be fetched
const GIVEN: Duration = Duration::from_secs(30);

/// Why a request is held back
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// the person is asked first
    Ask(Many),
    /// nobody is asked: this minute has had enough
    Wait,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Many {
    Sites,
    Logins,
    Found,
}

impl Many {
    fn word(self) -> &'static str {
        match self {
            Many::Sites => "sites",
            Many::Logins => "logins",
            Many::Found => "found",
        }
    }
    fn most(self) -> usize {
        match self {
            Many::Sites => SITES,
            Many::Logins => LOGINS,
            Many::Found => SHOWN,
        }
    }
}

#[derive(Default)]
struct Seen(Vec<(Instant, String)>);

impl Seen {
    fn room(&mut self, span: Duration, most: usize, now: Instant, what: &str) -> bool {
        self.0.retain(|(t, _)| now.duration_since(*t) < span);
        self.0.len() < most || self.0.iter().any(|(_, w)| w == what)
    }
    fn add(&mut self, now: Instant, what: &str) {
        if !self.0.iter().any(|(_, w)| w == what) {
            self.0.push((now, what.into()));
        }
    }
}

/// What a browser asked for while Passwords is open
#[derive(Default)]
pub struct Rush {
    sites: Seen,
    minute: Seen,
    hour: Seen,
    shown: Seen,
    compared: Vec<(Instant, String)>,
    pasted: Vec<Instant>,
    no: Option<Instant>,
    refused: Vec<(Instant, String)>,
    given: Option<(Instant, String, String, Vec<String>)>,
}

impl Rush {
    fn held(&self, now: Instant, what: Many) -> Held {
        // a no holds for a minute, so that a program cannot ask until it gets a yes
        match self.no {
            Some(t) if now.duration_since(t) < MINUTE => Held::Wait,
            _ => Held::Ask(what),
        }
    }

    /// A site asked about, by its host
    pub fn site(&mut self, now: Instant, host: &str) -> Result<(), Held> {
        if !self.sites.room(MINUTE, SITES, now, host) {
            return Err(self.held(now, Many::Sites));
        }
        self.sites.add(now, host);
        Ok(())
    }

    /// A login about to be filled, by its id
    pub fn login(&mut self, now: Instant, id: &str) -> Result<(), Held> {
        if !self.minute.room(MINUTE, AT_ONCE, now, id) {
            return Err(Held::Wait);
        }
        if !self.hour.room(HOUR, LOGINS, now, id) {
            return Err(self.held(now, Many::Logins));
        }
        self.minute.add(now, id);
        self.hour.add(now, id);
        Ok(())
    }

    /// Logins a search is about to show, by their ids
    pub fn found<'a>(&mut self, now: Instant, ids: impl Iterator<Item = &'a str> + Clone) -> Result<(), Held> {
        // looked at together: none is counted of an answer that is not given
        self.shown.0.retain(|(t, _)| now.duration_since(*t) < HOUR);
        let new = ids.clone().filter(|id| !self.shown.0.iter().any(|(_, w)| w == id)).count();
        if self.shown.0.len() + new > SHOWN {
            return Err(self.held(now, Many::Found));
        }
        ids.for_each(|id| self.shown.add(now, id));
        Ok(())
    }

    /// A pasted password about to be looked for among all logins: a few in a
    /// minute whatever the site, so that nobody finds one by trying
    pub fn paste(&mut self, now: Instant) -> Result<(), Held> {
        self.pasted.retain(|t| now.duration_since(*t) < MINUTE);
        if self.pasted.len() >= AT_ONCE {
            return Err(Held::Wait);
        }
        self.pasted.push(now);
        Ok(())
    }

    /// A login sent on a site, about to be compared with those kept. Whether
    /// the question to save it comes up shows the page if it was right, so a
    /// page that sends one after another gets no more answers for a while
    pub fn compare(&mut self, now: Instant, host: &str) -> Result<(), Held> {
        self.compared.retain(|(t, _)| now.duration_since(*t) < MINUTE);
        if self.compared.iter().filter(|(_, h)| h == host).count() >= AT_ONCE {
            return Err(Held::Wait);
        }
        self.compared.push((now, host.into()));
        Ok(())
    }

    /// The person's answer: a yes begins the count again
    pub fn answered(&mut self, now: Instant, what: Many, yes: bool) {
        match (yes, what) {
            (false, _) => self.no = Some(now),
            (true, Many::Sites) => self.sites = Seen::default(),
            (true, Many::Logins) => self.hour = Seen::default(),
            (true, Many::Found) => self.shown = Seen::default(),
        }
    }

    /// A no to a card or an address: that site has no more questions for a minute
    pub fn refuse(&mut self, now: Instant, host: &str) {
        self.refused.push((now, host.into()));
    }

    /// Whether a site may ask for one now
    pub fn may_ask(&mut self, now: Instant, host: &str) -> Result<(), String> {
        self.refused.retain(|(t, _)| now.duration_since(*t) < MINUTE);
        match self.refused.iter().any(|(_, h)| h == host) {
            true => Err("this site was not allowed just now: wait a minute".into()),
            false => Ok(()),
        }
    }

    /// The person gave the PIN for one login on one site
    pub fn given(&mut self, now: Instant, id: &str, host: &str) {
        self.given = Some((now, id.into(), host.into(), Vec::new()));
    }

    /// Whether they did, just now: good for one time for each thing one form
    /// takes, the login itself and its code
    pub fn take(&mut self, now: Instant, id: &str, host: &str, what: &str) -> bool {
        match self.given.as_mut() {
            Some((t, i, h, had)) if i == id && h == host && now.duration_since(*t) < GIVEN && !had.iter().any(|w| w == what) => {
                had.push(what.into());
                true
            }
            _ => {
                self.given = None;
                false
            }
        }
    }
}

/// A held request's answer: what the app asks the person before it asks
/// again, or an error
pub fn say(h: Held) -> Result<Value, String> {
    match h {
        Held::Ask(m) => Ok(json!({ "ask": { "what": m.word(), "most": m.most() } })),
        Held::Wait => Err("many logins were asked for just now: wait a minute".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_has_ten_logins_a_minute_compared() {
        let (mut r, t) = (Rush::default(), Instant::now());
        for _ in 0..AT_ONCE {
            assert_eq!(r.compare(t, "a.example"), Ok(()));
        }
        assert_eq!(r.compare(t, "a.example"), Err(Held::Wait));
        // another site's are its own, and a minute later there is room again
        assert_eq!(r.compare(t, "b.example"), Ok(()));
        assert_eq!(r.compare(t + MINUTE, "a.example"), Ok(()));
    }

    #[test]
    fn a_no_holds_that_sites_questions_for_a_minute() {
        let (mut r, t) = (Rush::default(), Instant::now());
        assert!(r.may_ask(t, "a.example").is_ok());
        r.refuse(t, "a.example");
        assert!(r.may_ask(t + MINUTE / 2, "a.example").is_err() && r.may_ask(t, "b.example").is_ok());
        assert!(r.may_ask(t + MINUTE, "a.example").is_ok());
    }

    #[test]
    fn a_rush_is_stopped() {
        let (mut r, t) = (Rush::default(), Instant::now());
        for n in 0..SITES {
            assert_eq!(r.site(t, &format!("{n}.example")), Ok(()));
        }
        assert_eq!(r.site(t, "3.example"), Ok(()), "the same again");
        assert_eq!(r.site(t, "more.example"), Err(Held::Ask(Many::Sites)));
        r.answered(t, Many::Sites, false);
        assert_eq!(r.site(t + MINUTE / 2, "more.example"), Err(Held::Wait), "a no is not asked about again at once");
        assert_eq!(r.site(t + MINUTE, "more.example"), Ok(()), "a minute later");
        for n in 0..SITES - 1 {
            r.site(t + MINUTE, &format!("{n}.example")).unwrap();
        }
        assert_eq!(r.site(t + MINUTE, "x.example"), Err(Held::Ask(Many::Sites)));
        r.answered(t + MINUTE, Many::Sites, true);
        assert_eq!(r.site(t + MINUTE, "x.example"), Ok(()));
    }

    #[test]
    fn many_logins_in_an_hour_are_asked_about() {
        let (mut r, t) = (Rush::default(), Instant::now());
        for n in 0..LOGINS {
            // as slow as passes the minute's limit
            assert_eq!(r.login(t + MINUTE * (n / AT_ONCE) as u32, &n.to_string()), Ok(()), "{n}");
        }
        assert_eq!(r.login(t + MINUTE * 2, "x"), Err(Held::Wait), "eleven in a minute");
        assert_eq!(r.login(t + MINUTE * 4, "x"), Err(Held::Ask(Many::Logins)));
        assert_eq!(r.login(t + MINUTE * 4, "7"), Ok(()), "one of them again");
        r.answered(t + MINUTE * 4, Many::Logins, true);
        assert_eq!(r.login(t + MINUTE * 4, "x"), Ok(()));
    }

    #[test]
    fn a_search_through_everything_is_asked_about() {
        let (mut r, t) = (Rush::default(), Instant::now());
        let ids: Vec<String> = (0..SHOWN + 8).map(|n| n.to_string()).collect();
        let some = |a: usize, b: usize| ids[a..b].iter().map(String::as_str);
        for n in (0..SHOWN - 4).step_by(8) {
            assert_eq!(r.found(t, some(n, n + 8)), Ok(()), "{n}");
        }
        assert_eq!(r.found(t, some(SHOWN - 4, SHOWN + 4)), Err(Held::Ask(Many::Found)));
        assert_eq!(r.found(t, some(0, 8)), Ok(()), "seen already");
        r.answered(t, Many::Found, false);
        assert_eq!(r.found(t, some(SHOWN - 4, SHOWN + 4)), Err(Held::Wait));
        r.answered(t, Many::Found, true);
        assert_eq!(r.found(t, some(SHOWN - 4, SHOWN + 4)), Ok(()));
        assert_eq!(r.found(t + HOUR, some(0, 8)), Ok(()), "an hour later");
    }

    #[test]
    fn a_pin_is_good_for_one_login_on_one_site_once() {
        let (mut r, t) = (Rush::default(), Instant::now());
        assert!(!r.take(t, "a", "x.example", "fill"));
        r.given(t, "a", "x.example");
        assert!(!r.take(t, "b", "x.example", "fill"));
        assert!(!r.take(t, "a", "x.example", "fill"), "gone with the wrong one");
        r.given(t, "a", "x.example");
        assert!(!r.take(t, "a", "y.example", "fill"));
        r.given(t, "a", "x.example");
        assert!(r.take(t, "a", "x.example", "fill") && !r.take(t, "a", "x.example", "fill"));
        r.given(t, "a", "x.example");
        assert!(!r.take(t + GIVEN, "a", "x.example", "fill"));
        r.given(t, "a", "x.example");
        assert!(r.take(t, "a", "x.example", "fill") && r.take(t, "a", "x.example", "code"), "one form's two parts");
        assert!(!r.take(t, "a", "x.example", "code") && !r.take(t, "a", "x.example", "fill"));
    }

    #[test]
    fn a_pasted_password_is_looked_for_a_few_times_a_minute() {
        let (mut r, now) = (Rush::default(), Instant::now());
        for _ in 0..AT_ONCE {
            assert!(r.paste(now).is_ok());
        }
        assert!(matches!(r.paste(now + Duration::from_secs(59)), Err(Held::Wait)));
        assert!(r.paste(now + MINUTE).is_ok());
    }
}
