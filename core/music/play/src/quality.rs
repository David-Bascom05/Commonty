//! Which copy to play (music.md, Quality; Threats T18): the original on
//! Wi-Fi and wired, the small Opus copy on a metered network unless the
//! person turned on the original on mobile data.
use serde::{Deserialize, Serialize};

/// What the system says of the network now (Android's
/// `ConnectivityManager`, Windows' cost, NetworkManager's metered flag,
/// macOS' constrained path).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    pub metered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Version {
    Original,
    Small,
}

/// The copy to read. A track with no small copy (a lossy original small
/// enough already, or one not yet made) plays its original everywhere.
pub fn choose(has_small: bool, network: Network, original_on_data: bool) -> Version {
    if has_small && network.metered && !original_on_data {
        Version::Small
    } else {
        Version::Original
    }
}
