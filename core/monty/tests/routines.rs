use commonty_monty::routines::*;

fn script() -> Script {
    Script {
        id: "files.tour".into(),
        title: "Files tour".into(),
        steps: vec![
            Entry::new(Step::Say("Welcome".into())),
            Entry::new(Step::Go { place: "files.home".into() }),
            Entry::at(Step::Point { control: "files.share-button".into(), text: "This shares".into() }, "files.home"),
            Entry::at(Step::Wait { on: Wait::Control("files.share-button".into()), timeout_s: Some(60) }, "files.home"),
            Entry::at(Step::Ask { text: "More?".into(), buttons: vec![("y".into(), "Yes".into()), ("n".into(), "No".into())] }, "files.home"),
            Entry::new(Step::Branch { cond: "trash-has-items".into(), then: 6, els: 7 }),
            Entry::new(Step::Say("Trash has items".into())),
            Entry::new(Step::Run { action: "files.empty".into(), args: vec![] }),
            Entry::new(Step::End),
        ],
    }
}

fn ctx(place: &str) -> Ctx {
    Ctx { place: place.into(), ..Default::default() }
}

#[test]
fn runs_to_the_first_wait_then_on_the_control() {
    let mut e = Engine::new();
    let fx = e.start(script(), &ctx("files.home"), 0);
    assert_eq!(fx.len(), 3, "say, go, point");
    assert_eq!(e.status(), Some(Status::Waiting));
    // the wrong thing is not an error
    assert!(e.event(Event::Control("files.other".into()), &ctx("files.home"), 1).is_empty());
    let fx = e.event(Event::Control("files.share-button".into()), &ctx("files.home"), 2);
    assert!(matches!(fx[0], Effect::Ask { .. }));
}

#[test]
fn typing_yes_answers_nothing_only_the_buttons_do() {
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    let fx = e.event(Event::Control("files.share-button".into()), &ctx("files.home"), 1);
    let Effect::Ask { ask_id, .. } = fx[0].clone() else { panic!() };
    // a wrong id, a wrong button: nothing
    assert!(e.event(Event::Button { ask_id: ask_id + 1, button: "y".into() }, &ctx("files.home"), 2).is_empty());
    assert!(e.event(Event::Button { ask_id, button: "yes please".into() }, &ctx("files.home"), 2).is_empty());
    let mut c = ctx("files.home");
    c.conds.insert("trash-has-items".into());
    let fx = e.event(Event::Button { ask_id, button: "y".into() }, &c, 3);
    assert_eq!(fx[0], Effect::Say("Trash has items".into()));
    assert!(matches!(fx[1], Effect::Run { .. }));
    assert_eq!(fx.last(), Some(&Effect::Done));
    // the other branch
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    let fx = e.event(Event::Control("files.share-button".into()), &ctx("files.home"), 1);
    let Effect::Ask { ask_id, .. } = fx[0].clone() else { panic!() };
    let fx = e.event(Event::Button { ask_id, button: "n".into() }, &ctx("files.home"), 3);
    assert!(matches!(fx[0], Effect::Run { .. }));
}

#[test]
fn interrupt_at_every_step_and_resume_where_it_was() {
    for stop_after in 0..4 {
        let mut e = Engine::new();
        e.start(script(), &ctx("files.home"), 0);
        if stop_after >= 1 {
            e.event(Event::Control("files.share-button".into()), &ctx("files.home"), 1);
        }
        assert!(e.interrupt(5));
        assert_eq!(e.status(), Some(Status::Paused));
        assert!(matches!(e.offer(), Some(Effect::OfferResume { .. })));
        // events while paused do nothing
        assert!(e.event(Event::Control("files.share-button".into()), &ctx("files.home"), 6).is_empty());
        let fx = e.resume(How::Continue, &ctx("files.home"), 10);
        if stop_after == 0 {
            assert_eq!(e.status(), Some(Status::Waiting), "the wait is open again");
            assert!(fx.is_empty() || !matches!(fx.last(), Some(Effect::Done)));
        }
    }
}

#[test]
fn resume_walks_back_when_the_member_moved() {
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    e.interrupt(1);
    let fx = e.resume(How::Continue, &ctx("mail.inbox"), 2);
    assert!(matches!(&fx[0], Effect::Say(t) if t.contains("taking you back")));
    assert!(fx.iter().any(|f| *f == Effect::Go("files.home".into())));
}

#[test]
fn resume_that_cannot_be_met_ends_with_a_line() {
    let mut s = script();
    s.steps[1] = Entry::new(Step::Say("no go step".into()));
    let mut e = Engine::new();
    e.start(s, &ctx("files.home"), 0);
    e.interrupt(1);
    let fx = e.resume(How::Continue, &ctx("mail.inbox"), 2);
    assert_eq!(fx.last(), Some(&Effect::Stopped));
}

#[test]
fn stop_skip_back() {
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    e.interrupt(1);
    assert_eq!(e.resume(How::Stop, &ctx("files.home"), 2), vec![Effect::Stopped]);
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    e.interrupt(1);
    e.resume(How::Skip, &ctx("files.home"), 2);
    assert_eq!(e.status(), Some(Status::Waiting));
    assert_eq!(e.current().unwrap().1, 4, "skipped the wait onto the ask");
}

#[test]
fn waits_time_out_and_pauses_are_dropped_and_nothing_nags() {
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    assert!(e.tick(59).is_empty());
    assert_eq!(e.tick(60).last(), Some(&Effect::Stopped));
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    e.interrupt(10);
    assert!(e.tick(10 + PAUSE_DROP_S - 1).is_empty(), "never resumes or speaks by itself");
    assert_eq!(e.status(), Some(Status::Paused));
    e.tick(10 + PAUSE_DROP_S);
    assert_eq!(e.status(), None);
}

#[test]
fn one_routine_at_a_time_and_lock_drops() {
    let mut e = Engine::new();
    e.start(script(), &ctx("files.home"), 0);
    e.start(script(), &ctx("files.home"), 1);
    assert_eq!(e.current().unwrap().1, 3);
    e.drop_all();
    assert_eq!(e.status(), None);
}

#[test]
fn steps_are_instant() {
    let mut e = Engine::new();
    let t = std::time::Instant::now();
    e.start(script(), &ctx("files.home"), 0);
    assert!(t.elapsed().as_millis() < 50);
}
