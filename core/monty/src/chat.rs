//! The panel's conversation (monty.md, Personality; How it fits together).
//! One store with the AI app's chats; the only way to add a Monty message is
//! `answer`, which needs the id of the message or button it answers, so he
//! cannot speak up by construction (Threats 11).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonId(pub u64);

/// What a Monty message answers: made only from a member's message or a
/// button press (the constructors are the only way to get one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnswerTo(u64, bool);

impl AnswerTo {
    pub fn message(m: MessageId) -> AnswerTo {
        AnswerTo(m.0, false)
    }
    pub fn button(b: ButtonId) -> AnswerTo {
        AnswerTo(b.0, true)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub id: u64,
    pub from_member: bool,
    pub text: String,
    pub answers: Option<AnswerTo>,
}

#[derive(Clone, Debug)]
pub struct Chat {
    pub id: String,
    /// the app and page it started on
    pub app: String,
    pub place: String,
    pub msgs: Vec<Msg>,
    pub last_used: u64,
    next: u64,
}

pub const CONTINUE_WINDOW_S: u64 = 30 * 60;

impl Chat {
    pub fn new(id: &str, app: &str, place: &str, now: u64) -> Chat {
        Chat { id: id.into(), app: app.into(), place: place.into(), msgs: vec![], last_used: now, next: 0 }
    }
    pub fn member_says(&mut self, text: &str, now: u64) -> MessageId {
        self.next += 1;
        self.last_used = now;
        self.msgs.push(Msg { id: self.next, from_member: true, text: text.into(), answers: None });
        MessageId(self.next)
    }
    pub fn button_pressed(&mut self, now: u64) -> ButtonId {
        self.next += 1;
        self.last_used = now;
        ButtonId(self.next)
    }
    /// The only writer of Monty's words.
    pub fn answer(&mut self, to: AnswerTo, text: &str) {
        self.next += 1;
        self.msgs.push(Msg { id: self.next, from_member: false, text: text.into(), answers: Some(to) });
    }
}

/// The panel continues the newest Monty chat if used in the last 30 minutes
/// (a setting), else starts one.
pub fn continues(newest: Option<&Chat>, now: u64, window_s: u64) -> bool {
    newest.is_some_and(|c| now.saturating_sub(c.last_used) <= window_s)
}
