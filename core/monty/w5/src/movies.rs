//! Movies for Monty (monty.md, W5): the library's tabs as places, its
//! titles as the index. agent.md has no Movies request (nothing in the CLI
//! or the agent edge reaches Movies), so Movies publishes places, routines
//! and an index and no actions; that is a gap, not an omission (handoff).
use crate::standin::*;
use commonty_movies_core::library::{Kind, Library};

fn place(id: &str, title: &str, description: &str, say: &[&str], route: &[(&str, &str)], params: &[(&str, Param)]) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute { screen: "movies".into(), params: route.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() },
        params: params.iter().map(|(n, p)| (n.to_string(), p.clone())).collect(),
        needs: "movies".into(),
    }
}

pub fn manifest() -> Manifest {
    let point = |c: &str, t: &str| Step::Point { control: c.into(), text: t.into() };
    Manifest {
        app: "movies".into(),
        version: 1,
        places: vec![
            place("movies.all", "Movies & TV", "Your films and shows together, with what to continue watching", &["movies", "tv", "my library"], &[], &[]),
            place("movies.films", "Films", "Only your films", &["films", "movies only"], &[("tab", "films")], &[]),
            place("movies.shows", "Shows", "Only your shows and their episodes", &["shows", "tv shows", "series"], &[("tab", "shows")], &[]),
            place(
                "movies.title",
                "A film or show",
                "One film or show, to play it or pick its episode and subtitles",
                &["play", "watch"],
                &[("title", "$title")],
                &[("title", Param::Item("title".into()))],
            ),
        ],
        routines: vec![
            Routine {
                id: "movies.tour".into(),
                title: "Tour of Movies".into(),
                description: "A short tour of Movies: continue watching, the tabs and Import".into(),
                needs: "movies".into(),
                steps: vec![
                    Step::Go("movies.all".into()),
                    Step::Say("Your films and shows live here, with what you were watching at the top.".into()),
                    point("movies.tabs", "All, Films and Shows switch what you see."),
                    point("movies.import", "Import adds films and shows from this device."),
                    Step::End,
                ],
            },
            Routine {
                id: "movies.where-import".into(),
                title: "Where to import films".into(),
                description: "Points at where films and shows are added".into(),
                needs: "movies".into(),
                steps: vec![Step::Go("movies.all".into()), point("movies.import", "Import is here."), Step::Wait { control: "movies.import".into() }, Step::End],
            },
            Routine {
                id: "movies.where-subtitles".into(),
                title: "Where the subtitles are".into(),
                description: "Says where subtitles are chosen: while a film or episode plays".into(),
                needs: "movies".into(),
                steps: vec![
                    Step::Go("movies.all".into()),
                    Step::Say("Subtitles are chosen while something plays: open a film or an episode, then the subtitles button in the player.".into()),
                    Step::End,
                ],
            },
        ],
        controls: vec![
            Control { id: "movies.tabs".into(), place: "movies.all".into(), label: "All, Films, Shows".into() },
            Control { id: "movies.import".into(), place: "movies.all".into(), label: "Import".into() },
            Control { id: "movies.downloads".into(), place: "movies.all".into(), label: "Downloads".into() },
        ],
        actions: vec![],
        index_kinds: vec!["film".into(), "show".into()],
    }
}

/// Films and shows that have a file and are not in the Trash. The title and
/// year come from TMDB or from a file's name: other people's words, so
/// `foreign`. Never file bodies, never the file names of single videos
pub fn index(lib: &Library) -> Vec<IndexItem> {
    let mut out = Vec::new();
    for t in lib.titles() {
        if lib.videos_of(&t.id).next().is_none() {
            continue;
        }
        let (kind, description) = match t.kind {
            Kind::Film => ("film", match t.year {
                Some(y) => format!("Film, {y}"),
                None => "Film".to_string(),
            }),
            Kind::Show => {
                let n = lib.seasons(&t.id).len();
                ("show", format!("Show, {n} season{}", if n == 1 { "" } else { "s" }))
            }
        };
        out.push(IndexItem {
            id: format!("title:{}", t.id),
            kind: kind.into(),
            title: t.name.clone(),
            description,
            place: "movies.title".into(),
            origin: Origin::Foreign,
            updated: t.added,
        });
    }
    out
}

/// The screen's state: the tab and how much there is. The titles on screen
/// are `foreign` text in their names, so they go in `visible` as refs only
pub fn state(tab: &str, lib: &Library, visible: &[String]) -> AppState {
    let place = match tab {
        "films" => "movies.films",
        "shows" => "movies.shows",
        _ => "movies.all",
    };
    let films = lib.films().len();
    let shows = lib.shows().len();
    let refs = visible
        .iter()
        .filter_map(|id| lib.titles.get(id).filter(|t| t.trashed.is_none()))
        .map(|t| ItemRef { id: format!("title:{}", t.id), kind: if t.kind == Kind::Film { "film" } else { "show" }.into(), title: t.name.clone() })
        .collect();
    AppState {
        app: "movies".into(),
        place: place.into(),
        title: "Movies & TV".into(),
        summary: format!("Movies & TV, {tab}, {films} film{}, {shows} show{}", if films == 1 { "" } else { "s" }, if shows == 1 { "" } else { "s" }),
        selection: vec![],
        visible: refs,
        fields: vec![Field { name: "tab".into(), value: tab.into(), origin: Origin::App, share: Share::Decide }],
    }
    .capped()
}

fn p(target: &'static str, text: &'static str) -> Phrasing {
    Phrasing { target, text }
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
