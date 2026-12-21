//! Photos for Monty (monty.md, W5): the views and settings as places, the
//! albums as the index, the program requests of agent.md as actions.
//! Hidden photos are never in the state or the index, and the Hidden view
//! has no items in its state at all (photos.md, Browsing).
use crate::standin::*;
use commonty_photos_core::library::{Item, Library};

fn place(id: &str, title: &str, description: &str, say: &[&str], screen: &str, route: &[(&str, &str)], params: &[(&str, Param)]) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute { screen: screen.into(), params: route.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() },
        params: params.iter().map(|(n, p)| (n.to_string(), p.clone())).collect(),
        needs: "photos".into(),
    }
}

fn action(id: &str, title: &str, description: &str, params: &[(&str, Param)], effect: Effect, undo: Option<&str>) -> Action {
    Action {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params: params.iter().map(|(n, p)| (n.to_string(), p.clone())).collect(),
        effect,
        request: id.into(),
        undo: undo.map(str::to_string),
    }
}

fn view(id: &str, title: &str, description: &str, say: &[&str], v: &str) -> Place {
    place(id, title, description, say, "photos", &[("view", v)], &[])
}

pub fn manifest() -> Manifest {
    let step = |c: &str, t: &str| Step::Point { control: c.into(), text: t.into() };
    Manifest {
        app: "photos".into(),
        version: 1,
        places: vec![
            view("photos.timeline", "Photos", "Every photo and video by the date it was taken, newest first", &["photos", "pictures", "my photos", "timeline"], "timeline"),
            view("photos.favourites", "Favourites", "The photos and videos you starred", &["favorites", "starred photos"], "favourites"),
            place("photos.all-albums", "Albums", "Your albums, to open one or start a new one", &["albums", "photo albums"], "photoAlbums", &[], &[]),
            place(
                "photos.album",
                "An album",
                "The photos and videos of one album, and who it is shared with",
                &["open album", "the album"],
                "photoShared",
                &[("album", "$album")],
                &[("album", Param::Item("album".into()))],
            ),
            view("photos.map", "Map", "Your photos on a map, by where they were taken", &["photo map", "where was this taken"], "map"),
            view("photos.hidden", "Hidden", "Photos you hid, opened only after this device's own check", &["hidden photos", "private photos"], "hidden"),
            view("photos.trash-view", "Trash", "Photos you deleted, kept for a while, to restore or empty", &["bin", "deleted photos", "recycle bin"], "trash"),
            view("photos.import", "Import", "Add photos and videos from this device, a folder or Google Takeout", &["import photos", "add photos", "upload photos"], "import"),
            view("photos.backup", "Backup and Trash", "Whether this device's photos are backed up, and how long the Trash keeps photos", &["backup status", "photo backup", "backup settings"], "settings"),
        ],
        routines: vec![
            Routine {
                id: "photos.tour".into(),
                title: "Tour of Photos".into(),
                description: "A short tour of Photos: the timeline, albums, Trash and where to import".into(),
                needs: "photos".into(),
                steps: vec![
                    Step::Go("photos.timeline".into()),
                    Step::Say("This is your timeline: every photo and video, newest first.".into()),
                    step("photos.nav", "Albums, Map, Hidden and Trash are here."),
                    step("photos.import-tab", "Import adds more from this device."),
                    Step::End,
                ],
            },
            Routine {
                id: "photos.where-import".into(),
                title: "Where to import photos".into(),
                description: "Points at where photos and videos are added".into(),
                needs: "photos".into(),
                steps: vec![Step::Go("photos.timeline".into()), step("photos.import-tab", "Import is here."), Step::Wait { control: "photos.import-tab".into() }, Step::End],
            },
            Routine {
                id: "photos.backup-check".into(),
                title: "Is my backup working".into(),
                description: "Shows where Photos says whether this device's photos are backed up".into(),
                needs: "photos".into(),
                steps: vec![Step::Go("photos.backup".into()), step("photos.backup-panel", "The backup's state is here."), Step::End],
            },
        ],
        controls: vec![
            Control { id: "photos.nav".into(), place: "photos.timeline".into(), label: "The Photos sidebar".into() },
            Control { id: "photos.import-tab".into(), place: "photos.timeline".into(), label: "Import".into() },
            Control { id: "photos.backup-panel".into(), place: "photos.backup".into(), label: "Backup".into() },
            Control { id: "photos.empty-trash".into(), place: "photos.trash-view".into(), label: "Empty Trash".into() },
        ],
        actions: vec![
            action("photos.list", "List photos", "List photos and videos of a view or an album, by date, place or words", &[("text", Param::Text(200)), ("limit", Param::Int(1, 200))], Effect::Read, None),
            action("photos.albums", "List albums", "List the albums with how many photos each holds", &[], Effect::Read, None),
            action("photos.albumAdd", "Add to an album", "Add the chosen photos to an album", &[("album", Param::Item("album".into())), ("ids", Param::Item("photo".into()))], Effect::Change, Some("photos.albumRemove")),
            action("photos.albumRemove", "Remove from an album", "Take the chosen photos out of an album; they stay in Photos", &[("album", Param::Item("album".into())), ("ids", Param::Item("photo".into()))], Effect::Change, Some("photos.albumAdd")),
            // agent.md: asks every time. Its undo is Restore in the Trash view,
            // which is not an agent request, so no undo is published
            action("photos.trash", "Move to Trash", "Move the chosen photos to the Trash, where they stay until it is emptied", &[("ids", Param::Item("photo".into()))], Effect::Risky, None),
        ],
        index_kinds: vec!["album".into()],
    }
}

