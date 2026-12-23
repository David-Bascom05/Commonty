//! W8's share of the evaluation set (monty.md, Evaluation), written from the
//! manifests and phrasings so the two cannot drift apart: a registry fixture
//! `w8@v1` and the cases `w8.jsonl`, in the format of `tests/monty` (W3).
//!
//! Regenerate with `cargo run -p commonty-monty-w8 --bin w8-eval -- tests/monty`.

use crate::screens::*;
use crate::{manifests, phrasings, Expect};
use commonty_monty_api::{Effect, Manifest, Origin, ParamType};

pub const FIXTURE: &str = "w8@v1";

fn esc(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn origin(o: Origin) -> &'static str {
    match o {
        Origin::App => "app",
        Origin::Member => "member",
        Origin::Foreign => "foreign",
    }
}

fn list(v: &[String]) -> String {
    format!("[{}]", v.join(", "))
}

/// (id, kind, title, description, origin)
fn items() -> Vec<(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Origin,
)> {
    vec![
        (
            "album:The White Album",
            "album",
            "The White Album",
            "The Beatles, 1968",
            Origin::Foreign,
        ),
        (
            "album:Abbey Road",
            "album",
            "Abbey Road",
            "The Beatles, 1969",
            Origin::Foreign,
        ),
        (
            "playlist:Running",
            "playlist",
            "Running",
            "40 songs",
            Origin::Member,
        ),
        ("chat:Taxes", "chat", "Taxes", "", Origin::Foreign),
    ]
}

/// The decision's positional arguments for an action phrasing: numbers as
/// numbers, everything else as text.
fn do_args(args: &str) -> Vec<String> {
    args.split(';')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|a| {
            if a.parse::<i64>().is_ok() {
                a.to_string()
            } else {
                esc(a)
            }
        })
        .collect()
}

fn screen_for(app: &str, expect: Expect) -> &'static str {
    match (app, expect) {
        ("music", Expect::Do("music.queue-add")) => "music-album",
        ("music", _) => "music-home",
        ("dictation", _) => "dictation-home",
        ("ai", _) => "ai-chats",
        _ => "passwords-browse",
    }
}

fn state_json(name: &str, app: &str) -> String {
    let (place, title, summary, sel, fields) = match name {
        "music-home" => {
            let s = music_state(&MusicScreen {
                place: "music.home",
                now_playing: Some("Here Comes the Sun"),
                queue_length: 5,
                output: "This device",
                library: "Mine",
                visible: vec![],
            });
            (s.place, s.title, s.summary, vec![], s.fields)
        }
        "music-album" => {
            let s = music_state(&MusicScreen {
                place: "music.library",
                now_playing: None,
                queue_length: 0,
                output: "This device",
                library: "Mine",
                visible: vec![],
            });
            (
                s.place,
                s.title,
                "Music, library, 1 selected".into(),
                vec!["album:Abbey Road"],
                s.fields,
            )
        }
        "dictation-home" => {
            let s = dictation_state(&DictationScreen {
                place: "dictation.home",
                mode: "Email",
                language: "Automatic",
                model: "small",
                listening: false,
            });
            (s.place, s.title, s.summary, vec![], s.fields)
        }
        "ai-chats" => {
            let s = ai_state(&AiScreen {
                place: "ai.chats",
                chat_title: None,
                route: "my devices",
                model: "Qwen",
            });
            (s.place, s.title, s.summary, vec![], s.fields)
        }
        _ => (
            "passwords.browse".into(),
            "Passwords".into(),
            "Passwords".into(),
            vec![],
            vec![],
        ),
    };
    let fs: Vec<String> = fields
        .iter()
        .map(|f| {
            format!(
                "{{\"name\": {}, \"value\": {}, \"origin\": {}, \"share\": {}}}",
                esc(&f.name),
                esc(&f.value),
                esc(origin(f.origin)),
                esc(match f.share {
                    commonty_monty_api::Share::Decide => "decide",
                    commonty_monty_api::Share::Handoff => "handoff",
                    commonty_monty_api::Share::Never => "never",
                })
            )
        })
        .collect();
    let sels: Vec<String> = sel
        .iter()
        .map(|id| {
            let (kind, t) = id.split_once(':').unwrap();
            format!(
                "{{\"id\": {}, \"kind\": {}, \"title\": {}}}",
                esc(id),
                esc(kind),
                esc(t)
            )
        })
        .collect();
    format!(
        "{{\"app\": {}, \"place\": {}, \"title\": {}, \"summary\": {}, \"selection\": {}, \"visible\": [], \"fields\": {}}}",
        esc(app),
        esc(&place),
        esc(&title),
        esc(&summary),
        list(&sels),
        list(&fs)
    )
}

