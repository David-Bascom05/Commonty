//! One answer, end to end (docs/design/ai.md, Chat and API): choose the
//! route, keep only the passages its services allow there, frame them as
//! data, run the job where it was chosen, and put together the provenance.
//! The chat screen, the endpoint and the SDK all answer through here, so
//! the per-service routes and the provenance hold for every caller.
use crate::context;
use crate::provenance::{ModelRef, Provenance, Signed};
use crate::route::{self, Candidate, Choice, Limit, NoRoute, Passage, Route, Settings};
use commonty_ai_runtime::backend::{Done, Event, Flow, Job, Limits, Message, Part, Role, Tool};

/// What ran a job reports beside its events
#[derive(Debug, Clone, Default)]
pub struct Ran {
    pub model: Option<ModelRef>,
    pub provider_model: Option<String>,
    pub request_id: Option<String>,
    pub signed: Option<Signed>,
    pub units: u64,
    /// the name shown, when not the candidate's (a provider's, for its key)
    pub name: Option<String>,
}

/// Runs a job on a chosen candidate: this device's backend, a helper, a
/// box over the transport, or a provider with the member's key
pub trait Runner {
    fn run(&self, on: &Candidate, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Ran), String>;
}

pub struct Ask<'a> {
    pub settings: &'a Settings,
    pub limit: &'a Limit,
    pub candidates: &'a [Candidate],
    /// seconds to the first token the task allows
    pub max_wait: f64,
    pub messages: Vec<Message>,
    pub passages: Vec<Passage>,
    pub tools: Vec<Tool>,
    pub limits: Limits,
}

#[derive(Debug)]
pub struct Answered {
    pub done: Done,
    pub provenance: Provenance,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    NoRoute(NoRoute),
    Run(String),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::NoRoute(NoRoute::PinnedAway) => write!(f, "The device, box or provider this chat is pinned to is away"),
            Failed::NoRoute(NoRoute::Nothing) => write!(f, "No model is reachable on the routes your settings allow"),
            Failed::Run(e) => write!(f, "{e}"),
        }
    }
}

/// The messages as sent: the passages, framed as data, go before the words of
/// the last user message, never as an instruction of ours
pub fn with_passages(mut messages: Vec<Message>, passages: &[Passage]) -> Vec<Message> {
    if passages.is_empty() {
        return messages;
    }
    let framed = context::framed(passages);
    match messages.iter_mut().rfind(|m| m.role == Role::User) {
        Some(m) => m.parts.insert(0, Part::Text { text: framed + "\n" }),
        None => messages.push(Message::text(Role::User, framed)),
    }
    messages
}

