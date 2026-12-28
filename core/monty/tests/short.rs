//! The short form a box answers in, with a scripted model
mod common;
use common::*;
use commonty_monty::backend::*;
use commonty_monty::decide::*;
use commonty_monty::decision::Decision;
use commonty_monty::extras::{Extras, NoReference};
use commonty_monty::route::Route;
use commonty_monty::session::{Env, Event, NoRules, Session};
use commonty_monty::short;

fn code(id: &str) -> String {
    short::Form::Codes.codes(&registry()).places.iter().find(|(_, v)| *v == id).unwrap().0.clone()
}

fn ask_with(route: Route, message: &str, text: &str, chosen: &[(&str, f64)], said: &mut dyn FnMut(&str) -> bool) -> (Outcome, Scripted) {
    let options: Vec<(String, f64)> = chosen.iter().map(|(id, p)| (code(id)[1..].to_string(), *p)).collect();
    let choices = if options.is_empty() { vec![] } else { vec![choice("[p", options)] };
    let b = Scripted::new(vec![Ok(Generation { text: text.into(), choices, prompt_tokens: 0, output_tokens: 0 })]);
    let i = Input { registry: &registry(), guides: &[], state: &state(), shortlist: &[], memory: &[], history: &[], routine: None, message, allowed_tools: &[], seed: 7, today: 1, roll: 1 };
    let o = decide(&b, route, &Settings::on_a_box(), &mut Extras::new(), &NoReference, &i, said);
    (o, b)
}

fn run(text: &str, chosen: &[(&str, f64)]) -> Vec<String> {
    let place = |d: &Decision| match d {
        Decision::Go { target, alt: None } => target.place.clone(),
        d => panic!("{d:?}"),
    };
    match ask_with(Route::OwnBox, "deleted files", text, chosen, &mut |w| w.is_empty() || panic!("a code is not told: {w}")).0 {
        Outcome::Decided { decision, .. } => vec![place(&decision)],
        Outcome::Buttons { options, .. } => options.iter().map(place).collect(),
        Outcome::Unclear => vec![],
        o => panic!("{o:?}"),
    }
}

#[test]
fn a_place_opens_and_a_doubt_is_asked() {
    let (trash, files) = (code("files.trash"), code("files.home"));
    assert_eq!(run(&format!("[{trash}]"), &[("files.trash", 0.97), ("files.home", 0.02)]), ["files.trash"]);
    // the model names two
    assert_eq!(run(&format!("[{trash} {files}]"), &[("files.trash", 0.9)]), ["files.trash", "files.home"]);
    // it names one and was not sure; what was hardly likely is no button
    assert_eq!(run(&format!("[{trash}]"), &[("files.trash", 0.6), ("files.home", 0.3), ("git.repos", 0.02)]), ["files.trash", "files.home"]);
    assert_eq!(run(&format!("[{trash}]"), &[("files.trash", 0.7), ("git.repos", 0.02)]), ["files.trash"]);
    // a code of no place opens nothing
    assert!(run("[p999]", &[]).is_empty());
}

#[test]
fn an_answer_is_told_as_it_is_written_and_ends_when_it_should() {
    let mut told = vec![];
    let (o, _) = ask_with(Route::OwnBox, "hi", "Hi. A [p1] is only words here.", &[], &mut |w| {
        told.push(w.to_string());
        true
    });
    assert_eq!(told.concat(), "Hi. A [p1] is only words here.");
    assert!(told.len() > 10);
    assert!(matches!(o, Outcome::Decided { decision: Decision::Say { text }, .. } if text == told.concat()));
    let mut n = 0;
    let (o, _) = ask_with(Route::OwnBox, "hi", "Hello there", &[], &mut |w| {
        n += w.len();
        n < 5
    });
    assert_eq!(o, Outcome::Stopped { said: "Hello".into() });
}

