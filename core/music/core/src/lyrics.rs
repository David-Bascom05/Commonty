//! Lyrics (music.md, Metadata and lyrics): synced LRC lines from a file's
//! tags or LRCLIB, and the line to show at a point in the song.

/// Lines kept from one LRC text.
pub const MAX_LINES: usize = 4096;

/// "[mm:ss.xx]text" lines (several stamps on a line repeat it; `[offset:]`
/// moves every line), sorted by time. Plain text gives none.
pub fn parse_lrc(s: &str) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut offset: i64 = 0;
    for line in s.lines() {
        let mut rest = line.trim();
        let mut stamps = Vec::new();
        while let Some(body) = rest.strip_prefix('[') {
            let Some(close) = body.find(']') else { break };
            let tag = &body[..close];
            rest = &body[close + 1..];
            if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse().unwrap_or(0);
            } else if let Some(ms) = stamp(tag) {
                stamps.push(ms);
            }
        }
        for ms in stamps {
            if out.len() < MAX_LINES {
                out.push((ms, rest.trim().to_string()));
            }
        }
    }
    // LRC's offset: positive shows the lines sooner
    for l in &mut out {
        l.0 = (i64::from(l.0) - offset).clamp(0, i64::from(u32::MAX)) as u32;
    }
    out.sort_by_key(|l| l.0);
    out
}

/// "mm:ss", "mm:ss.xx" or "mm:ss.xxx" as milliseconds.
fn stamp(t: &str) -> Option<u32> {
    let (m, s) = t.split_once(':')?;
    let m: u32 = m.trim().parse().ok()?;
    let (s, frac) = s.split_once(['.', ':']).unwrap_or((s, "0"));
    let s: u32 = s.parse().ok()?;
    if s >= 60 || m > 999 || frac.is_empty() || frac.len() > 3 || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let f: u32 = frac.parse().ok()?;
    let ms = match frac.len() {
        1 => f * 100,
        2 => f * 10,
        _ => f,
    };
    Some(m * 60_000 + s * 1000 + ms)
}

/// LRC text for synced lines.
pub fn to_lrc(lines: &[(u32, String)]) -> String {
    let mut s = String::new();
    for (ms, text) in lines {
        s.push_str(&format!("[{:02}:{:02}.{:02}]{}\n", ms / 60_000, ms / 1000 % 60, ms % 1000 / 10, text));
    }
    s
}

/// The line showing at `ms`: the last that started at or before it.
pub fn current(lines: &[(u32, String)], ms: u32) -> Option<usize> {
    match lines.partition_point(|l| l.0 <= ms) {
        0 => None,
        n => Some(n - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc() {
        let l = parse_lrc("[ar:Someone]\n[00:12.50]First\n[00:05.00][01:00.00]Chorus\nnot a line\n[00:20]Bare");
        assert_eq!(l, vec![(5000, "Chorus".into()), (12500, "First".into()), (20000, "Bare".into()), (60000, "Chorus".into())]);
        assert_eq!(current(&l, 0), None);
        assert_eq!(current(&l, 12_499), Some(0));
        assert_eq!(current(&l, 12_500), Some(1));
        assert_eq!(parse_lrc(&to_lrc(&l)), l);
    }

    #[test]
    fn offset_moves_lines() {
        assert_eq!(parse_lrc("[offset:+500]\n[00:01.00]a"), vec![(500, "a".into())]);
        assert_eq!(parse_lrc("[offset:+5000]\n[00:01.00]a"), vec![(0, "a".into())]);
    }

    #[test]
    fn plain_gives_none() {
        assert!(parse_lrc("Yesterday\nall my troubles").is_empty());
        assert!(parse_lrc("[99:99.99]x").is_empty());
    }
}
