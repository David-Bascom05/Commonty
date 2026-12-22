//! Music (docs/design/music.md, The screens): places, controls, state, index.
//! Actions (play, pause, queue) are W8's second pull request.

use crate::build::*;
use crate::{Expect, Phrasing};
use commonty_monty_api::{Effect, Manifest, Origin, Param, ParamType, Share};

pub fn manifest() -> Manifest {
    Manifest {
        app: "music".to_string(),
        version: 1,
        places: vec![
            place("music.home", "Music", "Continue the queue, recently played and added, playlists, most played", &["music"], "music/home"),
            place("music.library", "Music library", "Albums, artists, songs and genres across the libraries you read", &["my music", "my albums"], "music/library"),
            place("music.artists", "Artists", "Every artist in the library", &["bands", "singers"], "music/library/artists"),
            place("music.songs", "Songs", "Every song as a list", &["tracks"], "music/library/songs"),
            place("music.genres", "Genres", "The library by genre", &["styles"], "music/library/genres"),
            place("music.playlists", "Playlists", "Your playlists and imported playlists", &["mixes"], "music/playlists"),
            place("music.podcasts", "Podcasts", "Subscribed shows and new episodes", &["shows", "episodes"], "music/podcasts"),
            place("music.radio", "Radio", "Internet radio stations", &["stations"], "music/radio"),
            place("music.discover", "Discover", "Catalogues to find new music", &["find new music"], "music/discover"),
            place("music.import", "Import music", "Bring in music files or a playlist from another service", &["add music", "upload songs"], "music/import"),
            place("music.now-playing", "Now playing", "The cover, lyrics, queue and outputs", &["queue", "lyrics", "speakers"], "music/now-playing"),
            place("music.settings", "Settings, Music", "Quality on data, downloads and cache, look-ups, history, the Subsonic server and sharing rights", &["music settings", "subsonic"], "music/settings"),
        ],
        controls: vec![
            control("music.import-button", "music.home", "Import"),
            control("music.outputs-button", "music.now-playing", "Outputs"),
            control("music.subsonic-switch", "music.settings", "Subsonic server"),
        ],
        routines: vec![
            routine("music.import-tour", "Bring in your music", "Show where to import music files and playlists", vec![
                    go("music.home"),
                    point("music.import-button", "Import is here"),
                    go("music.import"),
                    say("Choose a folder of music files, or a playlist to bring over."),
                ]),
            routine("music.cast-tour", "Play on a speaker", "Show where to pick the speaker or cast target for what is playing", vec![
                    go("music.now-playing"),
                    point("music.outputs-button", "Choose the speaker here"),
                    say("Pick the speaker or room here."),
                ]),
            routine("music.subsonic-setup", "Use a Subsonic app with Commonty", "Show how to switch on the in-app Subsonic server for other music apps", vec![
                    go("music.settings"),
                    point("music.subsonic-switch", "Switch this on"),
                    say("Switch it on, then paste the address into the other app."),
                ]),
        ],
        actions: vec![
            action("music.play", "Play", "Play an album, playlist, podcast or station from the library", vec![item("what", "album")], Effect::Change, "music.play"),
            action("music.pause", "Pause", "Pause what is playing", vec![], Effect::Change, "music.pause"),
            action("music.resume", "Resume", "Carry on playing", vec![], Effect::Change, "music.resume"),
            action("music.next", "Next song", "Skip to the next song in the queue", vec![], Effect::Change, "music.next"),
            action("music.previous", "Previous song", "Go back to the previous song", vec![], Effect::Change, "music.previous"),
            action("music.queue-add", "Add to queue", "Add an album or playlist to the end of the queue", vec![item("what", "album")], Effect::Change, "music.queue"),
            action("music.volume", "Set volume", "Set the volume from 0 to 100", vec![Param::new("level", ParamType::Int { lo: 0, hi: 100 })], Effect::Change, "music.volume"),
        ],
        index: index(&["album", "artist", "playlist", "podcast", "station"], true),
        state: state(&[
            ("now-playing", Origin::Foreign, Share::Decide),
            ("queue-length", Origin::App, Share::Handoff),
            ("output", Origin::App, Share::Decide),
            ("library-name", Origin::Member, Share::Decide),
        ]),
    }
}

pub fn phrasings() -> &'static [Phrasing] {
    use Expect::*;
    &[
        Phrasing {
            text: "open music",
            expect: Go("music.home"),
        },
        Phrasing {
            text: "show me my albums",
            expect: Go("music.library"),
        },
        Phrasing {
            text: "show all my songs",
            expect: Go("music.songs"),
        },
        Phrasing {
            text: "browse by genre",
            expect: Go("music.genres"),
        },
        Phrasing {
            text: "help me find new music",
            expect: Go("music.discover"),
        },
        Phrasing {
            text: "list every artist",
            expect: Go("music.artists"),
        },
        Phrasing {
            text: "go to my playlists",
            expect: Go("music.playlists"),
        },
        Phrasing {
            text: "my podcast episodes",
            expect: Go("music.podcasts"),
        },
        Phrasing {
            text: "internet radio",
            expect: Go("music.radio"),
        },
        Phrasing {
            text: "show the lyrics",
            expect: Go("music.now-playing"),
        },
        Phrasing {
            text: "what is in my queue",
            expect: Go("music.now-playing"),
        },
        Phrasing {
            text: "music settings",
            expect: Go("music.settings"),
        },
        Phrasing {
            text: "how do I add my mp3s",
            expect: Run("music.import-tour"),
        },
        Phrasing {
            text: "play this on the kitchen speaker",
            expect: Run("music.cast-tour"),
        },
        Phrasing {
            text: "connect a subsonic app",
            expect: Run("music.subsonic-setup"),
        },
        Phrasing {
            text: "pause the music",
            expect: Do("music.pause"),
        },
        Phrasing {
            text: "carry on playing",
            expect: Do("music.resume"),
        },
        Phrasing {
            text: "skip this song",
            expect: Do("music.next"),
        },
        Phrasing {
            text: "go back a song",
            expect: Do("music.previous"),
        },
        Phrasing {
            text: "play the white album",
            expect: Do("music.play"),
        },
        Phrasing {
            text: "add this album to the queue",
            expect: Do("music.queue-add"),
        },
        Phrasing {
            text: "turn the volume down to 20",
            expect: Do("music.volume"),
        },
        Phrasing {
            text: "who played drums on this album",
            expect: Hand,
        },
    ]
}