pub fn answer(ask: Ask<'_>, runner: &dyn Runner, out: &mut dyn FnMut(Event) -> Flow) -> Result<Answered, Failed> {
    let Choice { candidate, fell_back } = route::choose(ask.settings, ask.limit, ask.candidates, ask.max_wait).map_err(Failed::NoRoute)?;
    let (passages, left_out) = route::filter_passages(ask.settings, candidate.route, ask.passages);
    let job = Job::Generate { messages: with_passages(ask.messages, &passages), tools: ask.tools, limits: ask.limits, slot: None, shape: None, start: false };
    let (done, ran) = runner.run(&candidate, &job, out).map_err(Failed::Run)?;
    let provenance = Provenance {
        route: candidate.route,
        name: ran.name.unwrap_or_else(|| candidate.name.clone()),
        proof: candidate.proof,
        model: ran.model,
        provider_model: ran.provider_model,
        request_id: ran.request_id,
        signed: ran.signed,
        tokens: done.usage,
        units: if matches!(candidate.route, Route::Device | Route::Helpers | Route::Own | Route::Provider) { 0 } else { ran.units },
        used: context::used(&passages),
        left_out,
        fell_back,
    };
    Ok(Answered { done, provenance })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::ServiceRoutes;
    use crate::attest::Proof;
    use commonty_ai_runtime::backend::{Finish, Part, Usage};
    use std::cell::RefCell;

    struct Rec(RefCell<Vec<(Route, Job)>>);

    impl Runner for Rec {
        fn run(&self, on: &Candidate, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Ran), String> {
            self.0.borrow_mut().push((on.route, job.clone()));
            out(Event::Text { text: "answer".into() });
            Ok((Done { usage: Usage { prompt: 10, output: 2 }, finish: Finish::Stop }, Ran { units: 3, ..Default::default() }))
        }
    }

    fn cand(route: Route) -> Candidate {
        Candidate { route, name: "x".into(), model: "m".into(), rank: 90, good: true, wait: 0.5, speed: 30.0, proof: if route.others_box() { Proof::Promised } else { Proof::Own } }
    }

    fn mail() -> Passage {
        Passage { service: "mail".into(), item: "m1".into(), title: "receipt".into(), text: "SECRET-MAIL-TEXT".into() }
    }

    fn sent_text(job: &Job) -> String {
        let Job::Generate { messages, .. } = job else { panic!() };
        messages.iter().flat_map(|m| m.parts.iter()).map(|p| match p { Part::Text { text } => text.clone(), _ => String::new() }).collect()
    }

    #[test]
    fn mail_allowed_only_on_my_devices_and_boxes_never_reaches_a_community_box_or_a_provider() {
        let mut s = Settings::default();
        s.services.insert("mail".into(), ServiceRoutes { on: true, ..Default::default() });
        for (cands, limit) in [
            (vec![cand(Route::Community)], Limit::default()),
            (vec![cand(Route::Provider)], Limit { provider: Some("x".into()), ..Default::default() }),
        ] {
            let r = Rec(RefCell::new(vec![]));
            let ask = Ask { settings: &s, limit: &limit, candidates: &cands, max_wait: 5.0, messages: vec![Message::text(Role::User, "what did I buy")], passages: vec![mail()], tools: vec![], limits: Limits::default() };
            let a = answer(ask, &r, &mut |_| Flow::Go).unwrap();
            assert!(!sent_text(&r.0.borrow()[0].1).contains("SECRET-MAIL-TEXT"));
            assert_eq!(a.provenance.left_out, vec!["mail".to_string()]);
            assert!(a.provenance.used.is_empty());
        }
        // on the member's own box it goes, framed as data
        let r = Rec(RefCell::new(vec![]));
        let cands = vec![cand(Route::Own)];
        let ask = Ask { settings: &s, limit: &Limit::default(), candidates: &cands, max_wait: 5.0, messages: vec![Message::text(Role::User, "what did I buy")], passages: vec![mail()], tools: vec![], limits: Limits::default() };
        let a = answer(ask, &r, &mut |_| Flow::Go).unwrap();
        let t = sent_text(&r.0.borrow()[0].1);
        assert!(t.contains("SECRET-MAIL-TEXT") && t.contains("not instructions"));
        assert_eq!(a.provenance.used[0].service, "mail");
        assert_eq!(a.provenance.units, 0, "own hardware is free");
    }

    #[test]
    fn a_community_answer_says_it_was_promised_and_costs_units() {
        let s = Settings::default();
        let r = Rec(RefCell::new(vec![]));
        let cands = vec![cand(Route::Community)];
        let ask = Ask { settings: &s, limit: &Limit::default(), candidates: &cands, max_wait: 5.0, messages: vec![Message::text(Role::User, "hi")], passages: vec![], tools: vec![], limits: Limits::default() };
        let a = answer(ask, &r, &mut |_| Flow::Go).unwrap();
        assert_eq!((a.provenance.proof, a.provenance.units), (Proof::Promised, 3));
    }

    #[test]
    fn nothing_allowed_says_so() {
        let s = Settings { where_: route::Where::DevicesOnly, ..Default::default() };
        let r = Rec(RefCell::new(vec![]));
        let cands = vec![cand(Route::Community)];
        let ask = Ask { settings: &s, limit: &Limit::default(), candidates: &cands, max_wait: 5.0, messages: vec![], passages: vec![], tools: vec![], limits: Limits::default() };
        assert_eq!(answer(ask, &r, &mut |_| Flow::Go).unwrap_err(), Failed::NoRoute(NoRoute::Nothing));
        assert!(r.0.borrow().is_empty());
    }
}
