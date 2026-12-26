//! How visitors reach a site's boxes, as far as the rest needs to know: which
//! addresses it has and what it may carry. Another way in is another [`Way`];
//! records, packing and serving stay as they are (docs/design/sites.md, The
//! way in).

const MIB: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    /// The most one file may be, in bytes.
    pub file: u64,
    /// The most a site's pictures, audio and downloads may be together.
    pub media: u64,
    pub video: bool,
    /// What a member is told to do with a file it does not carry.
    pub instead: &'static str,
}

/// Cloudflare Tunnel. Its free plan names no number for traffic, but its terms
/// allow no video and no "disproportionate percentage of pictures, audio
/// files, or other large files", for all sites together: the numbers are ours.
pub const TUNNEL: Way = Way {
    file: 25 * MIB,
    media: 200 * MIB,
    video: false,
    instead: "Keep it with a video or file service and link to it from the site.",
};
