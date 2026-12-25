//! What the person listened to, from the player's status as the window asks
//! for it: a track is one listen from when it begins until another begins or
//! playback ends. A listen is written to the history as soon as it counts
//! (`history::counts`: over half of the song, or 4 minutes), while the app is
//! unlocked and its storage reachable, not at its end, which may be a lock.

/// The track being heard, the furthest position reached in it, and whether
/// the listen was written already.
#[derive(Default)]
pub(crate) struct Heard(Option<(String, u64, bool)>);

impl Heard {
    /// The player's track now (None: nothing plays) and its position. The
    /// listen that just ended and was not written, with its seconds, when
    /// this is another track or none; a track that starts over (a position
    /// far back) ends too.
    pub(crate) fn see(&mut self, now: Option<&str>, position_ms: u64) -> Option<(String, u32)> {
        let same = matches!((&self.0, now), (Some((id, far, _)), Some(n)) if id == n && position_ms + 10_000 >= *far);
        if same {
            if let Some((_, far, _)) = &mut self.0 { *far = (*far).max(position_ms); }
            return None;
        }
        let ended = match &self.0 {
            Some((id, far, false)) => Some((id.clone(), (*far / 1000) as u32)),
            _ => None,
        };
        self.0 = now.map(|n| (n.to_string(), position_ms, false));
        ended
    }

    /// The listen under way, once `counts(length_s, seconds so far)` says it
    /// is a line of the history; once for each listen.
    pub(crate) fn counted(&mut self, counts: impl Fn(u32) -> bool) -> Option<(String, u32)> {
        let (id, far, written) = self.0.as_mut()?;
        let secs = (*far / 1000) as u32;
        if *written || !counts(secs) { return None; }
        *written = true;
        Some((id.clone(), secs))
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

    #[test]
    fn a_listen_is_written_when_it_counts_and_not_again_at_its_end() {
        let mut h = Heard::default();
        let counts = |secs: u32| secs >= 100;
        h.see(Some("a"), 0);
        h.see(Some("a"), 60_000);
        assert_eq!(h.counted(counts), None, "not yet");
        h.see(Some("a"), 101_000);
        assert_eq!(h.counted(counts), Some(("a".into(), 101)));
        assert_eq!(h.counted(counts), None, "once");
        // a lock or the next song finds nothing left to write
        assert_eq!(h.see(Some("b"), 0), None);
        // and the repeat of a written song is a new listen that counts again
        h.see(Some("b"), 120_000);
        assert_eq!(h.counted(counts), Some(("b".into(), 120)));
        h.see(Some("b"), 100);
        h.see(Some("b"), 130_000);
        assert_eq!(h.counted(counts), Some(("b".into(), 130)));
    }
}
