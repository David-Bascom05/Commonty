//! What Calendar promises about times and files (docs/design/calendar.md)
use commonty_calendar::*;
use jiff::civil::{date, Date, Weekday};
use jiff::tz::TimeZone;
use jiff::Timestamp;

fn event(uid: &str, when: &str) -> Event {
    Event { uid: uid.into(), title: uid.into(), place: String::new(), notes: String::new(), when: When::parse(when).expect(when), skipped: vec![], of: None, remind: vec![], seq: 0, from: String::new(), more: String::new() }
}

fn berlin() -> TimeZone {
    TimeZone::get("Europe/Berlin").unwrap()
}

fn d(s: &str) -> Date {
    s.parse().unwrap()
}

fn on(rule: &str, start: &str, to: &str) -> Vec<String> {
    Rule::parse(rule).expect(rule).days(d(start), d(start), d(to), 100).iter().map(|d| d.to_string()[2..].to_string()).collect()
}

#[test]
fn a_repeating_event_falls_on_the_days_people_mean() {
    assert_eq!(on("FREQ=DAILY;INTERVAL=3", "2026-02-26", "2026-03-08"), ["26-02-26", "26-03-01", "26-03-04", "26-03-07"]);
    assert_eq!(on("FREQ=WEEKLY;BYDAY=MO,WE", "2026-03-04", "2026-03-16"), ["26-03-04", "26-03-09", "26-03-11", "26-03-16"]);
    // every other week, by where the week begins (RFC 5545's own example)
    assert_eq!(on("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU", "1997-08-05", "1997-08-31"), ["97-08-05", "97-08-10", "97-08-19", "97-08-24"]);
    assert_eq!(on("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU;WKST=SU", "1997-08-05", "1997-08-31"), ["97-08-05", "97-08-17", "97-08-19", "97-08-31"]);
    // a month without a 31st has none
    assert_eq!(on("FREQ=MONTHLY", "2026-01-31", "2026-06-01"), ["26-01-31", "26-03-31", "26-05-31"]);
    assert_eq!(on("FREQ=MONTHLY;BYMONTHDAY=-1", "2026-01-31", "2026-04-30"), ["26-01-31", "26-02-28", "26-03-31", "26-04-30"]);
    assert_eq!(on("FREQ=MONTHLY;BYDAY=2TU", "2026-01-13", "2026-04-01"), ["26-01-13", "26-02-10", "26-03-10"]);
    assert_eq!(on("FREQ=MONTHLY;BYDAY=-1FR", "2026-01-30", "2026-04-01"), ["26-01-30", "26-02-27", "26-03-27"]);
    // the last working day; a Friday the 13th
    assert_eq!(on("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "2026-01-30", "2026-06-01"), ["26-01-30", "26-02-27", "26-03-31", "26-04-30", "26-05-29"]);
    assert_eq!(on("FREQ=MONTHLY;BYMONTHDAY=13;BYDAY=FR", "2026-02-13", "2026-12-31"), ["26-02-13", "26-03-13", "26-11-13"]);
    assert_eq!(on("FREQ=YEARLY", "2024-02-29", "2033-01-01"), ["24-02-29", "28-02-29", "32-02-29"]);
    assert_eq!(on("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH", "2026-11-26", "2028-12-31"), ["26-11-26", "27-11-25", "28-11-23"]);
    assert_eq!(on("FREQ=YEARLY;BYDAY=20MO", "1997-05-19", "1999-12-31"), ["97-05-19", "98-05-18", "99-05-17"]);
    // the day it was made for is one, though the rule does not name it
    assert_eq!(on("FREQ=WEEKLY;BYDAY=MO", "2026-03-04", "2026-03-10"), ["26-03-04", "26-03-09"]);
    assert_eq!(on("FREQ=DAILY;UNTIL=20260306", "2026-03-04", "2026-04-01"), ["26-03-04", "26-03-05", "26-03-06"]);
}

#[test]
fn days_far_from_the_beginning_are_the_same_as_counted_from_it() {
    for rule in ["FREQ=DAILY;INTERVAL=7", "FREQ=DAILY;INTERVAL=11;BYMONTH=3,4", "FREQ=WEEKLY;INTERVAL=3;BYDAY=MO,SU", "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,MO;WKST=SU", "FREQ=MONTHLY;INTERVAL=5;BYDAY=-1SU,1MO", "FREQ=YEARLY;INTERVAL=3;BYMONTH=1,12;BYMONTHDAY=1,-1", "FREQ=YEARLY;BYDAY=1MO,-1SU"] {
        let r = Rule::parse(rule).unwrap();
        let start = d("2019-12-29");
        let all = r.days(start, start, d("2060-12-31"), usize::MAX);
        assert!(all.windows(2).all(|w| w[0] < w[1]), "{rule}: in order, each once");
        for from in all.iter().step_by(7).flat_map(|d| [d.yesterday().unwrap(), *d, d.tomorrow().unwrap()]) {
            let to = from.checked_add(jiff::Span::new().days(500)).unwrap().min(d("2060-12-31"));
            let want: Vec<Date> = all.iter().copied().filter(|d| (from..=to).contains(d)).collect();
            assert_eq!(r.days(start, from, to, usize::MAX), want, "{rule} from {from}");
        }
    }
}

#[test]
fn ten_times_ends_with_the_tenth() {
    let r = Rule { days: vec![(0, Weekday::Monday)], ..Rule::every(Every::Week) }.times(d("2026-03-04"), 3);
    assert_eq!(r.until, Some(d("2026-03-16")), "the first day is one of them");
    assert_eq!(Rule::every(Every::Year).times(d("2026-03-04"), 1).until, Some(d("2026-03-04")));
    assert_eq!(Rule::every(Every::Year).times(d("2026-03-04"), 100_000).until, None);
}

#[test]
fn a_time_is_the_clock_on_the_wall_whatever_the_zones_do() {
    // nine in Berlin over the change to summer, seen from New York and Berlin
    let e = [event("a", "2026-03-27T09:00:00|2026-03-27T10:00:00|Europe/Berlin|FREQ=DAILY;UNTIL=20260330")];
    let hours = |here: &str| seen(&e, d("2026-03-01"), d("2026-04-30"), &TimeZone::get(here).unwrap()).iter().map(|s| s.start.hour()).collect::<Vec<_>>();
    assert_eq!(hours("Europe/Berlin"), [9, 9, 9, 9]);
    assert_eq!(hours("America/New_York"), [4, 4, 3, 3], "New York changed three weeks before");
    // an hour that does not exist, one that comes twice, and half an hour
    let one = |when: &str, here: &str| {
        let s = seen(&[event("a", when)], d("2026-01-01"), d("2026-12-31"), &TimeZone::get(here).unwrap());
        (s[0].start.to_string(), s[0].end.to_string())
    };
    assert_eq!(one("2026-03-29T02:30:00|2026-03-29T03:30:00|Europe/Berlin|", "UTC"), ("2026-03-29T01:30:00".into(), "2026-03-29T01:30:00".into()));
    assert_eq!(one("2026-10-25T02:30:00|2026-10-25T03:30:00|Europe/Berlin|", "UTC").0, "2026-10-25T00:30:00", "the first of the two");
    assert_eq!(one("2026-04-05T01:45:00|2026-04-05T03:00:00|Australia/Lord_Howe|", "UTC").0, "2026-04-04T14:45:00");
    // whole days are the same days everywhere, and one with no zone the same hour
    for here in ["Pacific/Kiritimati", "Pacific/Honolulu"] {
        assert_eq!(one("2026-03-09|2026-03-10||", here).0, "2026-03-09T00:00:00");
        assert_eq!(one("2026-03-09T08:00:00|2026-03-09T08:00:00||", here).0, "2026-03-09T08:00:00");
    }
    // a night shift ends at six in the night the clocks change too
    let night = [event("n", "2026-03-27T22:00:00|2026-03-28T06:00:00|Europe/Berlin|FREQ=DAILY")];
    assert_eq!(seen(&night, d("2026-03-28"), d("2026-03-28"), &berlin()).iter().map(|s| s.end.to_string()).collect::<Vec<_>>(), ["2026-03-28T06:00:00", "2026-03-29T06:00:00"]);
}

#[test]
fn a_view_shows_what_is_on_its_days_and_a_changed_day_once() {
    let mut weekly = event("w", "2026-03-02T09:00:00|2026-03-02T10:00:00|Europe/Berlin|FREQ=WEEKLY");
    weekly.skipped = vec![d("2026-03-16")];
    let mut moved = event("w", "2026-03-10T15:00:00|2026-03-10T16:00:00|Europe/Berlin|");
    moved.of = Some(("w".into(), d("2026-03-09")));
    let all = [weekly, moved, event("trip", "2026-02-20|2026-03-04||"), event("till midnight", "2026-03-01T20:00:00|2026-03-02T00:00:00||"), event("no length", "2026-03-02T00:00:00|2026-03-02T00:00:00||")];
    let list = |from: &str, to: &str| seen(&all, d(from), d(to), &berlin()).iter().map(|s| (all[s.event].uid.clone(), s.start.to_string()[5..16].to_string(), s.on.day())).collect::<Vec<_>>();
    assert_eq!(list("2026-03-02", "2026-03-24"), [("trip".into(), "02-20T00:00".into(), 20), ("no length".into(), "03-02T00:00".into(), 2), ("w".into(), "03-02T09:00".into(), 2), ("w".into(), "03-10T15:00".into(), 9), ("w".into(), "03-23T09:00".into(), 23)]);
    assert_eq!(list("2026-03-04", "2026-03-08"), []);
}

#[test]
fn reminders_come_at_their_moment_and_once() {
    let mut a = event("a", "2026-03-28T09:00:00|2026-03-28T10:00:00|Europe/Berlin|FREQ=DAILY");
    a.remind = vec![10, 1440];
    let mut day = event("day", "2026-03-29|2026-03-30||");
    day.remind = vec![-540];
    let mut far = event("far", "2026-04-20T09:00:00|2026-04-20T10:00:00|Asia/Tokyo|FREQ=YEARLY");
    far.remind = vec![40320];
    let all = [a, day, far];
    let t = |s: &str| s.parse::<Timestamp>().unwrap();
    let due = |from: &str, to: &str| reminders(&all, t(from), t(to), &berlin(), 100).iter().map(|d| (d.at.to_string(), all[d.event].uid.clone())).collect::<Vec<_>>();
    assert_eq!(
        due("2026-03-28T07:50:00Z", "2026-03-29T07:00:00Z"),
        [("2026-03-28T07:00:00Z", "a"), ("2026-03-29T06:50:00Z", "a"), ("2026-03-29T07:00:00Z", "day"), ("2026-03-29T07:00:00Z", "a")].map(|(t, u)| (t.to_string(), u.to_string())).into_iter().skip(1).collect::<Vec<_>>(),
        "after the one, up to the other"
    );
    assert_eq!(due("2026-03-22T23:00:00Z", "2026-03-23T00:00:00Z"), [("2026-03-23T00:00:00Z".to_string(), "far".to_string())]);
    // looked at piece by piece, none is lost or said twice
    let whole = due("2026-03-20T00:00:00Z", "2026-04-20T00:00:00Z");
    let mut pieces = Vec::new();
    let mut from = t("2026-03-20T00:00:00Z");
    while from < t("2026-04-20T00:00:00Z") {
        let to = from.checked_add(jiff::Span::new().minutes(10)).unwrap();
        pieces.extend(reminders(&all, from, to, &berlin(), 100).iter().map(|d| (d.at.to_string(), all[d.event].uid.clone())));
        from = to;
    }
    assert_eq!(pieces, whole);
}

const OUTLOOK: &str = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nPRODID:Microsoft Exchange Server 2010\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:W. Europe Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16010101T030000\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nORGANIZER;CN=Ann Miller:mailto:ann@example.org\r\nATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;CN=\"Bauer; Bob\":mailto:bob\r\n @example.org\r\nDESCRIPTION;LANGUAGE=en-US:Bring\\, please:\\nthe plans\r\nRRULE:FREQ=WEEKLY;UNTIL=20260330T070000Z;INTERVAL=1;BYDAY=MO;WKST=SU\r\nUID:040000008200E00074C5B7101A82E008\r\nSUMMARY;LANGUAGE=en-US:Plans; the big ones\r\nDTSTART;TZID=W. Europe Standard Time:20260309T090000\r\nDTEND;TZID=W. Europe Standard Time:20260309T100000\r\nDTSTAMP:20260301T080000Z\r\nEXDATE;TZID=W. Europe Standard Time:20260316T090000\r\nSEQUENCE:2\r\nSTATUS:CONFIRMED\r\nBEGIN:VALARM\r\nDESCRIPTION:REMINDER\r\nTRIGGER;RELATED=START:-PT15M\r\nACTION:DISPLAY\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[test]
fn an_invitation_from_outlook_reads() {
    let r = read(OUTLOOK.as_bytes());
    assert_eq!((r.method, &r.left_out, r.events.len()), (Method::Request, &vec![], 1));
    let e = &r.events[0];
    assert_eq!((e.title.as_str(), e.notes.as_str(), e.from.as_str(), e.seq), ("Plans; the big ones", "Bring, please:\nthe plans", "ann@example.org", 2));
    assert_eq!(e.when.text(), "2026-03-09T09:00:00|2026-03-09T10:00:00|Europe/Berlin|FREQ=WEEKLY;UNTIL=20260330;BYDAY=MO;WKST=SU");
    assert_eq!((&e.skipped, &e.remind), (&vec![d("2026-03-16")], &vec![15]));
    assert_eq!(e.more, "ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;CN=\"Bauer; Bob\":mailto:bob@example.org");
}

#[test]
fn what_google_and_apple_write_reads() {
    let file = "BEGIN:VCALENDAR\nVERSION:2.0\nX-WR-CALNAME:Ann's\nX-WR-TIMEZONE:Europe/Berlin\nBEGIN:VEVENT\nDTSTART:20260309T080000Z\nDTEND:20260309T090000Z\nUID:1@google.com\nSUMMARY:Utc\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART;VALUE=DATE:20260401\nDTEND;VALUE=DATE:20260403\nUID:2\nSUMMARY:Two days\nTRANSP:TRANSPARENT\nBEGIN:VALARM\nTRIGGER:-P1D\nEND:VALARM\nBEGIN:VALARM\nTRIGGER;VALUE=DATE-TIME:19760401T005545Z\nEND:VALARM\nEND:VEVENT\n\
BEGIN:VEVENT\nUID:3\nSUMMARY:Class\nDTSTART;TZID=America/New_York:20260302T203000\nDURATION:PT1H30M\nRRULE:FREQ=WEEKLY;COUNT=4\nEND:VEVENT\nBEGIN:VEVENT\nUID:3\nSUMMARY:Class\\, moved\nRECURRENCE-ID:20260310T003000Z\nDTSTART;TZID=Europe/Berlin:20260311T203000\nDTEND;TZID=Europe/Berlin:20260311T220000\nEND:VEVENT\nBEGIN:VEVENT\nUID:3\nSTATUS:CANCELLED\nRECURRENCE-ID;TZID=America/New_York:20260316T203000\nDTSTART;TZID=America/New_York:20260316T203000\nEND:VEVENT\n\
BEGIN:VEVENT\nUID:4\nSUMMARY:Minutes\nDTSTART:20260309T080000\nRRULE:FREQ=MINUTELY\nEND:VEVENT\nBEGIN:VEVENT\nUID:5\nSUMMARY:Nowhere\nDTSTART;TZID=Mars/Olympus:20260309T080000\nEND:VEVENT\nBEGIN:VTODO\nUID:6\nEND:VTODO\nEND:VCALENDAR\n";
    let r = read(file.as_bytes());
    assert_eq!((r.name.as_str(), r.method), ("Ann's", Method::None));
    assert_eq!(
        r.events.iter().map(|e| (e.title.as_str(), e.when.text())).collect::<Vec<_>>(),
        [
            ("Utc", "2026-03-09T08:00:00|2026-03-09T09:00:00|Etc/UTC|".to_string()),
            ("Two days", "2026-04-01|2026-04-03||".into()),
            ("Class", "2026-03-02T20:30:00|2026-03-02T22:00:00|America/New_York|FREQ=WEEKLY;UNTIL=20260323".into()),
            ("Class, moved", "2026-03-11T20:30:00|2026-03-11T22:00:00|Europe/Berlin|".into()),
            ("Minutes", "2026-03-09T08:00:00|2026-03-09T08:00:00||".into()),
        ]
    );
    assert_eq!(r.events[3].of, Some(("3".into(), d("2026-03-09"))), "the day on its event's clock, not on its own");
    assert_eq!(r.events[2].skipped, [d("2026-03-16")]);
    assert_eq!(r.events[1].remind, [1440]);
    let said: Vec<_> = r.left_out.iter().map(|l| (l.title.as_str(), l.what)).collect();
    assert_eq!(said, [("", What::Other), ("Two days", What::Remind), ("Minutes", What::Repeat), ("Nowhere", What::Zone)]);
}

#[test]
fn what_is_written_reads_the_same_again() {
    let mut events = vec![
        event("a", "2026-03-09T09:00:00|2026-03-10T01:00:00|Europe/Berlin|FREQ=MONTHLY;INTERVAL=2;UNTIL=20270309;BYDAY=2MO"),
        event("a", "2026-05-12T09:00:00|2026-05-12T10:00:00|Asia/Tokyo|"),
        event("late", "2026-03-09T23:30:00|2026-03-09T23:45:00|America/Los_Angeles|FREQ=DAILY;UNTIL=20260402"),
        event("d", "2026-03-09|2026-03-12||FREQ=YEARLY;UNTIL=20300309"),
        event("h", "2026-03-09T09:00:00|2026-03-09T09:00:00||FREQ=WEEKLY;UNTIL=20260401;BYDAY=MO,WE;WKST=SU"),
        event("u", "2026-03-09T09:00:00|2026-03-09T09:00:00|Etc/UTC|"),
    ];
    events[0].skipped = vec![d("2026-07-13")];
    events[1].of = Some(("a".into(), d("2026-05-11")));
    events[2].title = "Tea; cake, \\n and \"日本\" ".repeat(12).trim().into();
    events[2].notes = "one\n\ntwo\\nthree".into();
    events[2].place = "Long Street 1, Berlin".into();
    events[2].remind = vec![1440, 10, 0, -30];
    events[3].remind = vec![-540];
    events[4].seq = 3;
    events[4].from = "ann@example.org".into();
    events[5].more = "TRANSP:TRANSPARENT\nATTENDEE;CN=\"Bauer; Bob\":mailto:bob@example.org".into();
    let file = write(&events, "Mine, all", "2026-03-01T00:00:00Z".parse().unwrap());
    assert!(file.split("\r\n").all(|l| l.len() <= 75));
    let r = read(file.as_bytes());
    assert_eq!(r.left_out, []);
    assert_eq!((r.name.as_str(), &r.events), ("Mine, all", &events));
    // for a program that does not know the zone: its change to summer
    assert!(file.contains("BEGIN:DAYLIGHT\r\nDTSTART:20260329T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\n"), "{file}");
}

#[test]
fn when_is_whole_or_nothing() {
    for bad in [
        "", "2026-03-09", "2026-03-09T10:00:00|2026-03-09T09:00:00||", "2026-03-09|2026-03-09||", "2026-03-09|2026-03-10T10:00:00||", "2026-03-09|2026-03-10|Europe/Berlin|", "2026-03-09T10:00:00|2026-03-09T11:00:00|Mars|",
        "2026-02-30|2026-03-10||", "0900-03-09|0900-03-10||", "2026-03-09|2026-03-10||FREQ=HOURLY", "2026-03-09|2026-03-10||FREQ=DAILY;COUNT=3", "2026-03-09|2026-03-10|||",
    ] {
        assert_eq!(When::parse(bad), None, "{bad}");
    }
}

#[test]
fn a_full_calendar_is_shown_and_reminded_at_once() {
    let rules = ["", "FREQ=DAILY", "FREQ=WEEKLY;BYDAY=MO,WE,FR", "FREQ=MONTHLY;BYDAY=-1FR", "FREQ=YEARLY"];
    let all: Vec<Event> = (0..20_000).map(|i| {
        let day = date(2010, 1, 1).checked_add(jiff::Span::new().days(i % 5_900)).unwrap();
        let mut e = event("x", &format!("{day}T09:00:00|{day}T10:00:00|Europe/Berlin|{}", if i % 50 == 0 { rules[(i / 50 % 5) as usize] } else { "" }));
        e.uid = i.to_string();
        e.remind = vec![10];
        e
    }).collect();
    let from = std::time::Instant::now();
    let month = seen(&all, d("2026-02-23"), d("2026-04-05"), &TimeZone::get("America/New_York").unwrap());
    let shown = from.elapsed();
    let next = reminders(&all, "2026-03-01T00:00:00Z".parse().unwrap(), "2026-03-02T00:00:00Z".parse().unwrap(), &berlin(), 64);
    println!("a month of 20,000 events: {shown:?}, reminders {:?}, {} seen", from.elapsed() - shown, month.len());
    assert!(month.len() > 3_000 && !next.is_empty());
    let limit = if cfg!(debug_assertions) { 3_000 } else { 100 };
    assert!(from.elapsed().as_millis() < limit, "{:?}", from.elapsed());
}
