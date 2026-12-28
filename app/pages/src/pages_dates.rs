// Dates in a text (docs/design/pages.md, Dates): words that carry the day they
// mean, with a time and when to remind of it if they have one. The words stay
// words, so an app that knows no dates shows them and keeps what they carry
use super::*;

pub(super) const DATE: &str = "date";
/// A person named in the text: their account's key, 32 bytes. The words stay the name it had
pub(super) const PERSON: &str = "mention";
pub(super) fn a_person(v: &str) -> bool { v.len() == 64 && v.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) }

/// The furthest ahead of a date it is reminded of: four weeks, in minutes
const AHEAD: u32 = 28 * 24 * 60;

/// `2026-12-28`, `2026-12-28T15:00`, and either with `/60`: reminded so many minutes before
/// (before nine in the morning, for a day without a time). Of the place the reader is in
pub(super) fn a_date(v: &str) -> bool {
    let (when, before) = v.split_once('/').map_or((v, None), |(w, b)| (w, Some(b)));
    let two = |s: &str, max: u32| s.len() == 2 && s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| n <= max);
    let (day, time) = when.split_once('T').map_or((when, None), |(d, t)| (d, Some(t)));
    let mut d = day.split('-');
    let (Some(y), Some(m), Some(n), None) = (d.next(), d.next(), d.next(), d.next()) else { return false };
    if y.len() != 4 || !y.bytes().all(|c| c.is_ascii_digit()) || !two(m, 12) || !two(n, 31) { return false; }
    let (y, m, n) = (y.parse::<u32>().unwrap_or(0), m.parse::<u32>().unwrap_or(0), n.parse::<u32>().unwrap_or(0));
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let long = match m { 2 => 28 + u32::from(leap), 4 | 6 | 9 | 11 => 30, _ => 31 };
    y >= 1 && m >= 1 && (1..=long).contains(&n)
        && time.is_none_or(|t| t.split_once(':').is_some_and(|(h, m)| two(h, 23) && two(m, 59)))
        && before.is_none_or(|b| !b.is_empty() && b.len() <= 5 && b.bytes().all(|c| c.is_ascii_digit()) && b.parse::<u32>().is_ok_and(|n| n <= AHEAD))
}

/// The day of a date, as a cell keeps it: its midnight in UTC, in ms
pub(super) fn day(v: &str) -> Option<i64> { v.get(..10).and_then(commonty_pages_core::formula::parse_date) }

// the dates in a line, or in its cells, that remind
fn reminding(b: &Block, out: &mut Vec<String>) {
    for v in b.text.iter().filter_map(|s| s.marks.get(DATE)?.as_str()).filter(|v| v.contains('/') && a_date(v)) {
        if !out.iter().any(|o| o == v) { out.push(v.into()); }
    }
    for c in &b.children { reminding(c, out); }
}

/// A line that reminds: its block, its first words, the date
pub(super) type Reminds = (String, String, String);

impl Pages {
    /// Every date that reminds, with its page and the words of its line: the window
    /// keeps the time, as the clock is the reader's. A page is only read again once
    /// it changed
    pub(super) fn reminders(&mut self) -> Value {
        let nodes = self.all_nodes();
        let mut was = std::mem::take(&mut self.reminds);
        let mut all = vec![];
        for (_, n, _) in nodes {
            let Some(id) = unhex(&n.page) else { continue };
            let Some(d) = self.pages.get(&id) else { continue };
            let now = d.version();
            let found = was.remove(&id).filter(|(v, _)| *v == now).unwrap_or_else(|| (now, reminds(d)));
            let of = if n.kind == "database" { "row" } else { "block" };
            all.extend(found.1.iter().map(|(b, words, v)| json!({ "page": n.page, "title": n.title, of: self.known_as(&id, b), "text": words, "date": v })));
            self.reminds.insert(id, found);
        }
        json!({ "reminders": all })
    }
}

