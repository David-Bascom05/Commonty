//! State and index builders: what each app's screens hand to Monty.
//!
//! Pure functions over small plain inputs, so the services call them from
//! their screens with what they already hold, and the tests run here with no
//! screen. Passwords has none: it returns no state and no items.
//!
//! Fields carry the schema's origin and share; the core normalises them again
//! (`AppState::normalize`), so a wrong claim here is overwritten, never trusted.

use commonty_monty_api::state::cut;
use commonty_monty_api::{AppState, Field, IndexItem, ItemRef, Manifest, Origin};

fn field(m: &Manifest, name: &str, value: &str) -> Option<Field> {
    let spec = m.state.fields.iter().find(|f| f.name == name)?;
    Some(Field {
        name: name.into(),
        value: cut(value, 300),
        origin: spec.origin,
        share: spec.share,
    })
}

fn base(m: &Manifest, place: &str, summary: String, fields: Vec<Option<Field>>) -> AppState {
    let title = m
        .place(place)
        .map(|p| p.title.clone())
        .unwrap_or_else(|| m.app.clone());
    AppState {
        app: m.app.clone(),
        place: place.into(),
        title,
        summary: cut(&summary, 600),
        selection: vec![],
        visible: vec![],
        fields: fields.into_iter().flatten().collect(),
        control_in_focus: None,
    }
}

/// What Music knows about its screen.
pub struct MusicScreen<'a> {
    pub place: &'a str,
    pub now_playing: Option<&'a str>,
    pub queue_length: usize,
    pub output: &'a str,
    pub library: &'a str,
    /// What the list on screen shows: (id, kind, title), at most the cap.
    pub visible: Vec<(String, String, String)>,
}

pub fn music_state(s: &MusicScreen) -> AppState {
    let m = crate::music::manifest();
    let playing = match s.now_playing {
        Some(_) => format!("playing, {} in the queue", s.queue_length),
        None => "nothing playing".to_string(),
    };
    let mut st = base(
        &m,
        s.place,
        format!("Music, {}, {playing}, output {}", s.place, s.output),
        vec![
            s.now_playing.and_then(|n| field(&m, "now-playing", n)),
            field(&m, "queue-length", &s.queue_length.to_string()),
            field(&m, "output", s.output),
            field(&m, "library-name", s.library),
        ],
    );
    st.visible = s
        .visible
        .iter()
        .take(20)
        .map(|(id, kind, title)| ItemRef {
            id: id.clone(),
            kind: kind.clone(),
            title: cut(title, 120),
            // Tags and catalogues wrote these titles.
            origin: Origin::Foreign,
        })
        .collect();
    st
}

/// Dictation shares the tool's state, never what was said.
pub struct DictationScreen<'a> {
    pub place: &'a str,
    pub mode: &'a str,
    pub language: &'a str,
    pub model: &'a str,
    pub listening: bool,
}

pub fn dictation_state(s: &DictationScreen) -> AppState {
    let m = crate::dictation::manifest();
    base(
        &m,
        s.place,
        format!(
            "Dictation, {}, {}, mode {}, language {}",
            s.place,
            if s.listening { "listening" } else { "idle" },
            s.mode,
            s.language
        ),
        vec![
            field(&m, "mode", s.mode),
            field(&m, "language", s.language),
            field(&m, "model", s.model),
        ],
    )
}

pub struct AiScreen<'a> {
    pub place: &'a str,
    /// A model wrote this title from what was said: foreign.
    pub chat_title: Option<&'a str>,
    pub route: &'a str,
    pub model: &'a str,
}

pub fn ai_state(s: &AiScreen) -> AppState {
    let m = crate::ai::manifest();
    base(
        &m,
        s.place,
        format!("AI, {}, route {}", s.place, s.route),
        vec![
            s.chat_title.and_then(|t| field(&m, "chat-title", t)),
            field(&m, "route", s.route),
            field(&m, "model", s.model),
        ],
    )
}

fn item(
    app: &str,
    kind: &str,
    id: &str,
    title: &str,
    desc: &str,
    place: &str,
    origin: Origin,
) -> IndexItem {
    IndexItem {
        id: format!("{app}:{id}"),
        kind: kind.into(),
        title: cut(title, 120),
        description: cut(desc, 200),
        place: place.into(),
        origin,
        updated: 0,
    }
}

/// An album: its title, the artist and the year, as the library holds them.
pub fn album_item(id: &str, title: &str, artist: &str, year: Option<u32>) -> IndexItem {
    let d = match year {
        Some(y) => format!("{artist}, {y}"),
        None => artist.to_string(),
    };
    item(
        "music",
        "album",
        id,
        title,
        &d,
        "music.library",
        Origin::Foreign,
    )
}

pub fn artist_item(id: &str, name: &str, albums: usize) -> IndexItem {
    item(
        "music",
        "artist",
        id,
        name,
        &format!("{albums} albums"),
        "music.artists",
        Origin::Foreign,
    )
}

pub fn playlist_item(id: &str, name: &str, songs: usize) -> IndexItem {
    item(
        "music",
        "playlist",
        id,
        name,
        &format!("{songs} songs"),
        "music.playlists",
        Origin::Member,
    )
}

pub fn chat_item(id: &str, title: &str) -> IndexItem {
    item("ai", "chat", id, title, "", "ai.chats", Origin::Foreign)
}

pub fn dictation_item(id: &str, title: &str, meeting: bool) -> IndexItem {
    if meeting {
        item(
            "dictation",
            "meeting",
            id,
            title,
            "Meeting notes",
            "dictation.meetings",
            Origin::Foreign,
        )
    } else {
        item(
            "dictation",
            "dictation",
            id,
            title,
            "",
            "dictation.library",
            Origin::Member,
        )
    }
}
