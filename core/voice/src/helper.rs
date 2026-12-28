//! Offloading to the member's own devices (docs/design/dictation.md,
//! Offloading): the helper's record, who may ask, when to ask, the frames
//! that move on `commonty/ai/1`, and finishing on this device when a helper
//! goes away. The connection itself is the app's transport; this is every
//! decision and every byte format around it, so it can be tested alone.
use serde::{Deserialize, Serialize};

pub const ALPN: &str = "commonty/ai/1";
/// Where a helper says it is one, in the member's own space.
pub const DIR: &str = ".commonty/dictation/helpers/";
/// A record older than this is not believed to be a helper any more.
pub const FRESH: u64 = 7 * 86_400;
/// The most audio one request carries, seconds (a dictation is ten minutes at most).
pub const MOST_SECONDS: usize = 600;
/// The largest frame either end reads; anything bigger closes the connection.
pub const MOST_FRAME: usize = 64 * 1024;
/// Below this battery a helper refuses (percent).
pub const LOW_BATTERY: u8 = 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Helper {
    /// the device key, hex
    pub device: String,
    /// how to reach it (the transport's address, opaque here)
    pub reach: String,
    /// the model files it holds, by SHA-256
    pub models: Vec<String>,
    /// seconds of audio it recognises per second, measured
    pub speed: f32,
    pub at: u64,
}

impl Helper {
    pub fn path(&self) -> Option<String> {
        (!self.device.is_empty() && self.device.len() <= 128 && self.device.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("{DIR}{}", self.device))
    }
}

/// Whether to ask a helper at all: the model is not here, or this device
/// recognises slower than the audio arrives, or the member chose it.
pub fn should_ask(have_model: bool, local_speed: Option<f32>, member_chose: bool) -> bool {
    member_chose || !have_model || local_speed.is_none_or(|s| s < 1.0)
}

/// The helpers worth asking, the right one first: fresh, never this device, holding the model, the
/// fastest first (a tie goes to the newest record, then to the device name, so the order is one answer).
pub fn order<'a>(helpers: &'a [Helper], me: &str, model: &str, now: u64) -> Vec<&'a Helper> {
    let mut all: Vec<&Helper> = helpers
        .iter()
        .filter(|h| h.device != me && h.models.iter().any(|m| m == model) && h.at <= now + 300 && now.saturating_sub(h.at) <= FRESH && h.speed > 0.0 && h.speed.is_finite())
        .collect();
    all.sort_by(|a, b| b.speed.total_cmp(&a.speed).then(b.at.cmp(&a.at)).then(a.device.cmp(&b.device)));
    all
}

/// The fastest fresh helper that holds the model, never this device.
pub fn pick<'a>(helpers: &'a [Helper], me: &str, model: &str, now: u64) -> Option<&'a Helper> {
    helpers
        .iter()
        .filter(|h| h.device != me && h.models.iter().any(|m| m == model) && h.at <= now + 300 && now.saturating_sub(h.at) <= FRESH && h.speed > 0.0)
        .max_by(|a, b| a.speed.total_cmp(&b.speed))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// not a device the newest account link lists: closed before any audio moves
    NotMine,
    Battery,
    /// the helper's own member is dictating: theirs goes first
    Busy,
    TooMuch,
    /// the member turned helping off here (Settings), or this is a phone
    Off,
}

/// Whether this device helps at all: the one switch in Settings (`Device::helper`), and never
/// on a phone, whatever the switch says.
pub fn serves(phone: bool, switch: bool) -> bool {
    !phone && switch
}

/// What a helper checks before it reads one frame of audio. `account_devices`
/// is the newest link's device keys, which is not the peer's say-so.
pub fn admit(peer: &str, account_devices: &[String], battery: Option<u8>, charging: bool, own_dictation: bool) -> Result<(), Refusal> {
    if !account_devices.iter().any(|d| d == peer) {
        return Err(Refusal::NotMine);
    }
    if own_dictation {
        return Err(Refusal::Busy);
    }
    if !charging && battery.is_some_and(|b| b < LOW_BATTERY) {
        return Err(Refusal::Battery);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "camelCase")]
