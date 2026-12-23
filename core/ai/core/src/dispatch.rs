//! The `ai` service's edge (docs/design/ai.md, Commonty SDK): every request
//! from a program is parsed and bounded (`sdk`), judged by the member's
//! rules narrowed by the program's own, and only then handed to the host
//! that does the work. A request the rules ask about is returned as an ask
//! for the app to put to the member; it is never run on the program's say.
use crate::rules::{check, Decision, Mode, Request as Judged, Rules};
use crate::sdk::{self, Request};
use serde_json::Value;

/// What does the work: the app, with the router, the index and the sessions
pub trait Host {
    fn run(&mut self, r: &Request) -> Result<Value, String>;
}

#[derive(Debug, PartialEq)]
pub enum Reply {
    Done(Value),
    /// the rules ask: the app puts it to the member in its own window
    Ask { name: &'static str },
    Refused(String),
}

/// The name a rule can match, and whether the request changes anything
fn judged(r: &Request) -> (&'static str, bool) {
    match r {
        Request::Models { .. } => ("ai.models", false),
        Request::Chat { .. } => ("ai.chat", false),
        Request::Embed { .. } => ("ai.embed", false),
        Request::ContextSearch { .. } => ("ai.contextsearch", false),
        Request::Provenance { .. } => ("ai.provenance", false),
        Request::SessionEvents { .. } => ("ai.sessionevents", false),
        Request::SessionStart { .. } => ("ai.sessionstart", true),
        Request::SessionSend { .. } => ("ai.sessionsend", true),
        Request::SessionStop { .. } => ("ai.sessionstop", true),
    }
}

pub fn handle(host: &mut dyn Host, member: &Rules, program: Option<&Rules>, bytes: &[u8]) -> Reply {
    let req = match sdk::parse(bytes) {
        Ok(r) => r,
        Err(e) => return Reply::Refused(format!("{e:?}")),
    };
    let (name, change) = judged(&req);
    let j = Judged { name: name.into(), resources: vec![], change, risky: false };
    match check(Mode::Ask, member, program, &j, false) {
        Decision::Deny => Reply::Refused("the rules do not allow this".into()),
        Decision::Ask => Reply::Ask { name },
        Decision::Allow => match host.run(&req) {
            Ok(v) => Reply::Done(v),
            Err(e) => Reply::Refused(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Default)]
    struct Fake(Vec<&'static str>);
    impl Host for Fake {
        fn run(&mut self, r: &Request) -> Result<Value, String> {
            self.0.push(judged(r).0);
            Ok(json!({ "ok": true }))
        }
    }
    fn rules(j: &str) -> Rules {
        Rules::parse(j).unwrap().0
    }

    #[test]
    fn reads_run_and_changes_ask_by_default() {
        let mut h = Fake::default();
        let none = Rules::default();
        assert_eq!(handle(&mut h, &none, None, br#"{"do":"ai.models"}"#), Reply::Done(json!({ "ok": true })));
        assert_eq!(handle(&mut h, &none, None, br#"{"do":"ai.session.stop","session":"s1"}"#), Reply::Ask { name: "ai.sessionstop" });
        assert_eq!(h.0, ["ai.models"], "an ask never reaches the host");
    }

    #[test]
    fn a_deny_beats_everything_and_a_program_can_only_narrow() {
        let mut h = Fake::default();
        let member = rules(r#"{"allow":["ai.sessionstart"]}"#);
        let start = br#"{"do":"ai.session.start","where":"local","mode":"ask"}"#;
        assert_eq!(handle(&mut h, &member, None, start), Reply::Done(json!({ "ok": true })));
        let program = rules(r#"{"deny":["ai.sessionstart"]}"#);
        assert!(matches!(handle(&mut h, &member, Some(&program), start), Reply::Refused(_)));
        let wider = rules(r#"{"allow":["ai.sessionstop"]}"#);
        let stop = br#"{"do":"ai.session.stop","session":"s1"}"#;
        assert_eq!(handle(&mut h, &Rules::default(), Some(&wider), stop), Reply::Ask { name: "ai.sessionstop" }, "the program's allow does not widen the member's");
    }

    #[test]
    fn malformed_and_self_answering_requests_never_reach_the_rules_or_the_host() {
        let mut h = Fake::default();
        let none = Rules::default();
        for bad in [&br#"{"do":"ai.session.answer","session":"s1","ask":"a","allow":true}"#[..], br#"{"do":"ai.chat","messages":[]}"#, b"garbage"] {
            assert!(matches!(handle(&mut h, &none, None, bad), Reply::Refused(_)));
        }
        assert!(h.0.is_empty());
    }
}
