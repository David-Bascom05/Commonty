//! Locked or unlocked (docs/design/accounts.md, Signing in): one unlock a
//! sitting opens everything; closing the app, the computer locking, or
//! staying idle locks it again. Times are wall-clock seconds, so a computer
//! asleep for an hour counts as an hour idle
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Locked,
    Unlocked { last_activity: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Asked,
    WindowClosed,
    SystemLocked,
    Idle,
    /// the clock went back: no telling how long it was idle
    ClockBack,
}

#[derive(Debug, Clone)]
pub struct Lock {
    state: State,
    idle: u64,
}

pub const DEFAULT_IDLE_MINUTES: u64 = 30;

impl Lock {
    pub fn new(idle_minutes: u64) -> Lock {
        Lock {
            state: State::Locked,
            idle: idle_minutes.max(1) * 60,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn is_unlocked(&self) -> bool {
        matches!(self.state, State::Unlocked { .. })
    }

    pub fn set_idle_minutes(&mut self, minutes: u64) {
        self.idle = minutes.max(1) * 60;
    }

    pub fn unlocked(&mut self, now: u64) {
        self.state = State::Unlocked { last_activity: now };
    }

    /// The person did something. Nothing a locked app does unlocks it
    pub fn activity(&mut self, now: u64) -> Option<Why> {
        let why = self.tick(now);
        if let State::Unlocked { last_activity } = &mut self.state {
            *last_activity = now;
        }
        why
    }

    /// Lock if idle too long; the reason, when this locked it
    pub fn tick(&mut self, now: u64) -> Option<Why> {
        let State::Unlocked { last_activity } = self.state else {
            return None;
        };
        let why = if now < last_activity {
            Why::ClockBack
        } else if now - last_activity >= self.idle {
            Why::Idle
        } else {
            return None;
        };
        self.state = State::Locked;
        Some(why)
    }

    /// The window closed, the system locked, or the person asked
    pub fn lock(&mut self, why: Why) -> Option<Why> {
        let was = self.is_unlocked();
        self.state = State::Locked;
        was.then_some(why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_locked_and_activity_does_not_unlock() {
        let mut l = Lock::new(30);
        assert_eq!(l.state(), State::Locked);
        assert_eq!(l.activity(10), None);
        assert!(!l.is_unlocked());
    }

    #[test]
    fn one_unlock_a_sitting_until_idle() {
        let mut l = Lock::new(30);
        l.unlocked(1000);
        // activity keeps it open well past 30 minutes in all
        for t in (1000..1000 + 3 * 3600).step_by(600) {
            assert_eq!(l.activity(t), None);
            assert!(l.is_unlocked());
        }
        let last = 1000 + 3 * 3600 - 600;
        assert_eq!(l.tick(last + 30 * 60 - 1), None);
        assert_eq!(l.tick(last + 30 * 60), Some(Why::Idle));
        assert!(!l.is_unlocked());
        assert_eq!(l.tick(last + 99 * 60), None);
    }

    #[test]
    fn activity_after_the_idle_time_finds_it_locked() {
        let mut l = Lock::new(30);
        l.unlocked(0);
        assert_eq!(l.activity(30 * 60 + 5), Some(Why::Idle));
        assert!(!l.is_unlocked());
    }

    #[test]
    fn closing_and_the_system_lock_lock_it() {
        for why in [Why::WindowClosed, Why::SystemLocked, Why::Asked] {
            let mut l = Lock::new(30);
            l.unlocked(0);
            assert_eq!(l.lock(why), Some(why));
            assert!(!l.is_unlocked());
            assert_eq!(l.lock(why), None);
        }
    }

    #[test]
    fn the_clock_going_back_locks_it() {
        let mut l = Lock::new(30);
        l.unlocked(5000);
        assert_eq!(l.tick(4000), Some(Why::ClockBack));
    }

    #[test]
    fn the_idle_time_is_per_device_and_at_least_a_minute() {
        let mut l = Lock::new(0);
        l.unlocked(0);
        assert_eq!(l.tick(59), None);
        assert_eq!(l.tick(60), Some(Why::Idle));
        let mut l = Lock::new(30);
        l.set_idle_minutes(5);
        l.unlocked(0);
        assert_eq!(l.tick(5 * 60), Some(Why::Idle));
    }
}