pub enum Frame {
    /// first: the request's options
    Ask { languages: Vec<String>, vocabulary: Vec<String>, model: String, clean_up: bool },
    /// 16-bit little-endian mono PCM at 16 kHz, base64
    Audio { pcm: String },
    /// no more audio
    End,
    Partial { text: String },
    Final { text: String, lang: Option<String> },
    Refused { why: String },
}

pub fn encode_pcm(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()).collect()
}

pub fn decode_pcm(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect()
}

/// Reads one frame's bytes: bounded before parsed.
pub fn read_frame(bytes: &[u8]) -> Option<Frame> {
    if bytes.len() > MOST_FRAME {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

/// The audio a helper has been sent so far, held in memory only and counted:
/// more than a dictation can be ends the request.
#[derive(Default)]
pub struct Intake {
    pcm: Vec<f32>,
}

impl Intake {
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Refusal> {
        let add = decode_pcm(bytes);
        if self.pcm.len() + add.len() > MOST_SECONDS * crate::audio::RATE as usize {
            return Err(Refusal::TooMuch);
        }
        self.pcm.extend(add);
        Ok(())
    }

    pub fn take(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.pcm)
    }
}

impl Drop for Intake {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.pcm.zeroize();
    }
}

/// A dictation helped: the helper's answer, or this device finishing alone
/// with the audio it kept when the helper fails or goes away.
pub fn helped<T, E>(helper: impl FnOnce() -> Result<T, E>, local: impl FnOnce() -> Result<T, E>) -> (Result<T, E>, bool) {
    match helper() {
        Ok(t) => (Ok(t), true),
        Err(_) => (local(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hp(device: &str, speed: f32, at: u64, models: &[&str]) -> Helper {
        Helper { device: device.into(), reach: String::new(), models: models.iter().map(|m| m.to_string()).collect(), speed, at }
    }

    #[test]
    fn the_right_computer_is_asked_first_and_the_wrong_ones_never() {
        let now = 10_000_000;
        let all = [
            hp("aa", 3.0, now - 10, &["m"]),
            hp("bb", 9.0, now - 10, &["m"]),
            hp("cc", 20.0, now - 10, &["other"]),
            hp("dd", 30.0, now - FRESH - 1, &["m"]),
            hp("ee", 5.0, now - 10, &["m"]),
            hp("me", 99.0, now - 10, &["m"]),
            hp("ff", 0.0, now - 10, &["m"]),
            hp("gg", f32::NAN, now - 10, &["m"]),
            hp("hh", 5.0, now - 5, &["m"]),
        ];
        let names: Vec<&str> = order(&all, "me", "m", now).iter().map(|x| x.device.as_str()).collect();
        // fastest first; a tie goes to the newer record; not this device, not one without the model,
        // not a stale record, not one that measured nothing
        assert_eq!(names, ["bb", "hh", "ee", "aa"]);
        assert_eq!(pick(&all, "me", "m", now).map(|x| x.device.as_str()), Some("bb"));
        assert!(order(&all, "me", "none", now).is_empty());
    }

    fn h(device: &str, models: &[&str], speed: f32, at: u64) -> Helper {
        Helper { device: device.into(), reach: "x".into(), models: models.iter().map(|m| m.to_string()).collect(), speed, at }
    }

    #[test]
    fn the_fastest_fresh_helper_with_the_model_is_asked_and_never_this_device() {
        let now = 10_000_000;
        let hs = vec![
            h("aa", &["m1"], 5.0, now - 100),
            h("bb", &["m1"], 12.0, now - 100),
            h("cc", &["m2"], 40.0, now - 100),
            h("dd", &["m1"], 30.0, now - FRESH - 1),
            h("ee", &["m1"], 90.0, now + 100_000),
            h("ff", &["m1"], 0.0, now),
        ];
        assert_eq!(pick(&hs, "me", "m1", now).unwrap().device, "bb");
        assert_eq!(pick(&hs, "bb", "m1", now).unwrap().device, "aa");
        assert!(pick(&hs, "me", "m3", now).is_none());
        assert!(should_ask(false, Some(3.0), false));
        assert!(should_ask(true, Some(0.6), false));
        assert!(should_ask(true, Some(3.0), true));
        assert!(!should_ask(true, Some(3.0), false));
        assert!(should_ask(true, None, false));
    }

    #[test]
    fn only_the_members_own_devices_are_admitted_and_the_helper_looks_after_itself() {
        let mine = vec!["a1".to_string(), "b2".to_string()];
        assert_eq!(admit("zz", &mine, Some(90), false, false), Err(Refusal::NotMine), "a box, a removed device, another member");
        assert_eq!(admit("", &mine, Some(90), false, false), Err(Refusal::NotMine));
        assert_eq!(admit("a1", &mine, Some(10), false, false), Err(Refusal::Battery));
        assert_eq!(admit("a1", &mine, Some(10), true, false), Ok(()));
        assert_eq!(admit("a1", &mine, None, false, false), Ok(()));
        assert_eq!(admit("a1", &mine, Some(90), false, true), Err(Refusal::Busy));
        // not mine wins over every other reason: nothing is learned by a stranger
        assert_eq!(admit("zz", &mine, Some(5), false, true), Err(Refusal::NotMine));
    }

    #[test]
    fn a_phone_never_helps_and_a_computer_helps_only_while_the_switch_is_on() {
        assert!(!serves(true, true));
        assert!(!serves(true, false));
        assert!(!serves(false, false));
        assert!(serves(false, true));
    }

    #[test]
    fn audio_frames_round_trip_and_are_bounded() {
        let pcm: Vec<f32> = (0..1600).map(|i| (i as f32 / 100.0).sin() * 0.8).collect();
        let back = decode_pcm(&encode_pcm(&pcm));
        assert_eq!(back.len(), pcm.len());
        assert!(pcm.iter().zip(&back).all(|(a, b)| (a - b).abs() < 1e-3));
        assert_eq!(encode_pcm(&[5.0, -5.0]), [0xFF, 0x7F, 0x01, 0x80]);
        let f = Frame::Ask { languages: vec!["en".into()], vocabulary: vec!["Commonty".into()], model: "m1".into(), clean_up: true };
        assert_eq!(read_frame(&serde_json::to_vec(&f).unwrap()), Some(f));
        assert_eq!(read_frame(&vec![b' '; MOST_FRAME + 1]), None);
        assert_eq!(read_frame(b"{\"frame\":\"nonsense\"}"), None);
        let mut i = Intake::default();
        assert!(i.push(&vec![0u8; 2 * 16_000 * MOST_SECONDS]).is_ok());
        assert_eq!(i.push(&[0, 0]), Err(Refusal::TooMuch));
        assert_eq!(i.take().len(), 16_000 * MOST_SECONDS);
    }

    #[test]
    fn a_lost_helper_means_this_device_finishes_alone() {
        let (r, by_helper) = helped(|| Err::<String, &str>("connection lost"), || Ok("local text".to_string()));
        assert_eq!((r, by_helper), (Ok("local text".to_string()), false));
        let (r, by_helper) = helped(|| Ok::<_, &str>("helper text"), || Err("never run"));
        assert_eq!((r, by_helper), (Ok("helper text"), true));
        let (r, _) = helped(|| Err::<(), _>("lost"), || Err("cannot"));
        assert_eq!(r, Err("cannot"));
    }

    #[test]
    fn a_helper_record_names_a_safe_path_only() {
        assert_eq!(h("ab12", &[], 1.0, 1).path().as_deref(), Some(".commonty/dictation/helpers/ab12"));
        assert!(h("../x", &[], 1.0, 1).path().is_none());
        assert!(h("", &[], 1.0, 1).path().is_none());
    }
}
