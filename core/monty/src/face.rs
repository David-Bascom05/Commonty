//! The face scheduler (monty.md, Look): eyes, sleepy, hats, birthday, tuck
//! and peek, reduced motion. All state is per device and never synced. Time
//! comes in as a `Clock`, so a fake clock drives the tests. The face has no
//! words.

use crate::codes::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// seconds, steady
    pub s: u64,
    /// local day number
    pub day: u32,
    pub month: u8,
    pub dom: u8,
    pub minute_of_day: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Look,
    Wink,
    Surprised,
    Happy,
}
const LOOKS: [Look; 4] = [Look::Look, Look::Wink, Look::Surprised, Look::Happy];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceEvent {
    /// eyes over the chat mark; pupils follow the pointer unless `still`
    Eyes { look: Look, ms: u32, follow: bool, still: bool },
    /// half-closed eyes and a floating z (a still frame under reduced motion)
    Sleepy { z: bool },
    /// a corner of the face and one eye at the edge
    Peek { ms: u32, still: bool },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    pub window_visible: bool,
    /// seconds since the member last did anything
    pub idle_s: u64,
    pub panel_open: bool,
    pub point_running: bool,
    pub modal_or_ask: bool,
    pub form_focus: bool,
    pub other_app_front: bool,
    pub reduced_motion: bool,
}

impl Ctx {
    fn blocked(&self) -> bool {
        self.panel_open || self.point_running || self.modal_or_ask || self.form_focus || self.other_app_front
    }
}

pub const MAX_EVENTS_PER_DAY: u32 = 3;
pub const EVENT_WAIT_MIN_S: u64 = 20 * 60;
pub const EVENT_WAIT_MAX_S: u64 = 60 * 60;
pub const ACTIVE_IDLE_S: u64 = 120;
pub const FIRST_PEEK_AFTER_S: u64 = 3600;
pub const PEEK_GAP_S: u64 = 2 * 3600;
pub const MAX_PEEKS_PER_DAY: u32 = 2;
pub const PEEK_MS: u32 = 5000;
pub const STILL_MS: u32 = 3000;

#[derive(Clone, Debug)]
pub struct Face {
    rng: Rng,
    /// active seconds left before the next eye event
    wait_left: u64,
    last_s: Option<u64>,
    counted_day: u32,
    events_today: u32,
    peeks_today: u32,
    pub tucked_at: Option<u64>,
    last_peek_s: Option<u64>,
    birthday_day: Option<u32>,
}

impl Face {
    pub fn new(seed: u64) -> Face {
        let mut rng = Rng::new(seed);
        let wait_left = Self::draw(&mut rng);
        Face { rng, wait_left, last_s: None, counted_day: 0, events_today: 0, peeks_today: 0, tucked_at: None, last_peek_s: None, birthday_day: None }
    }
    fn draw(rng: &mut Rng) -> u64 {
        EVENT_WAIT_MIN_S + rng.next_u64() % (EVENT_WAIT_MAX_S - EVENT_WAIT_MIN_S + 1)
    }

    /// The counters follow the later of the local date and the last date seen,
    /// so a clock that jumps back never raises a cap.
    fn roll_day(&mut self, c: &Clock) {
        if c.day > self.counted_day {
            self.counted_day = c.day;
            self.events_today = 0;
            self.peeks_today = 0;
        }
    }

    pub fn sleepy(c: &Clock) -> bool {
        c.minute_of_day >= 23 * 60 || c.minute_of_day < 6 * 60
    }

    /// Call about once a second. Returns what to show, if anything.
    pub fn tick(&mut self, c: &Clock, x: &Ctx) -> Option<FaceEvent> {
        self.roll_day(c);
        let dt = self.last_s.map_or(0, |l| c.s.saturating_sub(l));
        self.last_s = Some(c.s);
        if self.tucked_at.is_some() {
            return self.peek_due(c, x);
        }
        // time counts only while visible and the member did something lately
        if x.window_visible && x.idle_s <= ACTIVE_IDLE_S {
            self.wait_left = self.wait_left.saturating_sub(dt);
        }
        if self.wait_left > 0 || x.blocked() || !x.window_visible || self.events_today >= MAX_EVENTS_PER_DAY {
            return None;
        }
        self.events_today += 1;
        self.wait_left = Self::draw(&mut self.rng);
        if Self::sleepy(c) {
            return Some(FaceEvent::Sleepy { z: !x.reduced_motion });
        }
        let look = LOOKS[self.rng.below(4)];
        Some(if x.reduced_motion {
            FaceEvent::Eyes { look, ms: STILL_MS, follow: false, still: true }
        } else {
            FaceEvent::Eyes { look, ms: 5000, follow: true, still: false }
        })
    }

