//! One dictation, from the hotkey to the text (dictation.md, Dictate
//! anywhere): hold to talk or tap to toggle on one key, partial passes
//! while speaking, Esc to cancel, and typing only into the window that had
//! the focus when it began. Times are given by the caller, so the state
//! machine is tested without a clock or a microphone.

use std::time::Duration;

use crate::audio::AudioBuffer;

/// A press shorter than this is a tap: dictation stays on until the next press.
pub const TAP: Duration = Duration::from_millis(300);

/// How often the recogniser runs on the audio so far while speaking.
pub const PARTIAL_EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    /// Key held, or toggled on by a tap.
    Listening { toggled: bool },
    /// Released; the final pass runs.
    Finishing,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Open the microphone and show the pill.
    Start,
    /// Run a partial pass on the audio so far.
    Partial,
    /// Close the microphone and run the final pass.
    Finish,
    /// Close the microphone, zero the audio, type nothing.
    Cancel,
}

/// Where the text goes once it is ready.
#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The focus is where it was: type it.
    Type,
    /// The focus moved: show it in the pill with Copy.
    Show,
}

pub struct Session<W> {
    state: State,
    pressed_at: Option<Duration>,
    last_partial: Duration,
    focus: Option<W>,
    pub audio: AudioBuffer,
}

impl<W: PartialEq> Session<W> {
    pub fn new(max_seconds: usize) -> Self {
        Session { state: State::Idle, pressed_at: None, last_partial: Duration::ZERO, focus: None, audio: AudioBuffer::new(max_seconds) }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The hotkey went down; `focus` is the window that has the focus now.
    pub fn press(&mut self, now: Duration, focus: W) -> Option<Action> {
        match self.state {
            State::Idle => {
                self.state = State::Listening { toggled: false };
                self.pressed_at = Some(now);
                self.last_partial = now;
                self.focus = Some(focus);
                Some(Action::Start)
            }
            State::Listening { toggled: true } => {
                self.state = State::Finishing;
                Some(Action::Finish)
            }
            _ => None,
        }
    }

    /// The hotkey came up.
    pub fn release(&mut self, now: Duration) -> Option<Action> {
        match self.state {
            State::Listening { toggled: false } => {
                let held = now.saturating_sub(self.pressed_at.unwrap_or(now));
                if held < TAP {
                    self.state = State::Listening { toggled: true };
                    None
                } else {
                    self.state = State::Finishing;
                    Some(Action::Finish)
                }
            }
            _ => None,
        }
    }

    /// Called as audio arrives; says when a partial pass is due.
    pub fn tick(&mut self, now: Duration) -> Option<Action> {
        if matches!(self.state, State::Listening { .. }) && now.saturating_sub(self.last_partial) >= PARTIAL_EVERY {
            self.last_partial = now;
            return Some(Action::Partial);
        }
        None
    }

    /// Esc, or the buffer filled with nothing recognised.
    pub fn cancel(&mut self) -> Option<Action> {
        if self.state == State::Idle {
            return None;
        }
        self.reset();
        Some(Action::Cancel)
    }

    /// The final text is ready; `focus` is the window focused now.
    pub fn done(&mut self, focus: &W) -> Delivery {
        let same = self.focus.as_ref() == Some(focus);
        self.reset();
        if same {
            Delivery::Type
        } else {
            Delivery::Show
        }
    }

    fn reset(&mut self) {
        self.state = State::Idle;
        self.pressed_at = None;
        self.focus = None;
        self.audio.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn hold_to_talk() {
        let mut s: Session<u32> = Session::new(1);
        assert_eq!(s.press(ms(0), 7), Some(Action::Start));
        assert_eq!(s.tick(ms(500)), None);
        assert_eq!(s.tick(ms(1000)), Some(Action::Partial));
        assert_eq!(s.release(ms(2000)), Some(Action::Finish));
        assert_eq!(s.done(&7), Delivery::Type);
        assert_eq!(*s.state(), State::Idle);
    }

    #[test]
    fn tap_toggles() {
        let mut s: Session<u32> = Session::new(1);
        s.press(ms(0), 1);
        assert_eq!(s.release(ms(120)), None);
        assert_eq!(*s.state(), State::Listening { toggled: true });
        assert_eq!(s.tick(ms(1500)), Some(Action::Partial));
        assert_eq!(s.press(ms(5000), 1), Some(Action::Finish));
        assert_eq!(s.release(ms(5100)), None);
    }

    #[test]
    fn focus_moved_means_show_not_type() {
        let mut s: Session<&str> = Session::new(1);
        s.press(ms(0), "editor");
        s.release(ms(900));
        assert_eq!(s.done(&"browser"), Delivery::Show);
    }

    #[test]
    fn cancel_zeroes_the_audio() {
        let mut s: Session<u32> = Session::new(1);
        s.press(ms(0), 1);
        s.audio.push(&[0.3; 4000]);
        assert_eq!(s.cancel(), Some(Action::Cancel));
        assert!(s.audio.raw().iter().all(|&x| x == 0.0));
        assert_eq!(s.cancel(), None);
    }

    #[test]
    fn done_zeroes_the_audio() {
        let mut s: Session<u32> = Session::new(1);
        s.press(ms(0), 1);
        s.audio.push(&[0.9; 1600]);
        s.release(ms(1000));
        s.done(&1);
        assert!(s.audio.raw().iter().all(|&x| x == 0.0));
    }
}