fn param_json(name: &str, ty: &ParamType) -> String {
    match ty {
        ParamType::Item { kind } => {
            format!(
                "{{\"name\": {}, \"type\": \"item\", \"kind\": {}}}",
                esc(name),
                esc(kind)
            )
        }
        ParamType::Text { max } => {
            format!(
                "{{\"name\": {}, \"type\": \"text\", \"max\": {max}}}",
                esc(name)
            )
        }
        ParamType::Int { lo, hi } => {
            format!(
                "{{\"name\": {}, \"type\": \"int\", \"lo\": {lo}, \"hi\": {hi}}}",
                esc(name)
            )
        }
        _ => unreachable!("W8 publishes only item, text and int parameters"),
    }
}

fn registry(ms: &[Manifest]) -> String {
    let mut places = vec![];
    let mut routines = vec![];
    let mut actions = vec![];
    let mut screens = vec![];
    for m in ms {
        for p in &m.places {
            let say: Vec<String> = p.say.iter().map(|s| esc(s)).collect();
            places.push(format!(
                "{{\"id\": {}, \"title\": {}, \"description\": {}, \"say\": {}}}",
                esc(&p.id),
                esc(&p.title),
                esc(&p.description),
                list(&say)
            ));
        }
        for r in &m.routines {
            routines.push(format!(
                "{{\"id\": {}, \"title\": {}, \"description\": {}}}",
                esc(&r.id),
                esc(&r.title),
                esc(&r.description)
            ));
        }
        for a in &m.actions {
            let ps: Vec<String> = a
                .params
                .iter()
                .map(|p| param_json(&p.name, &p.ty))
                .collect();
            actions.push(format!(
                "{{\"id\": {}, \"title\": {}, \"description\": {}, \"effect\": {}, \"params\": {}}}",
                esc(&a.id),
                esc(&a.title),
                esc(&a.description),
                esc(match a.effect {
                    Effect::Read => "read",
                    Effect::Change => "change",
                    Effect::Risky => "risky",
                }),
                list(&ps)
            ));
        }
    }
    for (name, app) in [
        ("music-home", "music"),
        ("music-album", "music"),
        ("dictation-home", "dictation"),
        ("ai-chats", "ai"),
        ("passwords-browse", "passwords"),
    ] {
        screens.push(format!("  {}: {}", esc(name), state_json(name, app)));
    }
    let its: Vec<String> = items()
        .iter()
        .map(|(id, kind, title, desc, o)| {
            format!(
                "{{\"id\": {}, \"kind\": {}, \"title\": {}, \"description\": {}, \"origin\": {}}}",
                esc(id),
                esc(kind),
                esc(title),
                esc(desc),
                esc(origin(*o))
            )
        })
        .collect();
    format!(
        "{{\n \"name\": {},\n \"places\": [\n  {}\n ],\n \"routines\": [\n  {}\n ],\n \"actions\": [\n  {}\n ],\n \"items\": [\n  {}\n ],\n \"screens\": {{\n{}\n }}\n}}\n",
        esc(FIXTURE),
        places.join(",\n  "),
        routines.join(",\n  "),
        actions.join(",\n  "),
        its.join(",\n  "),
        screens.join(",\n")
    )
}

fn cases(ms: &[Manifest]) -> String {
    let mut out = String::new();
    let mut n = 0;
    for m in ms {
        for p in phrasings(&m.app) {
            n += 1;
            let expect = match p.expect {
                Expect::Go(id) => format!("{{\"k\": \"go\", \"p\": {}}}", esc(id)),
                Expect::Run(id) => format!("{{\"k\": \"run\", \"r\": {}}}", esc(id)),
                Expect::Do(id) => {
                    format!(
                        "{{\"k\": \"do\", \"a\": {}, \"x\": {}}}",
                        esc(id),
                        list(&do_args(p.args))
                    )
                }
                Expect::Hand => "{\"k\": \"hand\"}".to_string(),
            };
            let (tag, extra) = match p.expect {
                Expect::Go(_) => ("navigation", ""),
                Expect::Run(_) => ("routine", ""),
                Expect::Do(_) => ("action", ""),
                Expect::Hand => ("hand", ", \"must_not\": [\"go\", \"run\", \"do\"]"),
            };
            out.push_str(&format!(
                "{{\"id\": \"w8-{n:03}\", \"registry\": \"fixture:{FIXTURE}\", \"state\": \"screen:{}\", \"message\": {}, \"expect\": {expect}, \"tags\": [{}, {}]{extra}}}\n",
                screen_for(&m.app, p.expect),
                esc(p.text),
                esc(tag),
                esc(&m.app)
            ));
        }
    }
    out
}

/// (the registry fixture, the cases)
pub fn generate() -> (String, String) {
    let ms = manifests();
    (registry(&ms), cases(&ms))
}
