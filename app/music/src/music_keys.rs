//! The computer's own media controls (docs/design/music.md, Gaps 9): a
//! keyboard's or headphones' keys and the system's media panel, whichever
//! window has the focus. MPRIS over D-Bus on Linux, the System Media Transport
//! Controls on Windows. They are told what plays by the player itself, from
//! what it holds of its queue; locked, they show and move within that queue
//! and nothing else. The cover stays out: it could be handed over only as a
//! file in the open or in words other programs may keep.
use commonty_music_play::Player;
use std::sync::{Arc, Weak};

/// What the system shows; none without a song
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    title: String,
    artists: Vec<String>,
    album: String,
    playing: bool,
    ms: u64,
    length: Option<u64>,
    /// the song's place among the queue's songs
    at: usize,
}

fn shown(p: &Player) -> Option<Shown> {
    let (s, t) = (p.status(), p.tags()?);
    s.track.as_ref()?;
    Some(Shown {
        title: t.title.unwrap_or_else(|| "Untitled".into()),
        artists: t.artists,
        album: t.album.unwrap_or_default(),
        playing: s.playing,
        ms: s.position_ms,
        length: s.length_ms,
        at: s.at,
    })
}

/// A key or a button of the panel; one the player refuses changes nothing
fn press(p: &Weak<Player>, how: impl FnOnce(&Player) -> Result<(), commonty_music_play::Refused>) {
    if let Some(p) = p.upgrade() {
        if let Err(e) = how(&p) { eprintln!("music: a media key: {e:?}"); }
    }
}

/// The controls for this player, as long as it lives. A system without them
/// goes without; it is under Recent errors.
pub(crate) fn offer(player: &Arc<Player>) {
    let p = Arc::downgrade(player);
    let mut there = None;
    let mut tried = false;
    let told = player.on_change(move || {
        if !std::mem::replace(&mut tried, true) {
            match system::Controls::new(p.clone()) {
                Ok(c) => there = Some(c),
                Err(e) => eprintln!("music: the system's media controls: {e}"),
            }
        }
        let (Some(c), Some(p)) = (&there, p.upgrade()) else { return };
        let now = shown(&p);
        drop(p);
        if let Err(e) = c.show(now) { eprintln!("music: the system's media controls: {e}"); }
    });
    if let Err(e) = told { eprintln!("music: the system's media controls: {e}"); }
}

#[cfg(target_os = "linux")]
mod system {
    use super::{press, shown, Shown};
    use commonty_music_play::Player;
    use std::collections::HashMap;
    use std::sync::Weak;
    use zbus::blocking::{connection::Builder, Connection};
    use zbus::zvariant::{ObjectPath, Value};

    pub(super) const PATH: &str = "/org/mpris/MediaPlayer2";
    const FACE: &str = "org.mpris.MediaPlayer2.Player";
    const NONE: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

    fn track(at: usize) -> String { format!("/org/commonty/app/song/{at}") }

