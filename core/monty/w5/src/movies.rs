//! Movies for Monty (monty.md, W5): the library's tabs as places, its
//! titles as the index. agent.md has no Movies request (nothing in the CLI
//! or the agent edge reaches Movies), so Movies publishes places, routines
//! and an index and no actions; that is a gap, not an omission.
use crate::phrasings::{p, Phrasing};
use crate::{control, item, place};
use commonty_monty_api::manifest::{Manifest, Routine, Step, WaitEvent};
use commonty_monty_api::state::{AppState, Field, FieldSpec, ItemRef, Origin, Share, StateSchema};
use commonty_monty_api::{IndexItem, IndexProvider, IndexSpec, MontyApp};
use commonty_movies_core::library::{Kind, Library};

pub fn manifest() -> Manifest {
    let go = |p: &str| Step::Go { place: p.into(), params: Default::default() };
    let point = |c: &str, t: &str| Step::Point { control: c.into(), text: t.into() };
    let routine = |id: &str, title: &str, description: &str, steps: Vec<Step>| Routine {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params: vec![],
        needs_service: Some("movies".into()),
        needs_place: None,
        steps,
    };
    Manifest {
        app: "movies".into(),
        version: 1,
        places: vec![
            place("movies.all", "Movies & TV", "Your films and shows together, with what to continue watching", &["movies", "tv", "my library"], "movies/all", vec![], "movies"),
            place("movies.films", "Films", "Only your films", &["films", "movies only"], "movies/films", vec![], "movies"),
            place("movies.shows", "Shows", "Only your shows and their episodes", &["shows", "tv shows", "series"], "movies/shows", vec![], "movies"),
            place(
                "movies.title",
                "A film or show",
                "One film or show, to play it or pick its episode and subtitles",
                &["play", "watch"],
                "movies/title",
                vec![item("title", "title")],
                "movies",
            ),
        ],
        controls: vec![
            control("movies.tabs", "movies.all", "All, Films, Shows"),
            control("movies.import", "movies.all", "Import"),
            control("movies.downloads", "movies.all", "Downloads"),
        ],
        actions: vec![],
        routines: vec![
            routine(
                "movies.tour",
                "Tour of Movies",
                "A short tour of Movies: continue watching, the tabs and Import",
                vec![
                    go("movies.all"),
                    Step::Say { text: "Your films and shows live here, with what you were watching at the top.".into() },
                    point("movies.tabs", "All, Films and Shows switch what you see."),
                    point("movies.import", "Import adds films and shows from this device."),
                    Step::End,
                ],
            ),
            routine(
                "movies.where-import",
                "Where to import films",
                "Points at where films and shows are added",
                vec![go("movies.all"), point("movies.import", "Import is here."), Step::Wait { event: WaitEvent::Clicked { control: "movies.import".into() }, timeout_secs: 60 }, Step::End],
            ),
            routine(
                "movies.where-subtitles",
                "Where the subtitles are",
                "Says where subtitles are chosen: while a film or episode plays",
                vec![
                    go("movies.all"),
                    Step::Say { text: "Subtitles are chosen while something plays: open a film or an episode, then the subtitles button in the player.".into() },
                    Step::End,
                ],
            ),
        ],
        // titles come from TMDB or a file's name: other people's words
        index: IndexSpec { kinds: vec!["film".into(), "show".into()], default_on: true },
        state: StateSchema { shares: true, fields: vec![FieldSpec { name: "tab".into(), origin: Origin::App, share: Share::Decide }] },
    }
}

/// The Movies screen as Monty sees it. `visible` are title ids
pub struct Movies {
    pub lib: Library,
    pub tab: String,
    pub visible: Vec<String>,
}

impl IndexProvider for Movies {
    /// Films and shows that have a file and are not in the Trash. The title
    /// and year come from TMDB or from a file's name: `foreign`. Never file
    /// bodies, never the names of single videos
    fn items(&self, _space: &str) -> Vec<IndexItem> {
        let lib = &self.lib;
        let mut out = Vec::new();
        for t in lib.titles() {
            if lib.videos_of(&t.id).next().is_none() {
                continue;
            }
            let (kind, description) = match t.kind {
                Kind::Film => ("film", t.year.map_or("Film".to_string(), |y| format!("Film, {y}"))),
                Kind::Show => {
                    let n = lib.seasons(&t.id).len();
                    ("show", format!("Show, {n} season{}", if n == 1 { "" } else { "s" }))
                }
            };
            out.push(IndexItem {
                id: format!("movies:title:{}", t.id),
                kind: kind.into(),
                title: t.name.clone(),
                description,
                place: "movies.title".into(),
                origin: Origin::Foreign,
                updated: t.added.max(0) as u64,
            });
        }
        out
    }
}

impl MontyApp for Movies {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn state(&self) -> Option<AppState> {
        let lib = &self.lib;
        let place = match self.tab.as_str() {
            "films" => "movies.films",
            "shows" => "movies.shows",
            _ => "movies.all",
        };
        let (films, shows) = (lib.films().len(), lib.shows().len());
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let visible = self
            .visible
            .iter()
            .filter_map(|id| lib.titles.get(id).filter(|t| t.trashed.is_none()))
            .map(|t| ItemRef { id: format!("movies:title:{}", t.id), kind: if t.kind == Kind::Film { "film" } else { "show" }.into(), title: t.name.clone(), origin: Origin::Foreign })
            .collect();
        Some(AppState {
            app: "movies".into(),
            place: place.into(),
            title: "Movies & TV".into(),
            summary: format!("Movies & TV, {}, {films} film{}, {shows} show{}", self.tab, s(films), s(shows)),
            selection: vec![],
            visible,
            fields: vec![Field { name: "tab".into(), value: self.tab.clone(), origin: Origin::App, share: Share::Decide }],
            control_in_focus: None,
        })
    }

    fn index(&self) -> Option<&dyn IndexProvider> {
        Some(self)
    }
}

pub fn phrasings() -> Vec<Phrasing> {
    vec![
        p("movies.all", "open movies"), p("movies.all", "take me to my library"), p("movies.all", "movies and tv"),
        p("movies.all", "what was I watching"), p("movies.all", "go to movies"),
        p("movies.films", "show only films"), p("movies.films", "just the films"), p("movies.films", "my movie collection"),
        p("movies.films", "films tab"), p("movies.films", "list the films"),
        p("movies.shows", "show only tv shows"), p("movies.shows", "my series"), p("movies.shows", "shows tab"),
        p("movies.shows", "the shows I am watching"), p("movies.shows", "tv shows"),
        p("movies.title", "play the godfather"), p("movies.title", "open Severance"), p("movies.title", "watch that film with the heist"),
        p("movies.title", "go to season two of the bear"), p("movies.title", "put on alien"),
        p("movies.tour", "show me around movies"), p("movies.tour", "tour of movies"), p("movies.tour", "how does movies work"),
        p("movies.tour", "what can I do here in movies"), p("movies.tour", "explain this page"),
        p("movies.where-import", "where do I import films"), p("movies.where-import", "how do I add a movie"), p("movies.where-import", "where is the import button in movies"),
        p("movies.where-import", "point at import"), p("movies.where-import", "add shows to the library"),
        p("movies.where-subtitles", "where do I turn on subtitles"), p("movies.where-subtitles", "how do I get subtitles"), p("movies.where-subtitles", "subtitles"),
        p("movies.where-subtitles", "captions for the film"), p("movies.where-subtitles", "change the subtitle language"),
    ]
}
