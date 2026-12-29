use commonty_monty::adapt;
use commonty_monty::backend::Scripted;
use commonty_monty::codes::CodeTable;
use commonty_monty::decide::*;
use commonty_monty::decision::Decision;
use commonty_monty::extras::{Extras, NoReference};
use commonty_monty::route::Route;
use commonty_monty::routines::{Ctx, Effect, Engine, Status};
use commonty_monty_api::fixtures;
use commonty_monty_api::SpaceView;

fn view() -> SpaceView {
    SpaceView::new(&["files", "git", "settings"])
}

#[test]
fn the_fixture_registry_drives_a_decision() {
    let reg = fixtures::files_git_settings();
    let avail = reg.available(&view());
    let r = adapt::registry(&avail);
    assert!(!r.places.is_empty() && !r.actions.is_empty());
    let st = adapt::state(&fixtures::files_state());
    let items: Vec<_> = fixtures::files_items().iter().map(adapt::index_item).take(12).collect();
    let codes = CodeTable::build(&r.without_forbidden(), &items, 7);
    let place = r.places[0].id.clone();
    let p = codes.places.iter().find(|(_, v)| **v == place).unwrap().0.clone();
    let b = Scripted::text(&format!("{{\"k\":\"go\",\"p\":\"{p}\"}}"));
    let inp = Input { registry: &r, guides: &[], state: &st, shortlist: &items, memory: &[], history: &[], routine: None, message: "open it", allowed_tools: &[], seed: 7, today: 1, roll: 1 };
    let o = decide(&b, Route::Device, &Settings::default(), &mut Extras::new(), &NoReference, &inp, &mut |_| true);
    assert!(matches!(o, Outcome::Decided { decision: Decision::Go { .. }, .. }), "{o:?}");
    // the grammar built from the real registry stays under the fleet cap
    assert!(b.seen.borrow()[0].grammar.len() < 64 * 1024);
}

#[test]
fn every_fixture_routine_becomes_a_script_that_runs_to_an_end() {
    let reg = fixtures::files_git_settings();
    let avail = reg.available(&view());
    assert!(!avail.routines.is_empty());
    for (_, r) in &avail.routines {
        let s = adapt::script(r);
        assert!(!s.steps.is_empty(), "{}", r.id);
        let mut e = Engine::new();
        let ctx = Ctx::default();
        let mut now = 0;
        let mut fx = e.start(s.clone(), &ctx, now);
        // answer or skip whatever blocks, as a member would
        #[allow(clippy::explicit_counter_loop)]
        for _ in 0..200 {
            if matches!(e.status(), Some(Status::Done | Status::Stopped)) {
                break;
            }
            if e.status() == Some(Status::Waiting) {
                e.interrupt(now);
                fx = e.resume(commonty_monty::routines::How::Skip, &Ctx { place: s.steps.iter().find_map(|x| x.needs_place.clone()).unwrap_or_default(), ..Ctx::default() }, now);
            }
            now += 1;
        }
        let _ = fx;
        assert!(matches!(e.status(), Some(Status::Done | Status::Stopped)), "{} did not finish", r.id);
    }
}

#[test]
fn a_branch_takes_one_side_and_rejoins() {
    use commonty_monty_api::Step as S;
    let r = commonty_monty_api::Routine {
        id: "x.t".into(),
        title: "t".into(),
        description: "d".into(),
        params: vec![],
        needs_service: None,
        needs_place: None,
        steps: vec![
            S::Branch { cond: "c".into(), then: vec![S::Say { text: "then".into() }], otherwise: vec![S::Say { text: "else".into() }] },
            S::Say { text: "after".into() },
            S::End,
        ],
    };
    let s = adapt::script(&r);
    let said = |c: &[&str]| {
        let mut e = Engine::new();
        let ctx = Ctx { conds: c.iter().map(|x| x.to_string()).collect(), ..Default::default() };
        e.start(s.clone(), &ctx, 0)
            .into_iter()
            .filter_map(|f| if let Effect::Say(t) = f { Some(t) } else { None })
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&["c"]), vec!["then", "after"]);
    assert_eq!(said(&[]), vec!["else", "after"]);
}
