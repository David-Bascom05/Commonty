// Raw sealed mail is an incoming queue, not a protected file commit. Box
// counts do not prove independent homes or recovery metadata. Keep the hold
// until an authorized device has committed mail through normal storage.

pub fn acks_needed(fetchers: u64) -> u64 {
    if fetchers >= 2 {
        2
    } else {
        1
    }
}

pub fn may_drop(_box_acks: u64, _fetchers: u64, device_took: bool) -> bool {
    device_took
}
