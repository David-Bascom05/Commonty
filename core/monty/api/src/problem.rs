use std::fmt;

/// What is wrong, as a code tests can match and a line a person can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// not lowercase words, too long, or empty
    BadId,
    /// an id outside its app's own namespace
    WrongNamespace,
    /// `account.*`, `manage.*`, `devices.*`, `passwords.*` actions and the
    /// other account names (monty.md, Registration)
    Forbidden,
    Duplicate,
    MissingDescription,
    MissingTitle,
    /// over a limit
    TooLong,
    /// control characters, or empty where text is needed
    BadText,
    BadRoute,
    /// the action's `request` is not one of agent.md's
    UnknownRequest,
    /// the action's effect class is lower than its request's
    EffectBelowRequest,
    /// a parameter that cannot be turned into a grammar
    BadParam,
    /// names something that is not published
    UnknownRef,
    BadUndo,
    /// too many steps, too deep, a `wait` with no end
    RoutineShape,
    /// Passwords: nothing but places and routines
    PlacesAndRoutinesOnly,
    BadState,
    BadItem,
    /// a state or index the manifest does not offer
    NotOffered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub code: Code,
    /// where, as `app.id` or `routine.step[2]`
    pub at: String,
    pub msg: String,
}

impl Problem {
    pub fn new(code: Code, at: impl Into<String>, msg: impl Into<String>) -> Problem {
        Problem {
            code,
            at: at.into(),
            msg: msg.into(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} at {}: {}", self.code, self.at, self.msg)
    }
}

impl std::error::Error for Problem {}
