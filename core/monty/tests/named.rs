//! A message that is only a page's name
mod common;
use common::*;
use commonty_monty::backend::Scripted;
use commonty_monty::decide::*;
use commonty_monty::decision::Decision;
use commonty_monty::extras::{Extras, NoReference};
use commonty_monty::route::Route;

#[test]
fn a_places_name_alone_opens_it_with_no_model() {
    let mut reg = registry();
    let place = |id: &str, title: &str, say: &[&str]| commonty_monty::types::Place { id: id.into(), title: title.into(), description: "x".into(), aliases: say.iter().map(|s| s.to_string()).collect() };
    reg.places = vec![place("mail.inbox", "Inbox", &["my mail"]), place("projects.inbox", "Inbox", &["notifications"]), place("mail.compose", "New email", &["compose", "new message"]), place("pages.home", "Pages", &["my notes"])];
    let to = |m: &str| match commonty_monty::named::named(&reg, m) {
        Some(Decision::Go { target, .. }) => target.place,
        _ => String::new(),
    };
    for (m, id) in [("compose", "mail.compose"), ("Open my notes, please!", "pages.home"), ("okay so take me to the new message page", "mail.compose"), ("MAIL", "mail.inbox"), ("notifications", "projects.inbox"),
        // two have the name, or it is part of something said
        ("inbox", ""), ("open my inbox", ""), ("compose a poem about mail", ""), ("how do I share my notes?", ""), ("", ""), ("open", ""), ("open the", ""), ("?!", "")] {
        assert_eq!(to(m), id, "{m}");
    }
    // nobody is asked, and it works with no box
    let b = Scripted::text("no");
    let i = Input { registry: &reg, state: &state(), shortlist: &[], memory: &[], history: &[], routine: None, message: "my notes", allowed_tools: &[], seed: 7, today: 1, roll: 1 };
    let mut s = Settings::default();
    s.route.my_devices_only = true;
    let o = decide(&b, Route::OwnBox, &s, &mut Extras::new(), &NoReference, &i);
    assert!(matches!(o, Outcome::Decided { decision: Decision::Go { target, .. }, .. } if target.place == "pages.home"));
    assert_eq!(b.seen.borrow().len(), 0);
}
