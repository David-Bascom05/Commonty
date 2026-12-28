//! What ffmpeg is asked to do: H.264 and AAC in fragmented MP4, from a
//! point in the film, on the machine's hardware encoder where it has one.
//! The file is untrusted: ffmpeg reads it only over the session's address
//! (`-protocol_whitelist http,tcp`, no file, playlist or data protocols),
//! with its demuxer pinned to the container recorded at import from a list
//! of real video demuxers (never concat, HLS or another playlist), and runs
//! in a sandbox (sandbox.rs).

pub use commonty_storage_convert::demuxer;

/// A hardware encoder the machine has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoder {
    /// libx264, on the processor
    Software,
    /// VA-API (Intel and AMD on Linux)
    Vaapi,
    /// NVIDIA's NVENC
    Nvenc,
    /// Intel's Quick Sync
    Qsv,
}

/// What the viewer's link and screen want.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// the picture's height at most (1080, 720, 480)
    pub height: u32,
    /// video kbit/s at most
    pub kbps: u32,
}

impl Target {
    /// The phone-friendly copy (movies.md, Playing): 1080p at about 4 Mbit/s.
    pub const COPY: Target = Target { height: 1080, kbps: 4000 };
    /// What an order or a Start asks for, held to what a player wants.
    pub fn asked(height: u32, kbps: u32) -> Target {
        let (height, kbps) = commonty_storage_convert::asked(height, kbps);
        Target { height, kbps }
    }
    /// What fits a link of this many kbit/s: four fifths of it for the
    /// picture, the rest for sound and slack.
    pub fn for_link(kbps: u32) -> Target {
        let video = (kbps.saturating_mul(4) / 5).saturating_sub(192).max(500);
        let height = if video >= 3500 { 1080 } else if video >= 1800 { 720 } else { 480 };
        Target { height, kbps: video.min(8000) }
    }
}

/// Seconds a segment holds, about.
pub const SEGMENT_SECONDS: u32 = 2;

/// What is copied as it is rather than encoded again (movies.md, Playing:
/// rewrapped): a Matroska or WebM file whose codecs the window plays is only
/// put into fragmented MP4, at a few percent of one core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copy {
    pub video: bool,
    /// the sound too; else it is made AAC
    pub audio: bool,
    /// the video is HEVC: named hvc1, as players want it in MP4
    pub hevc: bool,
}

impl Copy {
    pub fn byte(self) -> u8 { u8::from(self.video) | u8::from(self.audio) << 1 | u8::from(self.hevc) << 2 }
    pub fn from_byte(b: u8) -> Copy {
        let video = b & 1 != 0;
        Copy { video, audio: video && b & 2 != 0, hevc: video && b & 4 != 0 }
    }
}

/// Soundtracks an order can name: the byte's five bits left.
pub const MOST_SOUNDS: u32 = 32;
/// An order's copy byte: what is copied, and which soundtrack plays (0, the
/// film's first, is what a box that knows of no other reads).
pub fn order_byte(copy: Copy, sound: u32) -> u8 { copy.byte() | (sound.min(MOST_SOUNDS - 1) as u8) << 3 }
/// The soundtrack of an order's copy byte.
pub fn sound_of(b: u8) -> u32 { u32::from(b >> 3) }

/// ffmpeg's arguments: the original read from `input` (the session's
/// address), its container `container`, from `from` seconds in, the first
/// audio track (or `audio`), stereo AAC; `burn`: an image subtitle track to
/// burn into the picture.
pub fn args(input: &str, container: &str, enc: Encoder, t: Target, from: f64, audio: Option<u32>, burn: Option<u32>) -> Result<Vec<String>, String> {
    args_copying(input, container, enc, t, from, audio, burn, Copy::default())
}

