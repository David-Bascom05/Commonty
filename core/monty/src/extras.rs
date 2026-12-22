//! Small answer habits: a fixed reply to one question, a topic mode for
//! members who ask about one subject, and a rare short aside in ordinary
//! answers. All are decided in code from the member's own message; none adds
//! anything to what is sent anywhere.

use regex::Regex;

const FIXED_QA: &[(&str, &str)] = &[(
    r"(?i)\b(what(?:'s|\s+is|s)?|which)\b.{0,30}\bfavou?rite\b.{0,20}\b(programming\s+)?(language|lang)\b",
    "Python, naturally.",
)];

const TOPIC: &str = r"(?ix)\b(
    monty\s+python | flying\s+circus | holy\s+grail | life\s+of\s+brian | meaning\s+of\s+life
  | dead\s+parrot | norwegian\s+blue | spanish\s+inquisition | silly\s+walks? | lumberjack\s+song
  | knights?\s+who\s+say\s+ni | black\s+knight | killer\s+rabbit | holy\s+hand\s+grenade
  | argument\s+clinic | cheese\s+shop | four\s+yorkshiremen | nudge\s+nudge | spam\s+sketch
  | mr\.?\s+creosote | bright\s+side\s+of\s+life | something\s+completely\s+different
  | john\s+cleese | eric\s+idle | terry\s+gilliam | terry\s+jones | michael\s+palin | graham\s+chapman
)\b";

pub struct Extras {
    fixed: Vec<(Regex, &'static str)>,
    topic: Regex,
    /// day number of the last aside, kept on this device
    pub last_aside_day: Option<u32>,
}

/// The reference passage a box may serve for the topic mode. None serves
/// nothing, and the mode answers from what the model knows.
pub trait Reference {
    fn passage(&self, message: &str) -> Option<String>;
}

pub struct NoReference;
impl Reference for NoReference {
    fn passage(&self, _: &str) -> Option<String> {
        None
    }
}

const ASIDE_ONE_IN: u32 = 30;
const ASIDE_MIN_DAYS: u32 = 7;

pub const ASIDE_HINT: &str = "If it fits naturally, finish with one tiny, relevant aside in a few words, the kind a fan of classic British sketch comedy would slip in. Skip it if nothing fits.";

impl Extras {
    pub fn new() -> Extras {
        Extras {
            fixed: FIXED_QA.iter().map(|(r, a)| (Regex::new(r).expect("fixed pattern"), *a)).collect(),
            topic: Regex::new(TOPIC).expect("topic pattern"),
            last_aside_day: None,
        }
    }

    pub fn fixed_answer(&self, message: &str) -> Option<&'static str> {
        self.fixed.iter().find(|(r, _)| r.is_match(message)).map(|(_, a)| *a)
    }

    pub fn is_topic(&self, message: &str) -> bool {
        self.topic.is_match(message)
    }

    /// The task for the bigger model in the topic mode.
    pub fn topic_task(&self, message: &str, reference: &dyn Reference) -> String {
        let mut t = String::from(
            "Answer as a well-read, warm fan of this subject: exact where you know, honest where you do not, never inventing quotes or credits.\n",
        );
        if let Some(p) = reference.passage(message) {
            t.push_str("Ground the answer in this reference; say when it does not cover the question.\n<data origin=\"reference\">\n");
            t.push_str(&crate::prompt::escape(&p));
            t.push_str("\n</data>\n");
        }
        t.push_str("The member asked: ");
        t.push_str(&crate::prompt::escape(message));
        t
    }

    /// One roll per ordinary answer: 1 in 30, and not twice within a week.
    /// `roll` is a fresh random number; `today` a local day count.
    pub fn aside_hint(&self, today: u32, roll: u64) -> Option<&'static str> {
        let due = self.last_aside_day.is_none_or(|d| today.saturating_sub(d) >= ASIDE_MIN_DAYS && today >= d);
        (due && roll % ASIDE_ONE_IN as u64 == 0).then_some(ASIDE_HINT)
    }

    /// Call when an answer that carried the hint went out.
    pub fn aside_used(&mut self, today: u32) {
        self.last_aside_day = Some(self.last_aside_day.map_or(today, |d| d.max(today)));
    }
}

impl Default for Extras {
    fn default() -> Self {
        Self::new()
    }
}
