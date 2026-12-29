//! Files made to break the reader (docs/design/calendar.md, Threats)
use commonty_calendar::*;
use jiff::civil::date;
use jiff::tz::TimeZone;
use std::time::{Duration, Instant};

// a small generator of our own, the same on every run
struct Seed(u64);

impl Seed {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn within_bounds(r: &Read) {
    assert!(r.events.len() <= MOST_EVENTS && r.left_out.len() <= 1_000);
    for e in &r.events {
        assert!(e.title.len() <= MOST_WORDS && e.place.len() <= MOST_WORDS && e.notes.len() <= MOST_NOTES && e.more.len() <= MOST_MORE);
        assert!(e.skipped.len() <= MOST_SKIPPED && e.remind.len() <= MOST_REMIND);
        assert!(![&e.title, &e.place, &e.uid, &e.from].into_iter().any(|s| s.chars().any(char::is_control)));
        assert_eq!(When::parse(&e.when.text()).as_ref(), Some(&e.when), "what is stored reads back");
    }
}

#[test]
fn pieces_of_events_in_any_order_never_break_it_and_go_out_as_they_came_in() {
    const PIECES: &[&str] = &[
        "\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260309T090000", "\r\nEND:VEVENT", "\r\nBEGIN:VALARM\r\nTRIGGER:-PT5M\r\nEND:VALARM", "\r\nBEGIN:VALARM", "\r\nEND:VALARM", "\r\nTRIGGER:-P1W", "\n", "\r\n ", "\r\nDTSTART;TZID=Europe/Berlin:20260329T023000",
        "\r\nDTSTART;VALUE=DATE:20240229", "\r\nDTEND:20260309T100000Z", "\r\nDTEND;TZID=Asia/Tokyo:20260401T000000", "\r\nDURATION:P1DT2H", "\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,-1TU", "\r\nRRULE:FREQ=MONTHLY;BYDAY=2TU;COUNT=9",
        "\r\nRRULE:FREQ=YEARLY;UNTIL=20300101T000000Z", "\r\nRRULE:FREQ=DAILY;INTERVAL=5;UNTIL=20270101", "\r\nEXDATE:20260316T090000", "\r\nEXDATE;VALUE=DATE:20260316,20260401", "\r\nRECURRENCE-ID:20260316T090000Z", "\r\nRECURRENCE-ID;VALUE=DATE:20260316",
        "\r\nSUMMARY:x\\n\\, y", "\r\nDESCRIPTION;ALTREP=\"a:b\":z", "\r\nATTENDEE;CN=\"A; B\":mailto:x@example.org", "\r\nORGANIZER:MAILTO:o@example.org", "\r\nSTATUS:CANCELLED", "\r\nSEQUENCE:7", "\r\nUID:b", "\r\nX-A;B=\"c;d\":e\tf", "\r\nRDATE:20260317T090000", "é日", "\0", "\"", ";", ":", "\\", "abc",
        "\r\nEND:VCALENDAR", "\r\nBEGIN:VCALENDAR", "\r\nBEGIN:VTODO", "\r\nEND:VTODO", "\r\nBEGIN:VTIMEZONE\r\nTZID:X\r\nX-LIC-LOCATION:Europe/Paris\r\nEND:VTIMEZONE", "\r\nDTSTART;TZID=X:20260309T090000",
    ];
    let mut seed = Seed(0x5eed);
    let now = "2026-03-01T00:00:00Z".parse().unwrap();
    let here = TimeZone::get("America/New_York").unwrap();
    let mut events = 0;
    for _ in 0..4_000 {
        let mut file = String::from("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260309T090000Z");
        for _ in 0..seed.below(30) {
            file.push_str(PIECES[seed.below(PIECES.len())]);
        }
        file.push_str("\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
        let r = read(file.as_bytes());
        within_bounds(&r);
        events += r.events.len();
        seen(&r.events, date(2026, 1, 1), date(2026, 12, 31), &here);
        reminders(&r.events, now, "2026-04-01T00:00:00Z".parse().unwrap(), &here, 64);
        // once in, a second time out and in changes nothing
        let out = write(&r.events, &r.name, now);
        let twice = read(out.as_bytes());
        assert_eq!(twice.events, r.events, "{file:?}\n{out}");
    }
    assert!(events > 2_000, "{events}");
}

#[test]
fn a_file_made_large_in_one_place_takes_no_longer_than_it_is() {
    let big = |what: &str, n: usize| what.repeat(n);
    for (name, body) in [
        ("days taken out", format!("EXDATE:{}", big("20260316T090000,", 300_000))),
        ("folded", format!("DESCRIPTION:{}", big("a\n ", 500_000))),
        ("params", format!("X-A{}:1", big(";B=x", 300_000))),
        ("guests", big("ATTENDEE:mailto:x@example.org\n", 200_000)),
        ("alarms", big("BEGIN:VALARM\nTRIGGER:-PT5M\nEND:VALARM\n", 100_000)),
        ("begun", big("BEGIN:VEVENT\nDTSTART:20260309\n", 100_000)),
        ("opened", big("BEGIN:X\n", 300_000)),
        ("closed", big("END:X\n", 300_000)),
        ("numbers", format!("RRULE:FREQ=YEARLY;BYSETPOS={}", big("1,", 300_000))),
        ("changed days", format!("END:VEVENT\n{}BEGIN:VEVENT\nUID:b\nDTSTART:20260309", (0..30_000).map(|i| format!("BEGIN:VEVENT\nUID:a\nSTATUS:CANCELLED\nRECURRENCE-ID:20260309T{:02}{:02}00\nDTSTART:20260309T090000\nEND:VEVENT\n", i / 60 % 24, i % 60)).collect::<String>())),
    ] {
        let file = format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART:20260309T090000\nRRULE:FREQ=DAILY\n{body}\nEND:VEVENT\nEND:VCALENDAR\n");
        let from = Instant::now();
        within_bounds(&read(file.as_bytes()));
        assert!(from.elapsed() < Duration::from_secs(10), "{name}: {:?}", from.elapsed());
    }
}

#[test]
fn a_rule_that_never_ends_or_never_comes_costs_no_more_than_the_days_looked_at() {
    let mut events = Vec::new();
    for rule in ["FREQ=DAILY", "FREQ=DAILY;BYMONTH=2;BYMONTHDAY=31", "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", "FREQ=MONTHLY;INTERVAL=1000", "FREQ=YEARLY;BYDAY=53MO", "FREQ=YEARLY;BYDAY=MO,TU,WE,TH,FR,SA,SU;BYSETPOS=-366"] {
        for i in 0..200 {
            let when = When::parse(&format!("1601-01-01T09:00:00|1601-01-01T10:00:00|Europe/Berlin|{rule}")).unwrap();
            events.push(Event { uid: format!("{rule}{i}"), title: String::new(), place: String::new(), notes: String::new(), when, skipped: vec![], of: None, remind: vec![10], seq: 0, from: String::new(), more: String::new() });
        }
    }
    let from = Instant::now();
    let here = TimeZone::get("Europe/Berlin").unwrap();
    assert_eq!(seen(&events, date(2026, 3, 9), date(2026, 3, 9), &here).len(), 200);
    // years at once: each event only so often
    assert!(seen(&events, date(1600, 1, 1), date(2199, 12, 31), &here).len() <= events.len() * 1_000);
    assert!(from.elapsed() < Duration::from_secs(20), "{:?}", from.elapsed());
}

#[test]
fn a_text_begins_no_event_and_a_kept_line_neither() {
    let when = When::parse("2026-03-09|2026-03-10||").unwrap();
    let e = Event { uid: "a".into(), title: "x\r\nEND:VEVENT\r\nBEGIN:VEVENT".into(), place: String::new(), notes: String::new(), when, skipped: vec![], of: None, remind: vec![], seq: 0, from: "a@b\r\nEND:VEVENT".into(), more: "END:VEVENT\nBEGIN:VEVENT\nTRANSP:OPAQUE\nno line".into() };
    let out = write(&[e], "n\r\nEND:VCALENDAR", "2026-03-01T00:00:00Z".parse().unwrap());
    assert_eq!((out.matches("\r\nEND:VEVENT\r\n").count(), out.matches("\r\nBEGIN:VEVENT\r\n").count(), out.matches("\r\nEND:VCALENDAR").count(), out.contains("\r\nTRANSP:OPAQUE\r\n")), (1, 1, 1, true), "{out}");
}