    pub fn tuck(&mut self, c: &Clock) {
        self.tucked_at = Some(c.s);
        self.last_peek_s = None;
    }
    /// Clicking the peek, or the menu, shortcut or Settings.
    pub fn untuck(&mut self) {
        self.tucked_at = None;
    }

    fn peek_due(&mut self, c: &Clock, x: &Ctx) -> Option<FaceEvent> {
        let t = self.tucked_at?;
        if !x.window_visible || x.other_app_front || x.modal_or_ask || self.peeks_today >= MAX_PEEKS_PER_DAY {
            return None;
        }
        let ok = match self.last_peek_s {
            None => c.s.saturating_sub(t) >= FIRST_PEEK_AFTER_S,
            Some(p) => c.s.saturating_sub(p) >= PEEK_GAP_S,
        };
        if !ok {
            return None;
        }
        self.peeks_today += 1;
        self.last_peek_s = Some(c.s);
        Some(FaceEvent::Peek { ms: if x.reduced_motion { STILL_MS } else { PEEK_MS }, still: x.reduced_motion })
    }

    /// Once on the member's birthday, at the first unlock. Month and day
    /// only; read on the device, never sent. No text.
    pub fn birthday_due(&mut self, birthday: Option<(u8, u8)>, c: &Clock) -> bool {
        match birthday {
            Some((m, d)) if m == c.month && d == c.dom && self.birthday_day.is_none_or(|x| x < c.day) => {
                self.birthday_day = Some(c.day);
                true
            }
            _ => false,
        }
    }
}

/// A row of the hat table: name and an inclusive date range that may wrap the new year.
#[derive(Clone, Copy, Debug)]
pub struct Hat {
    pub name: &'static str,
    pub from: (u8, u8),
    pub to: (u8, u8),
}

pub const HATS: [Hat; 3] = [
    Hat { name: "santa", from: (12, 18), to: (12, 26) },
    Hat { name: "witch", from: (10, 24), to: (10, 31) },
    Hat { name: "party", from: (12, 31), to: (1, 1) },
];

fn in_range(h: &Hat, m: u8, d: u8) -> bool {
    let v = (m, d);
    if h.from <= h.to {
        h.from <= v && v <= h.to
    } else {
        v >= h.from || v <= h.to
    }
}

/// The later row wins when two overlap.
pub fn hat_for(table: &[Hat], m: u8, d: u8) -> Option<&'static str> {
    table.iter().rev().find(|h| in_range(h, m, d)).map(|h| h.name)
}

/// The tuck's hidden arrow strip: 24 x 52 px at the screen edge where he
/// sits; the arrow is invisible until hover or focus (0.7 on touch screens),
/// points in, flips when tucked, and a press tucks or untucks him.
pub const ARROW_W: u32 = 24;
pub const ARROW_H: u32 = 52;

pub fn arrow_opacity(hover_or_focus: bool, touch: bool) -> f32 {
    if touch {
        0.7
    } else if hover_or_focus {
        1.0
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// +1 points toward the screen's inside (he is out), -1 toward the edge (tucked: flipped).
pub fn arrow_direction(edge: Edge, tucked: bool) -> i8 {
    let inward = match edge {
        Edge::Right => -1,
        Edge::Left => 1,
    };
    if tucked { -inward } else { inward }
}

impl FaceEvent {
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        let name = |l: &Look| match l {
            Look::Look => "look",
            Look::Wink => "wink",
            Look::Surprised => "surprised",
            Look::Happy => "happy",
        };
        match self {
            FaceEvent::Eyes { look, ms, follow, still } => json!({"t":"eyes","look":name(look),"ms":ms,"follow":follow,"still":still}),
            FaceEvent::Sleepy { z } => json!({"t":"sleepy","z":z}),
            FaceEvent::Peek { ms, still } => json!({"t":"peek","ms":ms,"still":still}),
        }
    }
}