/// `YYYY-MM-DD` of a unix time (UTC; the index shows a range, not an instant)
pub fn day(t: i64) -> String {
    let z = t.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn shown(i: &Item) -> bool {
    !i.hidden && i.trashed.is_none()
}

/// Albums, as `{ name, date range }`. An album's photos that are hidden or
/// in the Trash do not count and do not set its range
pub fn index(lib: &Library) -> Vec<IndexItem> {
    let mut out = Vec::new();
    for (id, a) in &lib.albums {
        let mut n = 0u64;
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        for k in &a.items {
            if let Some(it) = lib.get(k).filter(|i| shown(i)) {
                n += 1;
                lo = lo.min(it.taken);
                hi = hi.max(it.taken);
            }
        }
        let description = if n == 0 {
            "An empty album".to_string()
        } else if day(lo) == day(hi) {
            format!("{n} photo{}, {}", if n == 1 { "" } else { "s" }, day(lo))
        } else {
            format!("{n} photos, {} to {}", day(lo), day(hi))
        };
        out.push(IndexItem {
            id: format!("album:{id}"),
            kind: "album".into(),
            title: a.name.clone(),
            description,
            place: "photos.album".into(),
            origin: Origin::Member,
            updated: a.created,
        });
    }
    out
}

/// The view's name as the screen has it
pub fn place_of(view: &str) -> &'static str {
    match view {
        "favourites" => "photos.favourites",
        "map" => "photos.map",
        "hidden" => "photos.hidden",
        "trash" => "photos.trash-view",
        "import" => "photos.import",
        "settings" => "photos.backup",
        _ => "photos.timeline",
    }
}

/// What a Photos screen says about itself. In Hidden, nothing about any
/// photo: not a count, not a title (Threats, 9 in spirit: a locked place)
pub fn state(view: &str, lib: &Library, selected: &[String], visible: &[String], backup: &str) -> AppState {
    let place = place_of(view);
    let on_screen = view != "hidden";
    let counted = lib.items.values().filter(|i| shown(i)).count();
    let trashed = lib.items.values().filter(|i| i.trashed.is_some()).count();
    let to_ref = |k: &String| -> Option<ItemRef> {
        let i = lib.items.get(k)?;
        // an id the screen names that is hidden is not shared either
        (on_screen && !i.hidden).then(|| ItemRef { id: format!("photo:{k}"), kind: if i.media == 1 { "video" } else { "photo" }.into(), title: i.name.clone() })
    };
    let summary = if on_screen {
        format!("Photos, {view}, {counted} photos and videos, {trashed} in the Trash, {} selected", selected.len())
    } else {
        "Photos, Hidden".to_string()
    };
    let mut fields = vec![Field { name: "view".into(), value: view.into(), origin: Origin::App, share: Share::Decide }];
    if !backup.is_empty() {
        fields.push(Field { name: "backup".into(), value: backup.into(), origin: Origin::App, share: Share::Decide });
    }
    AppState {
        app: "photos".into(),
        place: place.into(),
        title: "Photos".into(),
        summary,
        selection: selected.iter().filter_map(to_ref).collect(),
        visible: visible.iter().filter_map(to_ref).collect(),
        fields,
    }
    .capped()
}

