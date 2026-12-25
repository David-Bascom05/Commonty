//! What is worked out from the whole catalog, kept while the catalog is the
//! same one (`Shared::version`). Each of these walks every file, so a sync
//! with nothing new must do none of them: its work would grow with the files
use super::*;

/// Every file's wanted ratio, as `wanted_ratios` answers
type Wanted = std::sync::Arc<HashMap<Hash, (u64, u64)>>;

#[derive(Default)]
pub(super) struct Memo {
    quiet: Option<(u64, [u8; 32])>,
    key: Option<(u64, String)>,
    wanted: Option<(u64, Wanted)>,
    coming: Option<u64>,
    // the catalog's version and the boxes it was worked out for, and when
    health: Option<(u64, Vec<u64>, u64)>,
    // the version and the keep records' context at which none was due, when
    // that was seen, and until when it holds
    keeps: Option<(u64, String, u64, u64)>,
}

impl Client {
    fn memo(&self) -> std::sync::MutexGuard<'_, Memo> {
        self.memo.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `quiet_hash` of the catalog
    pub(super) fn quiet_now(&self) -> [u8; 32] {
        let version = self.cat.version();
        if let Some((_, hash)) = self.memo().quiet.filter(|(v, _)| *v == version) {
            return hash;
        }
        let hash = quiet_hash(&self.cat);
        self.memo().quiet = Some((version, hash));
        hash
    }

    // What changed in the shared catalog, as a short hash of it without the
    // times places last answered (which move every sync)
    pub(super) fn change_key(&self) -> String {
        let version = self.cat.version();
        if let Some((_, key)) = self.memo().key.as_ref().filter(|(v, _)| *v == version) {
            return key.clone();
        }
        let key = change_key_of(&self.cat);
        self.memo().key = Some((version, key.clone()));
        key
    }

    pub fn wanted_ratios(&self) -> std::sync::Arc<HashMap<Hash, (u64, u64)>> {
        let version = self.cat.version();
        if let Some((_, wanted)) = self.memo().wanted.as_ref().filter(|(v, _)| *v == version) {
            return wanted.clone();
        }
        let wanted = std::sync::Arc::new(self.walk_wanted_ratios());
        self.memo().wanted = Some((version, wanted.clone()));
        wanted
    }

    /// `find_coming`, unless nothing was on its way and nothing has changed
    pub(super) fn refresh_views(&mut self) {
        let version = self.cat.version();
        // something on its way can arrive with no change of the catalog
        let waiting = !self.coming.unread.is_empty() || !self.coming.still_newest.is_empty();
        if self.memo().coming.replace(version) != Some(version) || waiting {
            self.find_coming();
        }
    }

    /// Whether the health worked out last still stands: the same catalog
    /// and boxes, within the hour after which it is put again anyway
    pub(super) fn health_stands(&self) -> bool {
        let version = self.cat.version();
        let mut boxes: Vec<u64> = self.stores.keys().copied().collect();
        boxes.sort_unstable();
        let now = self.now();
        let mut memo = self.memo();
        if memo.health.as_ref().is_some_and(|(v, b, at)| *v == version && *b == boxes && now >= *at && now - *at < TELL_AGAIN) {
            return true;
        }
        memo.health = Some((version, boxes, now));
        false
    }

    /// Whether no keep record was due at the last look, and none can have
    /// come due since: the same catalog, boxes that answer and account, and
    /// before the oldest record is to be signed again
    pub(super) fn keeps_current(&self, context: &str, now: u64) -> bool {
        let version = self.cat.version();
        self.memo().keeps.as_ref().is_some_and(|(v, c, at, until)| *v == version && c == context && now >= *at && now < *until)
    }

    pub(super) fn keeps_none_due(&self, context: String, at: u64, until: u64) {
        let version = self.cat.version();
        self.memo().keeps = Some((version, context, at, until));
    }
}