    fn status(s: Option<&Shown>) -> &'static str {
        match s {
            None => "Stopped",
            Some(s) if s.playing => "Playing",
            Some(_) => "Paused",
        }
    }

    fn words(s: Option<Shown>) -> HashMap<String, Value<'static>> {
        let path = |p: String| Value::from(ObjectPath::try_from(p).expect("a path of our own"));
        let Some(s) = s else { return HashMap::from([("mpris:trackid".to_string(), path(NONE.into()))]) };
        let mut m = HashMap::from([
            ("mpris:trackid".to_string(), path(track(s.at))),
            ("xesam:title".to_string(), Value::from(s.title)),
            ("xesam:artist".to_string(), Value::from(s.artists)),
            ("xesam:album".to_string(), Value::from(s.album)),
        ]);
        if let Some(l) = s.length { m.insert("mpris:length".to_string(), Value::from(micro(l))); }
        m
    }

    fn micro(ms: u64) -> i64 { i64::try_from(ms.saturating_mul(1000)).unwrap_or(i64::MAX) }

    struct App;
    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl App {
        fn raise(&self) {}
        fn quit(&self) {}
        #[zbus(property)]
        fn can_quit(&self) -> bool { false }
        #[zbus(property)]
        fn can_raise(&self) -> bool { false }
        #[zbus(property)]
        fn has_track_list(&self) -> bool { false }
        #[zbus(property)]
        fn identity(&self) -> &str { "Commonty" }
        #[zbus(property)]
        fn supported_uri_schemes(&self) -> Vec<String> { vec![] }
        #[zbus(property)]
        fn supported_mime_types(&self) -> Vec<String> { vec![] }
    }

    struct Keys(Weak<Player>);
    impl Keys {
        fn now(&self) -> Option<Shown> { self.0.upgrade().and_then(|p| shown(&p)) }
    }
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Keys {
        fn next(&self) { press(&self.0, Player::next); }
        fn previous(&self) { press(&self.0, Player::previous); }
        fn pause(&self) { press(&self.0, |p| { p.pause(); Ok(()) }); }
        fn play_pause(&self) { press(&self.0, Player::toggle); }
        fn stop(&self) { press(&self.0, |p| { p.pause(); Ok(()) }); }
        fn play(&self) { press(&self.0, Player::play); }
        /// by so many microseconds, past the end: the next song
        fn seek(&self, by: i64) {
            press(&self.0, |p| {
                let s = p.status();
                let to = i64::try_from(s.position_ms).unwrap_or(0).saturating_add(by / 1000).max(0) as u64;
                if s.length_ms.is_some_and(|l| to > l) { p.next() } else { p.seek(to) }
            });
        }
        /// for another song than the one that plays by now: nothing
        fn set_position(&self, song: ObjectPath<'_>, to: i64) {
            press(&self.0, |p| {
                let s = p.status();
                let to = to / 1000;
                if song.as_str() != track(s.at) || to < 0 || s.length_ms.is_some_and(|l| to as u64 > l) { return Ok(()); }
                p.seek(to as u64)
            });
        }
        fn open_uri(&self, _uri: &str) -> zbus::fdo::Result<()> { Err(zbus::fdo::Error::NotSupported("Commonty plays its own library".into())) }
        #[zbus(property)]
        fn playback_status(&self) -> &str { status(self.now().as_ref()) }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, Value<'static>> { words(self.now()) }
        #[zbus(property(emits_changed_signal = "false"))]
        fn position(&self) -> i64 { self.now().map_or(0, |s| micro(s.ms)) }
        #[zbus(property)]
        fn rate(&self) -> f64 { 1.0 }
        #[zbus(property)]
        fn minimum_rate(&self) -> f64 { 1.0 }
        #[zbus(property)]
        fn maximum_rate(&self) -> f64 { 1.0 }
        #[zbus(property)]
        fn volume(&self) -> f64 { 1.0 }
        #[zbus(property)]
        fn can_go_next(&self) -> bool { self.now().is_some() }
        #[zbus(property)]
        fn can_go_previous(&self) -> bool { self.now().is_some() }
        #[zbus(property)]
        fn can_play(&self) -> bool { self.now().is_some() }
        #[zbus(property)]
        fn can_pause(&self) -> bool { self.now().is_some() }
        #[zbus(property)]
        fn can_seek(&self) -> bool { self.now().is_some_and(|s| s.length.is_some()) }
        #[zbus(property)]
        fn can_control(&self) -> bool { true }
    }

    pub(super) struct Controls(Connection);

    impl Controls {
        pub(super) fn new(p: Weak<Player>) -> zbus::Result<Controls> {
            let c = Self::on(Builder::session()?, p)?;
            // a second Commonty of this person has a name of its own
            if c.0.request_name("org.mpris.MediaPlayer2.commonty").is_err() {
                c.0.request_name(format!("org.mpris.MediaPlayer2.commonty.instance{}", std::process::id()))?;
            }
            Ok(c)
        }

        pub(super) fn on(at: Builder<'_>, p: Weak<Player>) -> zbus::Result<Controls> {
            at.serve_at(PATH, App)?.serve_at(PATH, Keys(p))?.build().map(Controls)
        }

        pub(super) fn show(&self, now: Option<Shown>) -> zbus::Result<()> {
            let (there, ms) = (now.is_some(), now.as_ref().map_or(0, |s| micro(s.ms)));
            let mut all: HashMap<&str, Value<'_>> = ["CanGoNext", "CanGoPrevious", "CanPlay", "CanPause"].map(|k| (k, Value::from(there))).into();
            all.insert("CanSeek", Value::from(now.as_ref().is_some_and(|s| s.length.is_some())));
            all.insert("PlaybackStatus", Value::from(status(now.as_ref())));
            all.insert("Metadata", Value::from(words(now)));
            self.0.emit_signal(None::<&str>, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", &(FACE, all, Vec::<&str>::new()))?;
            self.0.emit_signal(None::<&str>, PATH, FACE, "Seeked", &ms)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use commonty_music_core::entry::{Track, TrackRef};
        use commonty_music_play::{Error, FileHandle, Item, Library, LockedQueue, NullOutput, OutFormat, RangeSource};
        use std::sync::Arc;

        struct Wav(Arc<Vec<u8>>);
        impl FileHandle for Wav {
            fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> { Ok(self.0.clone()) }
        }
        struct Two(Arc<Vec<u8>>);
        impl Library for Two {
            fn item(&self, r: &TrackRef) -> Result<Item, Error> {
                let read = commonty_music_core::tags::read(&self.0[..]).unwrap();
                let mut track = Track::from_read(&r.id, "c", self.0.len() as u64, &read, 0);
                track.edited.title = Some(format!("Song {}", r.id));
                track.edited.artists = vec!["The Low Tide Choir".into()];
                Ok(Item { track_ref: r.clone(), track, original: Arc::new(Wav(self.0.clone())), small: None })
            }
        }

        // the two ends of one line, without a bus of the system's
        #[test]
        fn the_systems_keys_reach_the_player_and_it_says_what_plays_locked_too() {
            let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 1 });
            let p = Arc::new(Player::new(Box::new(out), 7).unwrap());
            let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
            let guid = zbus::Guid::generate();
            let weak = Arc::downgrade(&p);
            let server = std::thread::spawn(move || Controls::on(Builder::async_io_unix_stream(a).server(guid).unwrap().p2p(), weak).unwrap());
            let desk = Builder::async_io_unix_stream(b).p2p().build().unwrap();
            let c = server.join().unwrap();
            let keys = zbus::blocking::proxy::Builder::<zbus::blocking::Proxy>::new(&desk)
                .destination("org.mpris.MediaPlayer2.commonty").unwrap().path(PATH).unwrap().interface(FACE).unwrap()
                .cache_properties(zbus::proxy::CacheProperties::No).build().unwrap();
            let title = || keys.get_property::<HashMap<String, zbus::zvariant::OwnedValue>>("Metadata").unwrap().get("xesam:title").map(|t| String::try_from(t.try_clone().unwrap()).unwrap());
            assert_eq!((keys.get_property::<String>("PlaybackStatus").unwrap().as_str(), title()), ("Stopped", None));

            let lib = Two(Arc::new(super::super::tests::wav(8000, 8000 * 20)));
            p.set_queue(LockedQueue::build(&lib, &["a", "b"].map(|i| TrackRef::new("me", i))).unwrap(), 0).unwrap();
            clock.run_ms(200);
            assert_eq!((keys.get_property::<String>("PlaybackStatus").unwrap().as_str(), title().as_deref()), ("Playing", Some("Song a")));
            keys.call::<_, _, ()>("PlayPause", &()).unwrap();
            assert!(!p.status().playing);
            p.lock();
            let changes = keys.receive_signal("Seeked").unwrap();
            keys.call::<_, _, ()>("Next", &()).unwrap();
            keys.call::<_, _, ()>("Play", &()).unwrap();
            assert_eq!((p.status().at, p.status().playing, title().as_deref()), (1, true, Some("Song b")));
            // a place in the song before is not one in this
            keys.call::<_, _, ()>("SetPosition", &(ObjectPath::try_from(track(0)).unwrap(), 5_000_000i64)).unwrap();
            assert!(p.status().position_ms < 1000);
            keys.call::<_, _, ()>("SetPosition", &(ObjectPath::try_from(track(1)).unwrap(), 5_000_000i64)).unwrap();
            assert_eq!(keys.get_property::<i64>("Position").unwrap(), 5_000_000);
            c.show(shown(&p)).unwrap();
            assert_eq!(changes.into_iter().next().unwrap().body().deserialize::<i64>().unwrap(), 5_000_000);
            assert!(keys.call::<_, _, ()>("OpenUri", &"file:///x").is_err());
            p.lock_out();
            assert_eq!((keys.get_property::<String>("PlaybackStatus").unwrap().as_str(), title()), ("Stopped", None), "the queue gone, its songs' names are too");
        }
    }
}