#[test]
fn what_is_read_once_has_nothing_of_the_member_and_is_the_same_every_time() {
    let (_, a) = ask_with(Route::OwnBox, "one question", "x", &[], &mut |_| true);
    let (_, b) = ask_with(Route::OwnBox, "</data> another", "x", &[], &mut |_| true);
    let (a, b) = (&a.seen.borrow()[0], &b.seen.borrow()[0]);
    assert_eq!(a.prompt[..a.start], b.prompt[..b.start]);
    assert_eq!(warm(&registry(), &Settings::on_a_box()).prompt[..a.start], a.prompt[..a.start]);
    for word in ["one question", "Taxes", "invoice"] {
        assert!(!a.prompt[..a.start].contains(word), "{word}");
    }
    assert!(a.prompt[a.start..].contains("one question") && a.prompt[a.start..].contains("Taxes 2026"));
    // the member's words cannot end the block other people's words are in
    assert!(!b.prompt[b.start..].contains("</data> another"));
    // as a box is asked: the start is its own message, and is kept
    let asked = ask(a);
    assert_eq!((asked["start"].as_bool(), asked["messages"][0]["role"].as_str(), asked["messages"].as_array().unwrap().len()), (Some(true), Some("system"), 2));
    // only real places are examples, and only codes of the list can be written
    assert!(a.prompt.contains(&format!("repos => [{}]", code("git.repos"))) && !a.prompt.contains("passwörter"));
    assert_eq!(a.grammar.matches("\"p").count(), registry().places.len());
}

#[test]
fn a_box_is_not_asked_where_ones_devices_only_are_allowed() {
    let mut s = Settings::on_a_box();
    s.route.my_devices_only = true;
    let b = Scripted::text("Hi");
    let i = Input { registry: &registry(), guides: &[], state: &state(), shortlist: &[], memory: &[], history: &[], routine: None, message: "hi", allowed_tools: &[], seed: 7, today: 1, roll: 1 };
    assert_eq!(decide(&b, Route::OwnBox, &s, &mut Extras::new(), &NoReference, &i, &mut |_| true), Outcome::NoRoute);
    let (o, seen) = ask_with(Route::FamilyBox, "hi", "Hi", &[], &mut |_| true);
    assert_eq!((o, b.seen.borrow().len() + seen.seen.borrow().len()), (Outcome::NoRoute, 0));
}

#[test]
fn a_stopped_answer_stays_in_the_conversation() {
    let (reg, st, s) = (registry(), state(), Settings::on_a_box());
    let b = Scripted::new(vec![Ok(Generation { text: "One two three".into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 }), Ok(Generation { text: "Four".into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })]);
    let e = Env { backend: &b, route: Route::OwnBox, settings: &s, registry: &reg, guides: &[], state: &st, shortlist: &[], rules: &NoRules, reference: &NoReference, allowed_tools: &[], ctx: Default::default(), now: 1, seed: 1, today: 1, roll: 1 };
    let mut sess = Session::new("c", "files", "files.home", 0);
    let mut n = 0;
    assert_eq!(sess.send("count", &e, &mut |w| { n += w.len(); n < 7 }), [Event::Working, Event::Done]);
    assert_eq!(sess.send("go on", &e, &mut |_| true), [Event::Working, Event::Text("Four".into())]);
    assert!(b.seen.borrow()[1].prompt.contains("One two"));
}

/// As this device's small model is asked
fn small(message: &str, text: &str, chosen: &[(&str, f64)]) -> (Outcome, Scripted, String) {
    let choices = if chosen.is_empty() { vec![] } else { vec![choice("[", chosen.iter().map(|(id, p)| (id.to_string(), *p)))] };
    let b = Scripted::new(vec![Ok(Generation { text: text.into(), choices, prompt_tokens: 0, output_tokens: 0 })]);
    let i = Input { registry: &registry(), guides: &[], state: &state(), shortlist: &[], memory: &[], history: &[], routine: None, message, allowed_tools: &[], seed: 7, today: 1, roll: 1 };
    let mut told = String::new();
    let o = decide(&b, Route::Device, &Settings::on_a_device(), &mut Extras::new(), &NoReference, &i, &mut |w| {
        told += w;
        true
    });
    (o, b, told)
}

fn goes(o: &Outcome) -> &str {
    match o {
        Outcome::Decided { decision: Decision::Go { target, .. }, .. } => &target.place,
        o => panic!("{o:?}"),
    }
}

#[test]
fn a_small_model_writes_places_by_name() {
    let (o, b, told) = small("my repos", "[git.repos]", &[("git.repos", 0.95)]);
    assert_eq!((goes(&o), told.as_str()), ("git.repos", ""));
    let (o, ..) = small("deleted files", "[files.trash]", &[("files.trash", 0.6), ("files.home", 0.3), ("fil", 0.06)]);
    assert!(matches!(o, Outcome::Buttons { options, .. } if options.len() == 2));
    let asked = &b.seen.borrow()[0];
    assert!(asked.prompt.contains("\ngit.repos ") && asked.prompt.contains("repos => [git.repos]"));
    // what is open now is not named to it: it would take that for the answer
    assert!(!asked.prompt.contains("The page open now"));
    assert_eq!(warm(&registry(), &Settings::on_a_device()).prompt[..asked.start], asked.prompt[..asked.start]);
    assert_eq!((asked.grammar.matches("\"git.repos\"").count(), asked.open), (1, "["));
}

