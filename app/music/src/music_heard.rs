//! What the person listened to, from the player's status as the window asks
//! for it: a track is one listen from when it begins until another begins or
//! playback ends, and how far it got is how many seconds it counts for
//! (`history::counts` decides whether it is a line of the history).

/// The track being heard and the furthest position reached in it.
#[derive(Default)]
pub(crate) struct Heard(Option<(String, u64)>);

impl Heard {
    /// The player's track now (None: nothing plays) and its position. The
    /// listen that just ended, with its seconds, when this is another track
    /// or none; a track that starts over (a position far back) ends too.
    pub(crate) fn see(&mut self, now: Option<&str>, position_ms: u64) -> Option<(String, u32)> {
        let ended = match (&self.0, now) {
            (Some((id, far)), Some(n)) if id == n && position_ms + 10_000 >= *far => None,
            (Some((id, far)), _) => Some((id.clone(), (*far / 1000) as u32)),
            (None, _) => None,
        };
        match now {
            Some(n) => match &mut self.0 {
                Some((id, far)) if id == n && ended.is_none() => *far = (*far).max(position_ms),
                slot => *slot = Some((n.to_string(), position_ms)),
            },
            None => self.0 = None,
        }
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listen_ends_when_another_track_begins_or_nothing_plays() {
        let mut h = Heard::default();
        assert_eq!(h.see(Some("a"), 0), None);
        assert_eq!(h.see(Some("a"), 5_000), None);
        assert_eq!(h.see(Some("a"), 31_000), None);
        // the next track: the first counts for how far it got
        assert_eq!(h.see(Some("b"), 200), Some(("a".into(), 31)));
        assert_eq!(h.see(Some("b"), 90_000), None);
        assert_eq!(h.see(None, 0), Some(("b".into(), 90)));
        assert_eq!(h.see(None, 0), None);
    }

    #[test]
    fn a_track_played_again_is_a_second_listen_and_a_small_seek_back_is_not() {
        let mut h = Heard::default();
        h.see(Some("a"), 100_000);
        assert_eq!(h.see(Some("a"), 95_000), None, "a seek back of seconds");
        // repeat one: back at the start
        assert_eq!(h.see(Some("a"), 300), Some(("a".into(), 100)));
        assert_eq!(h.see(Some("a"), 60_000), None);
        assert_eq!(h.see(None, 0), Some(("a".into(), 60)));
    }
}
