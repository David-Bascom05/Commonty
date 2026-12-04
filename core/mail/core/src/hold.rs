// The hold (docs/design/email.md, Receiving): sealed messages wait in the
// mail Worker until the member's boxes take them. A message goes once two of
// the boxes the member named have it (one, if only one is named), or once one
// of the member's devices took it in itself.

pub fn acks_needed(fetchers: u64) -> u64 {
    if fetchers >= 2 {
        2
    } else {
        1
    }
}

pub fn may_drop(box_acks: u64, fetchers: u64, device_took: bool) -> bool {
    device_took || box_acks >= acks_needed(fetchers)
}