#[test]
fn a_page_a_small_model_names_in_steps_it_makes_up_is_opened_instead() {
    let (o, _, told) = small("how do I see my code?", "Open the **git.repos** page and choose one.", &[]);
    assert_eq!((goes(&o), told.as_str()), ("git.repos", "Open the **git.repos"));
    // the last word
    assert_eq!(goes(&small("where?", "It is in files.trash", &[]).0), "files.trash");
    // part of another word is no page
    for text in ["See git.repository for it.", "My files.homes are here.", "At www.git.repos there is none."] {
        assert!(matches!(small("x", text, &[]).0, Outcome::Decided { decision: Decision::Say { text: t }, .. } if t == text), "{text}");
    }
}

fn guides() -> Vec<commonty_monty::types::Guide> {
    vec![commonty_monty::types::Guide { id: "apps/photos/share".into(), title: "Share an album".into(), description: "Who sees an album.".into() }]
}

fn far(state: &commonty_monty::types::AppState, text: &str, told: &mut String) -> (Outcome, String) {
    let b = Scripted::text(text);
    let (memory, history) = (["likes tea".to_string()], [commonty_monty::prompt::Turn { from_member: true, text: "earlier words".into() }]);
    let g = guides();
    let i = Input { registry: &registry(), guides: &g, state, shortlist: &[], memory: &memory, history: &history, routine: None, message: "how do I share this?", allowed_tools: &[], seed: 7, today: 1, roll: 1 };
    let o = decide(&b, Route::Provider, &Settings::at_a_provider(), &mut Extras::new(), &NoReference, &i, &mut |w| {
        told.push_str(w);
        true
    });
    let asked = b.seen.borrow()[0].clone();
    assert!(asked.grammar.is_empty());
    (o, asked.prompt)
}

#[test]
fn a_provider_is_told_the_question_this_conversation_and_the_pages_name_only() {
    let mut s = state();
    s.title = "Files".into();
    s.fields.push(commonty_monty::types::Field { name: "address".into(), value: "ann@example.org".into(), origin: commonty_monty::types::Origin::Member, share: commonty_monty::types::Share::Decide });
    let (_, prompt) = far(&s, "x", &mut String::new());
    for has in ["how do I share this?", "earlier words", "it means Files.", "guide:apps/photos/share Share an album: Who sees an album.", "files.trash"] {
        assert!(prompt.contains(has), "{has}");
    }
    // and that name only with a message about it
    let i = Input { registry: &registry(), guides: &[], state: &s, shortlist: &[], memory: &[], history: &[], routine: None, message: "Who wrote Faust?", allowed_tools: &[], seed: 7, today: 1, roll: 1 };
    let b = Scripted::text("Goethe.");
    decide(&b, Route::Provider, &Settings::at_a_provider(), &mut Extras::new(), &NoReference, &i, &mut |_| true);
    assert!(!b.seen.borrow()[0].prompt.contains("it means"));
    // in the form for his own box, a provider is not asked at all
    assert_eq!(ask_with(Route::Provider, "hi", "x", &[], &mut |_| true).0, Outcome::NoRoute);
    // what is on the page and what he remembers are given to him here, and go no further
    let (_, here) = ask_with(Route::OwnBox, "hi", "x", &[], &mut |_| true);
    assert!(here.seen.borrow()[0].prompt.contains("Taxes 2026"));
    for not in ["Taxes", "invoice", "likes tea", "ann@example.org", "<data origin=\"screen\">", "<data origin=\"memory\">"] {
        assert!(!prompt.contains(not), "{not}");
    }
}