/// The same, copying what `copy` says. A copied video keeps the file's own
/// times (the player's offset is 0, not `from`): its start is the keyframe
/// at or before `from`.
#[allow(clippy::too_many_arguments)]
pub fn args_copying(input: &str, container: &str, enc: Encoder, t: Target, from: f64, audio: Option<u32>, burn: Option<u32>, copy: Copy) -> Result<Vec<String>, String> {
    if copy.video && burn.is_none() {
        return copy_args(input, container, from, audio, copy);
    }
    let demux = demuxer(container).ok_or_else(|| format!("not a video container ffmpeg is trusted with: {container}"))?;
    if !input.starts_with("http://127.0.0.1:") && !input.starts_with("http://[::1]:") {
        return Err("ffmpeg reads only from this device's session".into());
    }
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-nostdin".into()];
    if enc == Encoder::Vaapi { a.extend(["-vaapi_device".into(), "/dev/dri/renderD128".into()]); }
    a.extend(["-protocol_whitelist".into(), "http,tcp".into()]);
    // the connection kept open: without it ffmpeg (8.1) loses a film's last
    // frames after it seeks to the index at the end and back
    a.extend(["-multiple_requests".into(), "1".into(), "-f".into(), demux.into()]);
    // a seek before the input: from the keyframe before, fast. A picture
    // subtitle burned in is read from a little before, so one already on
    // screen at the seek point is there at once; the rest is cut after
    let (before, after) = match burn {
        Some(_) => {
            let b = (from - BURN_LEAD).max(0.0);
            (b, from - b)
        }
        None => (from, 0.0),
    };
    if before > 0.0 { a.extend(["-ss".into(), format!("{before:.3}")]); }
    a.extend(["-i".into(), input.into()]);
    if after > 0.0 { a.extend(["-ss".into(), format!("{after:.3}")]); }
    let scale = format!("scale=-2:'min({},ih)'", t.height);
    // a burned-in picture subtitle: the overlay's output, named, is the video
    let filter = match burn {
        Some(s) => format!("[0:v:0][0:s:{s}]overlay,{scale}"),
        None => scale,
    };
    let filter = match enc {
        Encoder::Vaapi => format!("{filter},format=nv12,hwupload"),
        _ => filter,
    };
    if burn.is_some() {
        a.extend(["-filter_complex".into(), format!("{filter}[v]"), "-map".into(), "[v]".into()]);
    } else {
        a.extend(["-map".into(), "0:v:0".into(), "-vf".into(), filter]);
    }
    a.extend(["-map".into(), format!("0:a:{}?", audio.unwrap_or(0))]);
    let (codec, extra): (&str, Vec<&str>) = match enc {
        Encoder::Software => ("libx264", vec!["-preset", "veryfast", "-profile:v", "high", "-pix_fmt", "yuv420p"]),
        Encoder::Vaapi => ("h264_vaapi", vec![]),
        Encoder::Nvenc => ("h264_nvenc", vec!["-preset", "p4", "-profile:v", "high"]),
        Encoder::Qsv => ("h264_qsv", vec!["-preset", "faster"]),
    };
    a.extend(["-c:v".into(), codec.into()]);
    a.extend(extra.into_iter().map(String::from));
    let k = t.kbps;
    a.extend(["-b:v".into(), format!("{k}k"), "-maxrate".into(), format!("{}k", k + k / 2), "-bufsize".into(), format!("{}k", k * 2)]);
    // a keyframe at every segment's start, so each segment plays alone
    a.extend(["-force_key_frames".into(), format!("expr:gte(t,n_forced*{SEGMENT_SECONDS})")]);
    a.extend(["-c:a".into(), "aac".into(), "-ac".into(), "2".into(), "-b:a".into(), "160k".into()]);
    a.extend(["-map_chapters".into(), "-1".into(), "-f".into(), "mp4".into(), "-movflags".into(), MOVFLAGS.into(),
        "-frag_duration".into(), format!("{}", u64::from(SEGMENT_SECONDS) * 1_000_000), "pipe:1".into()]);
    Ok(a)
}

fn copy_args(input: &str, container: &str, from: f64, audio: Option<u32>, copy: Copy) -> Result<Vec<String>, String> {
    let demux = demuxer(container).ok_or_else(|| format!("not a video container ffmpeg is trusted with: {container}"))?;
    if !input.starts_with("http://127.0.0.1:") && !input.starts_with("http://[::1]:") {
        return Err("ffmpeg reads only from this device's session".into());
    }
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "http,tcp", "-multiple_requests", "1", "-f", demux].map(String::from).to_vec();
    if from > 0.0 { a.extend(["-ss".into(), format!("{from:.3}")]); }
    a.extend(["-copyts".into(), "-i".into(), input.into()]);
    a.extend(["-map".into(), "0:v:0".into(), "-map".into(), format!("0:a:{}?", audio.unwrap_or(0)), "-c:v".into(), "copy".into()]);
    if copy.hevc { a.extend(["-tag:v".into(), "hvc1".into()]); }
    if copy.audio {
        a.extend(["-c:a".into(), "copy".into()]);
    } else {
        a.extend(["-c:a", "aac", "-ac", "2", "-b:a", "160k"].map(String::from));
    }
    // AC-3 and E-AC-3 name their stream only in their first packet: the moov waits for it
    a.extend(["-map_chapters", "-1", "-f", "mp4", "-movflags"].map(String::from));
    // From a seek, the film's own times in each fragment (`frag_discont`):
    // ffmpeg would otherwise start the fragments at 0 behind an edit list,
    // which a MediaSource ignores, and the film from there played at its
    // start (a seek or a resume showed the wrong place, then ran out). Not
    // from the start, where a B-frame's or a sound's priming time before 0
    // would be written as a time near 2^64
    let discont = if from > 0.0 { "+frag_discont" } else { "" };
    // a fragment each second too, not only at each keyframe: a film's
    // keyframes can be ten seconds (12 MB at 1080p) apart, and the first
    // picture waited on all of it
    a.extend([format!("{MOVFLAGS}+delay_moov{discont}"), "-frag_duration".into(), "1000000".into(), "pipe:1".into()]);
    Ok(a)
}

/// Whether ffmpeg's output for these is a rewrap from a seek, whose
/// fragments are re-timed as they are cut (segments.rs, `Segments::retimed`)
pub fn retimes(from: f64, burn: Option<u32>, copy: Copy) -> bool { copy.video && burn.is_none() && from > 0.0 }

/// Fragmented MP4 as a MediaSource plays it. A film's chapters would come
/// out as a third, text track the window has no use for (`-map_chapters
/// -1` above). B-frames make the first picture's time later than its
/// decoding: written as negative composition offsets
/// (`negative_cts_offsets`), not as an edit list, which a MediaSource
/// ignores, so the picture would run two frames behind the sound.
pub const MOVFLAGS: &str = "frag_keyframe+empty_moov+default_base_moof+negative_cts_offsets";

/// Seconds read before a seek when a picture subtitle is burned in: longer
/// than one stays on screen.
const BURN_LEAD: f64 = 8.0;

/// The MediaSource type of what `args` makes.
pub const MIME: &str = "video/mp4; codecs=\"avc1.640028, mp4a.40.2\"";