#[cfg(windows)]
mod system {
    use super::{press, Shown};
    use commonty_music_play::Player;
    use std::sync::Weak;
    use windows::core::{Result, HSTRING};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
    };

    /// The system's own player, which plays nothing here: its controls are ours
    /// to fill, without a window
    pub(super) struct Controls {
        controls: SystemMediaTransportControls,
        _player: MediaPlayer,
    }

    impl Controls {
        pub(super) fn new(p: Weak<Player>) -> Result<Controls> {
            let player = MediaPlayer::new()?;
            player.CommandManager()?.SetIsEnabled(false)?;
            let controls = player.SystemMediaTransportControls()?;
            controls.SetIsPlayEnabled(true)?;
            controls.SetIsPauseEnabled(true)?;
            controls.SetIsNextEnabled(true)?;
            controls.SetIsPreviousEnabled(true)?;
            controls.ButtonPressed(&TypedEventHandler::<SystemMediaTransportControls, Pressed>::new(move |_, e| {
                if let Some(e) = e.as_ref() {
                    match e.Button()? {
                        Button::Play => press(&p, Player::play),
                        Button::Pause | Button::Stop => press(&p, |p| { p.pause(); Ok(()) }),
                        Button::Next => press(&p, Player::next),
                        Button::Previous => press(&p, Player::previous),
                        _ => {}
                    }
                }
                Ok(())
            }))?;
            Ok(Controls { controls, _player: player })
        }

        pub(super) fn show(&self, now: Option<Shown>) -> Result<()> {
            let d = self.controls.DisplayUpdater()?;
            self.controls.SetIsEnabled(now.is_some())?;
            let Some(s) = now else {
                d.ClearAll()?;
                self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
                return d.Update();
            };
            d.SetType(MediaPlaybackType::Music)?;
            let m = d.MusicProperties()?;
            m.SetTitle(&HSTRING::from(s.title))?;
            m.SetArtist(&HSTRING::from(s.artists.join(", ")))?;
            m.SetAlbumTitle(&HSTRING::from(s.album))?;
            d.Update()?;
            self.controls.SetPlaybackStatus(if s.playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// Silence, `frames` long
    pub(super) fn wav(rate: u32, frames: u32) -> Vec<u8> {
        let len = frames * 2;
        let mut v = b"RIFF".to_vec();
        v.extend((36 + len).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        for x in [1u16, 1] { v.extend(x.to_le_bytes()); }
        for x in [rate, rate * 2] { v.extend(x.to_le_bytes()); }
        for x in [2u16, 16] { v.extend(x.to_le_bytes()); }
        v.extend(b"data");
        v.extend(len.to_le_bytes());
        v.resize(v.len() + len as usize, 0);
        v
    }
}