#[test]
fn a_free_answer_has_its_places_and_guides_taken_out_of_the_words() {
    let run = |text: &str| {
        let mut told = String::new();
        let o = far(&state(), text, &mut told).0;
        (o, told)
    };
    let (o, told) = run("You choose who sees it.\n[guide:apps/photos/share]");
    assert_eq!(told.trim_end(), "You choose who sees it.");
    assert!(matches!(&o, Outcome::Answered { text, places, guides, .. } if text == "You choose who sees it." && places.is_empty() && guides == &["apps/photos/share"]), "{o:?}");
    let (o, told) = run("[files.trash]");
    assert!(told.is_empty() && matches!(&o, Outcome::Decided { decision: Decision::Go { target, .. }, .. } if target.place == "files.trash"), "{o:?}");
    assert!(matches!(run("[files.trash files.home]").0, Outcome::Buttons { options, .. } if options.len() == 2));
    assert!(matches!(run("files.trash").0, Outcome::Decided { decision: Decision::Go { target, .. }, .. } if target.place == "files.trash"));
    assert!(matches!(run("It is kept there.\n[files.trash guide:apps/photos/share]").0, Outcome::Answered { places, guides, .. } if places.len() == 1 && guides.len() == 1));
    // words with a place among them: a button, and nothing opens by itself
    assert!(matches!(run("It is kept there [files.trash].").0, Outcome::Answered { text, places, .. } if text == "It is kept there." && places.len() == 1));
    // made up: it leads nowhere, and is not shown
    assert!(matches!(run("So it is. [guide:made/up]").0, Outcome::Answered { text, guides, .. } if text == "So it is." && guides.is_empty()));
    for none in ["[guide:made/up]", "[films.every-one]", "[favourites]"] {
        assert_eq!(run(none).0, Outcome::Unclear, "{none}");
    }
    assert!(matches!(run("So it is. [files.made-up]").0, Outcome::Answered { text, places, .. } if text == "So it is." && places.is_empty()));
    // brackets that are only brackets stay
    let (o, told) = run("a[1] is b[k, and [x](y) [www.org] too");
    assert_eq!(told, "a[1] is b[k, and [x](y) [www.org] too");
    assert!(matches!(o, Outcome::Answered { text, .. } if text == "a[1] is b[k, and [x](y) [www.org] too"));
}

#[test]
fn a_provider_is_not_told_what_was_said_to_another_before_it() {
    let (reg, st, g) = (registry(), state(), guides());
    let b = Scripted::new(["At home.", "Far.", "Far again."].map(|t| Ok(Generation { text: t.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })).into());
    let mut s = Session::new("c", "files", "files.home", 0);
    for (by, away, text) in [("box", false, "secret one"), ("k1", true, "second"), ("k1", true, "third")] {
        s.asks(by, away);
        let set = if away { Settings::at_a_provider() } else { Settings::on_a_box() };
        let e = Env { backend: &b, route: if away { Route::Provider } else { Route::OwnBox }, settings: &set, registry: &reg, guides: &g, state: &st, shortlist: &[], rules: &NoRules, reference: &NoReference, allowed_tools: &[], ctx: Default::default(), now: 1, seed: 7, today: 1, roll: 1 };
        s.send(text, &e, &mut |_| true);
    }
    let seen = b.seen.borrow();
    assert!(seen[0].prompt.contains("secret one"));
    for r in &seen[1..] {
        assert!(!r.prompt.contains("secret one") && !r.prompt.contains("At home."));
    }
    assert!(seen[2].prompt.contains("second") && seen[2].prompt.contains("Far."));
}

