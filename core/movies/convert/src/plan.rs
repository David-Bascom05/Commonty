//! What ffmpeg is asked to do: H.264 and AAC in fragmented MP4, from a
//! point in the film, on the machine's hardware encoder where it has one.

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

/// ffmpeg's arguments: the original read from `input` (a session's
/// address, `serve`, so ffmpeg seeks by ranges) from `from` seconds in, the
/// first audio track (or `audio`), stereo AAC; `burn`: an image subtitle
/// track to burn into the picture.
pub fn args(input: &str, enc: Encoder, t: Target, from: f64, audio: Option<u32>, burn: Option<u32>) -> Vec<String> {
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-nostdin".into()];
    if enc == Encoder::Vaapi { a.extend(["-vaapi_device".into(), "/dev/dri/renderD128".into()]); }
    // a seek before the input: from the keyframe before, fast
    if from > 0.0 { a.extend(["-ss".into(), format!("{from:.3}")]); }
    a.extend(["-i".into(), input.into()]);
    let scale = format!("scale=-2:'min({},ih)'", t.height);
    let filter = match burn {
        Some(s) => format!("[0:v:0][0:s:{s}]overlay,{scale}"),
        None => scale,
    };
    let filter = match enc {
        Encoder::Vaapi => format!("{filter},format=nv12,hwupload"),
        _ => filter,
    };
    a.extend(["-map".into(), "0:v:0".into(), "-map".into(), format!("0:a:{}?", audio.unwrap_or(0))]);
    a.extend([if burn.is_some() { "-filter_complex".into() } else { "-vf".into() }, filter]);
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
    a.extend(["-f".into(), "mp4".into(), "-movflags".into(), "frag_keyframe+empty_moov+default_base_moof".into(),
        "-frag_duration".into(), format!("{}", u64::from(SEGMENT_SECONDS) * 1_000_000), "pipe:1".into()]);
    a
}

/// The MediaSource type of what `args` makes.
pub const MIME: &str = "video/mp4; codecs=\"avc1.640028, mp4a.40.2\"";