fn reminds(d: &Doc) -> Vec<Reminds> {
    // a table's rows: the row, its name, the date
    let schema = d.schema();
    let cols: Vec<&String> = schema.iter().filter(|(_, c)| c["type"] == "date").map(|(k, _)| k).collect();
    if !cols.is_empty() {
        return d.rows().iter().flat_map(|(row, cells)| cols.iter().filter_map(|c| {
            let at = kinds::day_of(cells, c)?["at"].as_str().filter(|v| v.contains('/'))?.to_string();
            let name = match cells.get("name") { Some(commonty_pages_core::formula::Value::Text(t)) => t.chars().take(160).collect(), _ => String::new() };
            Some((row.clone(), name, at))
        }).collect::<Vec<_>>()).collect();
    }
    d.blocks().iter().flat_map(|b| {
        let mut dates = vec![];
        reminding(b, &mut dates);
        let words: String = if dates.is_empty() { String::new() } else { table::words(b).join(" ").chars().take(160).collect() };
        dates.into_iter().map(move |v| (b.id.clone(), words.clone(), v)).collect::<Vec<_>>()
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{edit, first, pages, two};
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use std::collections::BTreeMap;

    #[test]
    fn a_date_is_a_day_there_is() {
        for v in ["2026-12-28", "2028-02-29", "2026-12-28T15:00", "2026-12-28T00:00/0", "2026-12-28/1440", "2026-01-01T23:59/40320"] { assert!(a_date(v), "{v}"); }
        for v in ["", "2026-13-01", "2026-02-29", "2026-00-10", "2026-1-1", "26-12-28", "2026-12-28T24:00", "2026-12-28T9:00", "2026-12-28T", "2026-12-28/", "2026-12-28/-5",
            "2026-12-28/40321", "2026-12-28/+60", "2026-12-28/60/60", "2026-12-28 15:00", "+026-12-28", "2026-12-28-1", "<b>"] { assert!(!a_date(v), "{v}"); }
    }

    #[test]
    fn words_carry_their_day_and_say_when_to_remind() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "Paint by Monday please" },
            { "do": "mark", "block": b, "start": 9, "end": 15, "key": "date", "value": "2026-12-28T15:00/60" }]));
        let spans = |p: &mut Pages, page: &str| p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["spans"].clone();
        let is = json!([{ "text": "Paint by ", "marks": [] }, { "text": "Monday", "marks": [], "date": "2026-12-28T15:00/60" }, { "text": " please", "marks": [] }]);
        assert_eq!(spans(&mut p, &page), is);
        let r = p.handle(&json!({ "do": "reminders" })).unwrap()["reminders"].clone();
        assert_eq!(r, json!([{ "page": page, "title": "", "block": b, "text": "Paint by Monday please", "date": "2026-12-28T15:00/60" }]));
        // a copy has it too, and one without a reminder is not told of
        let copy = p.handle(&json!({ "do": "duplicate", "page": page })).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(spans(&mut p, &copy), is);
        edit(&mut p, &page, json!([{ "do": "mark", "block": b, "start": 9, "end": 15, "key": "date", "value": "2026-12-28" }]));
        assert_eq!(p.handle(&json!({ "do": "reminders" })).unwrap()["reminders"].as_array().unwrap().len(), 1);
        // a line the window made is told of by the name the window gave it
        edit(&mut p, &page, json!([{ "do": "add_block", "after": b, "new": "new-1", "type": "text" }, { "do": "set_text", "block": "new-1", "text": "Friday" },
            { "do": "mark", "block": "new-1", "start": 0, "end": 6, "key": "date", "value": "2027-01-01/0" }]));
        let r = p.handle(&json!({ "do": "reminders" })).unwrap()["reminders"].clone();
        assert!(r.as_array().unwrap().iter().any(|r| r["text"] == "Friday" && r["block"] == "new-1"), "{r}");
        edit(&mut p, &page, json!([{ "do": "delete_block", "block": "new-1" }]));
        // of a page that was deleted, none
        p.handle(&json!({ "do": "delete_page", "page": copy })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "reminders" })).unwrap()["reminders"], json!([]));
        edit(&mut p, &page, json!([{ "do": "mark", "block": b, "start": 9, "end": 15, "key": "date", "on": false }]));
        assert_eq!(spans(&mut p, &page), Value::Null);
        for v in [json!("Monday"), json!(5), json!(true)] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "mark", "block": b, "start": 0, "end": 5, "key": "date", "value": v }] })).is_err());
        }
    }

    // An app without dates opened such a page as another device of the account, typed before
    // and behind the date, made it bold and its line a checkbox, parted the line under it before
    // its date, and saved. The files are what stood in the account then, from
    // `write_for_an_older_app`: by the code of the released 0.14, and of main at 71e2410b8.
    // (what 0.14 moves to a line of its own comes there as words alone, bold and links too)
    #[test]
    fn an_older_app_keeps_the_dates() {
        kept(include_bytes!("../tests/dates-0.14.json"), Value::Null);
        kept(include_bytes!("../tests/dates-main.json"), json!([{ "text": "New Year", "marks": [], "date": "2027-01-01" }]));
    }
    fn shown(saved: &[u8]) -> (Pages, Value) {
        let (_, mb, files) = two();
        let kept: BTreeMap<String, String> = serde_json::from_slice(saved).unwrap();
        for (name, b) in &kept { files.borrow_mut().insert(name.clone(), STANDARD.decode(b).unwrap()); }
        let mut p = Pages::new(mb.device());
        p.pull(&mb).unwrap();
        let page = p.all_nodes()[0].1.page.clone();
        let r = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"].clone();
        (p, r)
    }
    fn kept(saved: &[u8], moved: Value) {
        let (mut p, r) = shown(saved);
        assert_eq!(r[0]["spans"], json!([{ "text": "Now paint by ", "marks": [] }, { "text": "Monday", "marks": ["bold"], "date": "2026-12-28T15:00/60" }, { "text": " please, all", "marks": [] }]));
        assert_eq!((&r[0]["type"], &r[1]["text"]), (&json!("todo"), &json!("Then ")));
        assert_eq!((&r[2]["text"], &r[2]["spans"]), (&json!("New Year"), &moved));
        assert_eq!(p.handle(&json!({ "do": "reminders" })).unwrap()["reminders"].as_array().unwrap().len(), 1);
    }

    // The same with a person named where the date stood, and with the name alone in the line under it
    const ANN: &str = "0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a";
    #[test]
    fn an_older_app_keeps_the_people() {
        for saved in [&include_bytes!("../tests/people-0.14.json")[..], include_bytes!("../tests/people-main.json")] {
            let r = shown(saved).1;
            assert_eq!(r[0]["spans"], json!([{ "text": "Now paint by ", "marks": [] }, { "text": "@annie", "marks": ["bold"], "mention": ANN }, { "text": " please, all", "marks": [] }]));
            assert_eq!((&r[1]["text"], &r[2]["text"]), (&json!("Then "), &json!("New Year")));
        }
    }

    // and with the line under it a button: the older app shows its name, and parts it
    #[test]
    fn an_older_app_keeps_the_buttons() {
        for saved in [&include_bytes!("../tests/button-0.14.json")[..], include_bytes!("../tests/button-main.json")] {
            let r = shown(saved).1;
            assert_eq!((&r[1]["type"], &r[1]["text"], &r[1]["button"]), (&json!("button"), &json!("Then "), &json!("- [ ] Shop")));
            assert_eq!((&r[2]["type"], &r[2]["text"]), (&json!("text"), &json!("New Year")));
        }
    }

    // and with that line a web link's card: the older app shows its title, and parts it
    #[test]
    fn an_older_app_keeps_the_previews() {
        for saved in [&include_bytes!("../tests/preview-0.14.json")[..], include_bytes!("../tests/preview-main.json")] {
            let r = shown(saved).1;
            assert_eq!((&r[1]["type"], &r[1]["text"], &r[1]["preview"]), (&json!("preview"), &json!("Then "), &json!("All about it")));
            assert!(r[1]["name"].as_str().unwrap().ends_with("/preview.jpg") && r[1]["spans"][0]["link"] == "https://example.com/");
            assert_eq!((&r[2]["type"], &r[2]["text"]), (&json!("text"), &json!("New Year")));
        }
    }

    #[test]
    fn a_person_is_an_accounts_key() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "@annie" }, { "do": "mark", "block": b, "start": 0, "end": 6, "key": "mention", "value": ANN }]));
        assert_eq!(p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["spans"], json!([{ "text": "@annie", "marks": [], "mention": ANN }]));
        for v in [json!("annie"), json!(ANN.to_uppercase()), json!(&ANN[1..]), json!(true)] {
            assert!(p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "mark", "block": b, "start": 0, "end": 5, "key": "mention", "value": v }] })).is_err());
        }
    }

    #[test]
    #[ignore = "writes the files an older app is given"]
    fn write_for_an_older_app() {
        let (mut ma, _, files) = two();
        let mut p = Pages::new(ma.device());
        let (page, b) = first(&mut p);
        let (word, key, v, v2) = if std::env::var("PEOPLE").is_ok() { ("@annie", PERSON, ANN, ANN) } else { ("Monday", DATE, "2026-12-28T15:00/60", "2027-01-01") };
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": format!("Paint by {word} please") },
            { "do": "mark", "block": b, "start": 9, "end": 15, "key": key, "value": v },
            { "do": "add_block", "after": b, "new": "w", "type": "text" }, { "do": "set_text", "block": "w", "text": "Then New Year" },
            { "do": "mark", "block": "w", "start": 5, "end": 13, "key": key, "value": v2 }]));
        if std::env::var("BUTTON").is_ok() { edit(&mut p, &page, json!([{ "do": "set_prop", "block": "w", "key": "button", "value": "- [ ] Shop" }])); }
        if std::env::var("PREVIEW").is_ok() {
            edit(&mut p, &page, json!([{ "do": "mark", "block": "w", "start": 0, "end": 13, "key": "link", "value": "https://example.com/" },
                { "do": "set_prop", "block": "w", "key": "preview", "value": "All about it" }, { "do": "set_prop", "block": "w", "key": "name", "value": format!(".commonty/pages/{page}/f/0123456789abcdef/preview.jpg") }]));
        }
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("DATES").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }

    // An app without own icons gave the first page another name and a page inside it, and the
    // second another icon. The files are what stood in the account then, from
    // `write_own_icons`: by the code of the released 0.14, and of main at f1f0b48a4
    #[test]
    fn an_older_app_keeps_the_own_icons() {
        for saved in [&include_bytes!("../tests/icons-0.14.json")[..], include_bytes!("../tests/icons-main.json")] {
            let mut p = shown(saved).0;
            let t = p.handle(&json!({ "do": "open" })).unwrap()["tree"].clone();
            let of = |title: &str| t.as_array().unwrap().iter().find(|n| n["title"] == title).unwrap_or_else(|| panic!("{t}")).clone();
            let (home, trip) = (of("Our home"), of("Trip"));
            assert_eq!(home["icon"], "🏠");
            assert!(files::a_picture(home["own"].as_str().unwrap()), "{home}");
            assert_eq!((&trip["icon"], &trip["own"]), (&json!("🚀"), &Value::Null), "what was chosen there holds");
            assert_eq!(of("")["parent"], home["id"]);
        }
    }

    #[test]
    #[ignore = "writes the files an older app is given"]
    fn write_own_icons() {
        let (mut ma, _, files) = two();
        let mut p = Pages::new(ma.device());
        let (home, _) = first(&mut p);
        let trip = p.handle(&json!({ "do": "add_page", "section": "private", "title": "Trip" })).unwrap()["id"].as_str().unwrap().to_string();
        for (page, title, icon) in [(&home, "Home", "🏠"), (&trip, "Trip", "✈️")] {
            let own = file_path(page, &format!("{}.png", "0a".repeat(16))).unwrap();
            edit(&mut p, page, json!([{ "do": "set_title", "title": title }, { "do": "set_icon", "icon": icon }, { "do": "set_icon", "own": own }]));
        }
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("ICONS").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }
}