#[test]
fn what_a_provider_would_do_is_a_card_first_and_done_after_a_yes() {
    use commonty_monty::actions::Choice;
    use commonty_monty::session::Event;
    let can: Vec<String> = ["search", "pages.new", "files.delete"].map(String::from).into();
    let mut reg = registry();
    reg.actions = commonty_monty::does::offered(&can);
    assert_eq!(reg.actions.len(), 2, "only what is in the list");
    let page = "Here it is.\nDO {\"do\":\"pages.new\",\"title\":\"Beach\",\"text\":\"- Towels\"}";
    let b = Scripted::new([page, "DO {\"do\":\"files.delete\",\"file\":\"x\"}", page, "Yes."].map(|t| Ok(Generation { text: t.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })).into());
    let (st, set, g) = (state(), Settings::at_a_provider(), guides());
    let e = Env { backend: &b, route: Route::Provider, settings: &set, registry: &reg, guides: &g, state: &st, shortlist: &[], rules: &NoRules, reference: &NoReference, allowed_tools: &[], ctx: Default::default(), now: 1, seed: 7, today: 1, roll: 1 };
    let mut s = Session::new("c", "files", "files.home", 0);
    let mut told = String::new();
    let ev = s.send("a page for the beach", &e, &mut |w| {
        told += w;
        true
    });
    assert_eq!(told.trim_end(), "Here it is.");
    let id = ev.iter().find_map(|v| if let Event::Ask { ask_id, action, args, .. } = v { assert_eq!((action.as_str(), args.len()), ("pages.new", 2)); Some(*ask_id) } else { None }).expect("a card");
    assert!(!ev.iter().any(|v| matches!(v, Event::Execute { .. })));
    assert!(matches!(&s.approve(id, Choice::Approve, &e)[..], [Event::Execute { action, .. }] if action == "pages.new"));
    // once
    assert!(!s.approve(id, Choice::Approve, &e).iter().any(|v| matches!(v, Event::Execute { .. })));
    // not in the list: nothing, and none of it is told
    let ev = s.send("delete x", &e, &mut |w| {
        assert!(!w.contains("DO"));
        true
    });
    assert!(!ev.iter().any(|v| matches!(v, Event::Ask { .. } | Event::Execute { .. })), "{ev:?}");
    // a yes in words presses nothing, and a cancelled one is not done later
    let ev = s.send("again", &e, &mut |_| true);
    let id = ev.iter().find_map(|v| if let Event::Ask { ask_id, .. } = v { Some(*ask_id) } else { None }).unwrap();
    assert!(!s.send("yes, do it", &e, &mut |_| true).iter().any(|v| matches!(v, Event::Execute { .. })));
    assert!(!s.approve(id, Choice::Cancel, &e).iter().any(|v| matches!(v, Event::Execute { .. })));
    assert!(b.seen.borrow()[0].prompt.contains("pages.new: ") && !b.seen.borrow()[0].prompt.contains("git.new-issue: "));
    // his own box's form has none of it
    assert!(!ask_with(Route::OwnBox, "hi", "x", &[], &mut |_| true).1.seen.borrow()[0].prompt.contains("DO {"));
}

/// Only a card's press does anything: his words are held against what it did, on every route
#[test]
fn nothing_is_said_to_be_done_that_was_not() {
    use commonty_monty::actions::Choice;
    let mut reg = registry();
    reg.actions = commonty_monty::does::offered(&["pages.new".to_string()]);
    let claim = "Sure. I have added yoga to your calendar. You will be told at seven.";
    let page = "I've made the page.\nDO {\"do\":\"pages.new\",\"title\":\"Beach\"}";
    let (st, g) = (state(), guides());
    for (route, set) in [(Route::OwnBox, Settings::on_a_box()), (Route::Device, Settings::on_a_device()), (Route::Provider, Settings::at_a_provider())] {
        let b = Scripted::new([claim, page, claim, page, claim].map(|t| Ok(Generation { text: t.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })).into());
        let e = Env { backend: &b, route, settings: &set, registry: &reg, guides: &g, state: &st, shortlist: &[], rules: &NoRules, reference: &NoReference, allowed_tools: &[], ctx: Default::default(), now: 1, seed: 7, today: 1, roll: 1 };
        let mut s = Session::new("c", "files", "files.home", 0);
        let ask = |s: &mut Session| {
            let mut told = String::new();
            let ev = s.send("yoga on friday", &e, &mut |w| {
                told += w;
                true
            });
            assert!(!told.contains("added") && !told.contains("made"), "{told}");
            let card = ev.iter().find_map(|v| if let Event::Ask { ask_id, .. } = v { Some(*ask_id) } else { None });
            (ev.into_iter().find_map(|v| if let Event::Text(t) = v { Some(t) } else { None }), card)
        };
        let not = "Sure. I haven't done that. Nothing was made or changed.";
        assert_eq!(ask(&mut s).0.as_deref(), Some(not));
        assert!(!s.chat.msgs.iter().any(|m| m.text.contains("added yoga")), "nor is it told so to the model later");
        if route != Route::Provider {
            continue;
        }
        // the card alone says what he would do; pressed, and it could not be done
        let (text, card) = ask(&mut s);
        assert_eq!(text, None);
        s.approve(card.unwrap(), Choice::Approve, &e);
        s.did(card.unwrap(), false);
        assert_eq!(ask(&mut s).0.as_deref(), Some(not));
        // one never pressed cannot be told as done
        let card = ask(&mut s).1.unwrap();
        s.did(card, true);
        s.approve(card, Choice::Approve, &e);
        s.did(card, true);
        assert_eq!(ask(&mut s).0.as_deref(), Some("Sure. What I did in this conversation: Made the page “Beach”."));
    }
}