fn p(target: &'static str, text: &'static str) -> Phrasing {
    Phrasing { target, text }
}

pub fn phrasings() -> Vec<Phrasing> {
    vec![
        p("photos.timeline", "open photos"), p("photos.timeline", "show my pictures"), p("photos.timeline", "go to my photos"),
        p("photos.timeline", "take me to the timeline"), p("photos.timeline", "photos"), p("photos.timeline", "my latest photos"),
        p("photos.favourites", "show my favourites"), p("photos.favourites", "the photos I starred"), p("photos.favourites", "favorites"),
        p("photos.favourites", "open favourite photos"), p("photos.favourites", "my starred pictures"),
        p("photos.all-albums", "show my albums"), p("photos.all-albums", "open albums"), p("photos.all-albums", "photo albums"),
        p("photos.all-albums", "where are my albums"), p("photos.all-albums", "albums"),
        p("photos.album", "open the holiday album"), p("photos.album", "go to the Lisbon 2026 album"), p("photos.album", "show me the wedding album"),
        p("photos.album", "that album of the kids"), p("photos.album", "album summer trip"),
        p("photos.map", "show my photos on a map"), p("photos.map", "where were my photos taken"), p("photos.map", "open the map"),
        p("photos.map", "photo map"), p("photos.map", "map of my pictures"),
        p("photos.hidden", "open hidden photos"), p("photos.hidden", "show my private photos"), p("photos.hidden", "hidden"),
        p("photos.hidden", "go to the hidden folder in photos"), p("photos.hidden", "the photos I hid"),
        p("photos.trash-view", "open the photo trash"), p("photos.trash-view", "show deleted photos"), p("photos.trash-view", "I deleted a photo by mistake"),
        p("photos.trash-view", "photos bin"), p("photos.trash-view", "restore a photo"),
        p("photos.import", "import photos"), p("photos.import", "add photos from my phone"), p("photos.import", "upload pictures"),
        p("photos.import", "bring in my google takeout"), p("photos.import", "add photos"),
        p("photos.backup", "is my photo backup working"), p("photos.backup", "photo backup settings"), p("photos.backup", "are my photos backed up"),
        p("photos.backup", "how long does the trash keep photos"), p("photos.backup", "backup status"),
        p("photos.tour", "show me around photos"), p("photos.tour", "tour of photos"), p("photos.tour", "how does photos work"),
        p("photos.tour", "what can I do on this page"), p("photos.tour", "explain photos"),
        p("photos.where-import", "where do I import photos"), p("photos.where-import", "where is the import button"), p("photos.where-import", "show me where to add photos"),
        p("photos.where-import", "point at import"), p("photos.where-import", "how do I get my pictures in"),
        p("photos.backup-check", "is my backup okay"), p("photos.backup-check", "check the photo backup"), p("photos.backup-check", "show me the backup state"),
        p("photos.backup-check", "did my photos back up"), p("photos.backup-check", "where do I see the backup"),
        p("photos.list", "list my photos from last summer"), p("photos.list", "what photos do I have of the beach"), p("photos.list", "list my videos"),
        p("photos.list", "photos from 2025"), p("photos.list", "find pictures of the dog"),
        p("photos.albums", "list my albums with counts"), p("photos.albums", "how many albums do I have"), p("photos.albums", "what are my albums called"),
        p("photos.albums", "list albums"), p("photos.albums", "how many photos are in each album"),
        p("photos.albumAdd", "add these to the holiday album"), p("photos.albumAdd", "put the selected photos in Lisbon"), p("photos.albumAdd", "add this photo to favourites album"),
        p("photos.albumAdd", "move these three into the wedding album"), p("photos.albumAdd", "album add"),
        p("photos.albumRemove", "take these out of the holiday album"), p("photos.albumRemove", "remove the selected from this album"), p("photos.albumRemove", "remove this photo from the album"),
        p("photos.albumRemove", "not in the wedding album"), p("photos.albumRemove", "album remove"),
        p("photos.trash", "delete these photos"), p("photos.trash", "trash the selected photos"), p("photos.trash", "move this picture to the trash"),
        p("photos.trash", "get rid of these"), p("photos.trash", "delete this photo"),
    ]
}
