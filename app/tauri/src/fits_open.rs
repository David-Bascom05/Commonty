//! What fits a part of a text read in a picture (docs/design/photos.md, Text
//! in photos), done once the person saw it whole and pressed it: a number
//! called, a link opened, an address shown on a map, a date saved as an event
//! that every calendar reads. The text is somebody else's, so each is made here from
//! its own kind alone, and what is not that is refused.
use serde_json::{json, Value};

/// What the system is to open
#[derive(Debug, PartialEq)]
enum Way { Address(String), Calendar(String) }

fn way(kind: &str, value: &str, line: &str, now: jiff::Timestamp) -> Result<Way, String> {
    let plain = |v: &str| !v.is_empty() && v.chars().count() <= 300 && !v.chars().any(char::is_control);
    match kind {
        "link" if commonty_app_pages::web_address(value) => {
            // "https://bank.example@other.example" goes to the other
            let host = value.split_once("://").map_or("", |(_, r)| r).split(['/', '?', '#']).next().unwrap_or_default();
            if host.is_empty() || host.contains('@') || value.contains('\\') { return Err("not a web address".into()); }
            Ok(Way::Address(value.into()))
        }
        "phone" if (3..=20).contains(&value.len()) && value.strip_prefix('+').unwrap_or(value).bytes().all(|b| b.is_ascii_digit()) => Ok(Way::Address(format!("tel:{value}"))),
        "address" if plain(value) => Ok(Way::Address(format!("https://www.openstreetmap.org/search?query={}", escaped(value)))),
        "date" => event(value, line, now).map(Way::Calendar),
        _ => Err("nothing to open".into()),
    }
}

fn escaped(v: &str) -> String {
    v.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// One event, named by the line the date stands in: a day, or an hour from its time
fn event(value: &str, line: &str, now: jiff::Timestamp) -> Result<String, String> {
    use commonty_calendar::{Event, When, Zone};
    let err = |_| "not a date".to_string();
    let dated = match value.strip_prefix("--") {
        // no year is said: the next such day
        Some(day) => {
            let today = jiff::tz::TimeZone::system().to_datetime(now).date();
            // (29 February is not in every year)
            (0..9).filter_map(|n| format!("{:04}-{day}", today.year() + n).get(..10)?.parse::<jiff::civil::Date>().ok()).find(|d| *d >= today).map(|d| format!("{d}{}", day.get(5..).unwrap_or_default())).ok_or("not a date")?
        }
        None => value.to_string(),
    };
    let (start, end, zone) = if dated.contains('T') {
        let at: jiff::civil::DateTime = dated.parse().map_err(err)?;
        (at, at.checked_add(jiff::Span::new().hours(1)).map_err(err)?, Zone::Here)
    } else {
        let day: jiff::civil::Date = dated.parse().map_err(err)?;
        let next = day.tomorrow().map_err(err)?;
        (day.to_datetime(jiff::civil::Time::midnight()), next.to_datetime(jiff::civil::Time::midnight()), Zone::Days)
    };
    let title: String = line.chars().filter(|c| !c.is_control()).take(200).collect();
    let when = When::new(start, end, zone, None).ok_or("not a date")?;
    let mut uid = [0u8; 16];
    getrandom::getrandom(&mut uid).map_err(|e| e.to_string())?;
    let uid = uid.iter().map(|b| format!("{b:02x}")).collect();
    Ok(commonty_calendar::write(&[Event { uid, title: title.trim().into(), when, ..blank() }], "", now))
}
fn blank() -> commonty_calendar::Event {
    commonty_calendar::Event { uid: String::new(), title: String::new(), place: String::new(), notes: String::new(), when: commonty_calendar::When::parse("2000-01-01|2000-01-02||").expect("a day"), skipped: vec![], of: None, remind: vec![], seq: 0, from: String::new(), more: String::new() }
}

/// For the window, after the person's press
pub fn open(app: &tauri::AppHandle, asked: &Value) -> Result<Value, String> {
    use tauri_plugin_opener::OpenerExt;
    let of = |k: &str| asked[k].as_str().unwrap_or_default();
    match way(of("kind"), of("value"), of("line"), jiff::Timestamp::now())? {
        Way::Address(url) => app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?,
        Way::Calendar(file) => return crate::save::save(app, "event.ics", |f| crate::save::all(f, file.as_bytes())),
    }
    Ok(json!({ "ok": true }))
}

/// In the walk nothing outside the app is opened: what would be
pub fn walked(asked: &Value) -> Result<Value, String> {
    let of = |k: &str| asked[k].as_str().unwrap_or_default();
    way(of("kind"), of("value"), of("line"), jiff::Timestamp::now()).map(|w| json!({ "ok": true, "opened": match w { Way::Address(a) => a, Way::Calendar(_) => "calendar".into() } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: &str, value: &str) -> Result<Way, String> { way(kind, value, "Dinner 14 March 2026, 18:30\u{7}", "2026-02-01T10:00:00Z".parse().unwrap()) }

    #[test]
    fn what_a_picture_says_opens_only_what_its_kind_is() {
        let url = |v: &str| Ok(Way::Address(v.to_string()));
        assert_eq!(at("link", "https://example.org/a?b=1"), url("https://example.org/a?b=1"));
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "https://bank.example@other.example/", "https://bank.example\\@other.example", "https://", "smb://x", "https://a b", "tel:112"] {
            assert!(at("link", bad).is_err(), "{bad}");
        }
        assert_eq!(at("phone", "+15550104477"), url("tel:+15550104477"));
        for bad in ["*#06#", "555;ext=1", "+", "12", "+1 555", "//x"] { assert!(at("phone", bad).is_err(), "{bad}"); }
        assert_eq!(at("address", "1 Main St & Co?"), url("https://www.openstreetmap.org/search?query=1%20Main%20St%20%26%20Co%3F"));
        for kind in ["mail", "code", "number", "name", "program", ""] { assert!(at(kind, "https://example.org").is_err(), "{kind}"); }
    }

    #[test]
    fn a_date_is_an_event_named_by_its_line() {
        let Ok(Way::Calendar(f)) = at("date", "2026-03-14T18:30") else { panic!() };
        let read = commonty_calendar::read(f.as_bytes());
        let e = &read.events[0];
        assert_eq!((e.title.as_str(), e.when.text().as_str()), ("Dinner 14 March 2026, 18:30", "2026-03-14T18:30:00|2026-03-14T19:30:00||"));
        // a day without a year is the next one
        for (v, want) in [("--03-14", "2026-03-14|2026-03-15||"), ("--01-02", "2027-01-02|2027-01-03||"), ("--02-29", "2028-02-29|2028-03-01||")] {
            let Ok(Way::Calendar(f)) = at("date", v) else { panic!("{v}") };
            assert_eq!(commonty_calendar::read(f.as_bytes()).events[0].when.text(), want);
        }
        for bad in ["2026-13-01", "--é", "", "tomorrow", "2026-02-30"] { assert!(at("date", bad).is_err(), "{bad}"); }
    }
}
