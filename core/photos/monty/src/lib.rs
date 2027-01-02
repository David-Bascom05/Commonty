//! Photos for Monty (monty.md, W5): the views and settings as places, the
//! albums as the index, the program requests of agent.md as actions.
//! Hidden photos are never in the state or the index, and the Hidden view
//! shares no photo, count or title (photos.md, Browsing).
pub mod editor;

use commonty_monty_api::phrasings::{p, Phrasing};
use commonty_monty_api::rows::{action, control, item, place};
use commonty_monty_api::manifest::{Effect, Manifest, Param, ParamType, Routine, Step, WaitEvent};
use commonty_monty_api::state::{AppState, Field, FieldSpec, ItemRef, Origin, Share, StateSchema};
use commonty_monty_api::{IndexItem, IndexProvider, IndexSpec, MontyApp};
use commonty_photos_core::library::{Item, Library};

pub fn manifest() -> Manifest {
    let view = |id: &str, title: &str, description: &str, say: &[&str], screen: &str| place(id, title, description, say, screen, vec![], "photos");
    let go = |p: &str| Step::Go { place: p.into(), params: Default::default() };
    let point = |c: &str, t: &str| Step::Point { control: c.into(), text: t.into() };
    let ids = || item("ids", "photo");
    Manifest {
        app: "photos".into(),
        version: 1,
        places: vec![
            view("photos.timeline", "Photos", "Every photo and video by the date it was taken, newest first", &["photos", "pictures", "my photos", "timeline"], "photos/timeline"),
            view("photos.favourites", "Favourites", "The photos and videos you starred", &["favorites", "starred photos"], "photos/favourites"),
            view("photos.albums", "Albums", "Your albums, to open one or start a new one", &["albums", "photo albums"], "photos/albums"),
            place(
                "photos.album",
                "An album",
                "The photos and videos of one album, and who it is shared with",
                &["open album", "the album"],
                "photos/album",
                vec![item("album", "album")],
                "photos",
            ),
            view("photos.collages", "Collages", "Your collages, to open one or make a new one", &["collages", "photo collages"], "photos/collages"),
            view("photos.archived", "Archive", "The photos you took out of the timeline and kept", &["archived photos", "archive"], "photos/archive"),
            view("photos.clean", "Clean up", "Copies, series of one moment, blurred photos, clutter and large videos, to keep the best and let the rest go", &["clean up", "duplicates", "similar photos", "free up space"], "photos/clean"),
            view("photos.map", "Map", "Your photos on a map, by where they were taken", &["photo map", "where was this taken"], "photos/map"),
            view("photos.hidden", "Hidden", "Photos you hid, opened only after this device's own check", &["hidden photos", "private photos"], "photos/hidden"),
            view("photos.trash", "Trash", "Photos you deleted, kept for a while, to restore or empty", &["bin", "deleted photos", "recycle bin"], "photos/trash"),
            view("photos.import", "Import", "Add photos and videos from this device, a folder or Google Takeout", &["import photos", "add photos", "upload photos"], "photos/import"),
            view("photos.backup", "Photo backup", "Whether this device's photos are backed up", &["backup status", "photo backup", "backup settings"], "photos/backup"),
        ],
        controls: vec![
            control("photos.nav", "photos.timeline", "The Photos sidebar"),
            control("photos.import-tab", "photos.timeline", "Import"),
            control("photos.backup-panel", "photos.backup", "Backup"),
            control("photos.empty-trash", "photos.trash", "Empty Trash"),
        ],
        actions: [vec![
            action("photos.list", "List photos", "List photos and videos of a view or an album, by date, place or words", vec![Param::new("text", ParamType::Text { max: 200 })], Effect::Read, "photos.list", None, "photos"),
            action("photos.text", "Read the words in a photo", "Read the words in one photo the member named or selected", vec![item("id", "photo")], Effect::Read, "photos.text", None, "photos"),
            action("photos.albums-list", "List albums", "List the albums with how many photos each holds", vec![], Effect::Read, "photos.albums", None, "photos"),
            action("photos.best-of", "The best of some days", "The best photos from one day to another, at most twenty", vec![Param::new("from", ParamType::Date), Param::new("to", ParamType::Date)], Effect::Read, "photos.memories", None, "photos"),
            action("photos.make-video", "Make a video", "Make a short video of the best photos from one day to another; it is added to Photos", vec![Param::new("from", ParamType::Date), Param::new("to", ParamType::Date)], Effect::Change, "photos.video", None, "photos"),
            action("photos.album-add", "Add to an album", "Add the chosen photos to an album", vec![item("album", "album"), ids()], Effect::Change, "photos.albumAdd", Some("photos.album-remove"), "photos"),
            action("photos.album-remove", "Remove from an album", "Take the chosen photos out of an album; they stay in Photos", vec![item("album", "album"), ids()], Effect::Change, "photos.albumRemove", None, "photos"),
            // the member sees the photos it will have first (photos.md, Collages): they are
            // the ones of photos.list, named here one by one
            action("photos.collage-make", "Make a collage", "Make a collage of photos the member has been shown, arranged on a page", vec![ids()], Effect::Change, "photos.collage", None, "photos"),
            // agent.md: asks every time; its undo is for what Monty itself moved there
            action("photos.move-to-trash", "Move to Trash", "Move the chosen photos to the Trash, where they stay until it is emptied", vec![ids()], Effect::Risky, "photos.trash", Some("photos.restore"), "photos"),
            action("photos.restore", "Restore from Trash", "Take photos just moved to the Trash out of it again", vec![ids()], Effect::Change, "photos.restore", None, "photos"),
            action("photos.favourite", "Favourite photos", "Make the chosen photos favourites, or no longer", vec![ids()], Effect::Change, "photos.favourite", None, "photos"),
            action("photos.archive", "Archive photos", "Take the chosen photos out of the timeline, or put them back; they stay in their albums", vec![ids()], Effect::Change, "photos.archive", None, "photos"),
            action("photos.similar", "Find similar photos", "List the copies, series, blurred photos, clutter and large videos found in Photos, and which of each is best", vec![], Effect::Read, "photos.similar", None, "photos"),
            action("photos.compare", "Compare photos", "Say what differs between the chosen photos: size, time and how sharp each is", vec![ids()], Effect::Read, "photos.compare", None, "photos"),
            action("photos.hide", "Hide photos", "Move the chosen photos to Hidden, which opens with the PIN", vec![ids()], Effect::Risky, "photos.hide", None, "photos"),
        ], editor::actions()].concat(),
        routines: vec![
            Routine {
                id: "photos.tour".into(),
                title: "Tour of Photos".into(),
                description: "A short tour of Photos: the timeline, albums, Trash and where to import".into(),
                params: vec![],
                needs_service: Some("photos".into()),
                needs_place: None,
                steps: vec![
                    go("photos.timeline"),
                    Step::Say { text: "This is your timeline: every photo and video, newest first.".into() },
                    point("photos.nav", "Albums, Map, Hidden and Trash are here."),
                    point("photos.import-tab", "Import adds more from this device."),
                    Step::End,
                ],
            },
            Routine {
                id: "photos.where-import".into(),
                title: "Where to import photos".into(),
                description: "Points at where photos and videos are added".into(),
                params: vec![],
                needs_service: Some("photos".into()),
                needs_place: None,
                steps: vec![
                    go("photos.timeline"),
                    point("photos.import-tab", "Import is here."),
                    Step::Wait { event: WaitEvent::Clicked { control: "photos.import-tab".into() }, timeout_secs: 60 },
                    Step::End,
                ],
            },
            Routine {
                id: "photos.backup-check".into(),
                title: "Is my backup working".into(),
                description: "Shows where Photos says whether this device's photos are backed up".into(),
                params: vec![],
                needs_service: Some("photos".into()),
                needs_place: None,
                steps: vec![go("photos.backup"), point("photos.backup-panel", "The backup's state is here."), Step::End],
            },
        ],
        index: IndexSpec { kinds: vec!["album".into()], default_on: true },
        state: StateSchema {
            shares: true,
            fields: vec![
                FieldSpec { name: "view".into(), origin: Origin::App, share: Share::Decide },
                FieldSpec { name: "backup".into(), origin: Origin::App, share: Share::Decide },
            ],
        },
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

/// The Photos screen as Monty sees it. `selected` and `visible` are entry
/// ids (hex); `backup` is the app's own one-line backup status
pub struct Photos {
    pub lib: Library,
    pub view: String,
    pub selected: Vec<String>,
    pub visible: Vec<String>,
    pub backup: String,
}

pub fn place_of(view: &str) -> &'static str {
    match view {
        "favourites" => "photos.favourites",
        "albums" => "photos.albums",
        "archive" => "photos.archived",
        "clean" => "photos.clean",
        "map" => "photos.map",
        "hidden" => "photos.hidden",
        "trash" => "photos.trash",
        "import" => "photos.import",
        "settings" | "backup" => "photos.backup",
        _ => "photos.timeline",
    }
}

impl IndexProvider for Photos {
    /// Albums, as `{ name, date range }`. A photo that is hidden or in the
    /// Trash neither counts nor sets the range
    fn items(&self, _space: &str) -> Vec<IndexItem> {
        let lib = &self.lib;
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
                id: format!("photos:album:{id}"),
                kind: "album".into(),
                title: a.name.clone(),
                description,
                place: "photos.album".into(),
                origin: Origin::Member,
                updated: a.created.max(0) as u64,
            });
        }
        out
    }
}

impl MontyApp for Photos {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    /// In Hidden, nothing about any photo: not a count, not a title
    fn state(&self) -> Option<AppState> {
        let lib = &self.lib;
        let on_screen = self.view != "hidden";
        let counted = lib.items.values().filter(|i| shown(i)).count();
        let trashed = lib.items.values().filter(|i| i.trashed.is_some()).count();
        let to_ref = |k: &String| -> Option<ItemRef> {
            let i = lib.items.get(k)?;
            // an id the screen names that is hidden is not shared either
            (on_screen && !i.hidden).then(|| ItemRef {
                id: format!("photos:photo:{k}"),
                kind: if i.media == 1 { "video" } else { "photo" }.into(),
                title: i.name.clone(),
                origin: Origin::Member,
            })
        };
        let summary = if on_screen {
            format!("Photos, {}, {counted} photos and videos, {trashed} in the Trash, {} selected", self.view, self.selected.len())
        } else {
            "Photos, Hidden".to_string()
        };
        let mut fields = vec![Field { name: "view".into(), value: self.view.clone(), origin: Origin::App, share: Share::Decide }];
        if !self.backup.is_empty() {
            fields.push(Field { name: "backup".into(), value: self.backup.clone(), origin: Origin::App, share: Share::Decide });
        }
        Some(AppState {
            app: "photos".into(),
            place: place_of(&self.view).into(),
            title: "Photos".into(),
            summary,
            selection: self.selected.iter().filter_map(to_ref).collect(),
            visible: self.visible.iter().filter_map(to_ref).collect(),
            fields,
            control_in_focus: None,
        })
    }

    fn index(&self) -> Option<&dyn IndexProvider> {
        Some(self)
    }
}

pub fn phrasings() -> Vec<Phrasing> {
    let mut all = editor::phrasings();
    all.extend([
        p("photos.timeline", "open photos"), p("photos.timeline", "show my pictures"), p("photos.timeline", "go to my photos"),
        p("photos.timeline", "take me to the timeline"), p("photos.timeline", "photos"), p("photos.timeline", "my latest photos"),
        p("photos.favourites", "show my favourites"), p("photos.favourites", "the photos I starred"), p("photos.favourites", "favorites"),
        p("photos.favourites", "open favourite photos"), p("photos.favourites", "my starred pictures"),
        p("photos.albums", "show my albums"), p("photos.albums", "open albums"), p("photos.albums", "photo albums"),
        p("photos.albums", "where are my albums"), p("photos.albums", "albums"),
        p("photos.album", "open the holiday album"), p("photos.album", "go to the Lisbon 2026 album"), p("photos.album", "show me the wedding album"),
        p("photos.album", "that album of the kids"), p("photos.album", "album summer trip"),
        p("photos.archived", "open the photo archive"), p("photos.archived", "show my archived photos"), p("photos.archived", "the photos I archived"), p("photos.archived", "where did my archived photos go"), p("photos.archived", "go to archive in photos"),
        p("photos.collages", "show my collages"), p("photos.collages", "open collages"), p("photos.collages", "where are my collages"),
        p("photos.collages", "collages"), p("photos.collages", "photo collages"),
        p("photos.collage-make", "make a collage of grandma's birthday"), p("photos.collage-make", "make a collage of these photos"),
        p("photos.collage-make", "put these pictures on one page"), p("photos.collage-make", "a collage of our holiday"), p("photos.collage-make", "turn the selected photos into a collage"),
        p("photos.clean", "clean up my photos"), p("photos.clean", "find duplicate photos to delete"), p("photos.clean", "free up space in photos"), p("photos.clean", "where can I sort out similar shots"), p("photos.clean", "open clean up in photos"),
        p("photos.map", "show my photos on a map"), p("photos.map", "where were my photos taken"), p("photos.map", "open the map"),
        p("photos.map", "photo map"), p("photos.map", "map of my pictures"),
        p("photos.hidden", "open hidden photos"), p("photos.hidden", "show my private photos"), p("photos.hidden", "hidden"),
        p("photos.hidden", "go to the hidden folder in photos"), p("photos.hidden", "the photos I hid"),
        p("photos.trash", "open the photo trash"), p("photos.trash", "show deleted photos"), p("photos.trash", "I deleted a photo by mistake"),
        p("photos.trash", "photos bin"), p("photos.trash", "restore a photo"),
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
        p("photos.text", "what does this photo say"), p("photos.text", "read the text in this picture"), p("photos.text", "what is written on the sign in this photo"),
        p("photos.text", "read out the receipt in this photo"), p("photos.text", "give me the words in this picture"),
        p("photos.albums-list", "list my albums with counts"), p("photos.albums-list", "how many albums do I have"), p("photos.albums-list", "what are my albums called"),
        p("photos.make-video", "make a video of our summer"), p("photos.make-video", "turn June 2025 into a video"), p("photos.make-video", "a film of our trip to Lisbon"),
        p("photos.make-video", "make a short video of last Christmas"), p("photos.make-video", "video of our holiday in May"),
        p("photos.best-of", "the best photos of our summer"), p("photos.best-of", "pick the best pictures from August"), p("photos.best-of", "what are my best photos of last year"),
        p("photos.best-of", "best of June 2025"), p("photos.best-of", "the nicest shots of our trip in May"),
        p("photos.albums-list", "list albums"), p("photos.albums-list", "how many photos are in each album"),
        p("photos.album-add", "add these to the holiday album"), p("photos.album-add", "put the selected photos in Lisbon"), p("photos.album-add", "add this photo to the kids album"),
        p("photos.album-add", "move these three into the wedding album"), p("photos.album-add", "file these under the Kids album"),
        p("photos.album-remove", "take these out of the holiday album"), p("photos.album-remove", "remove the selected from this album"), p("photos.album-remove", "remove this photo from the album"),
        p("photos.album-remove", "not in the wedding album"), p("photos.album-remove", "pull these out of the Kids album"),
        p("photos.restore", "take those photos out of the trash again"), p("photos.restore", "undo moving them to trash"), p("photos.restore", "bring the photos back from trash"), p("photos.restore", "put back what you just deleted from photos"), p("photos.restore", "restore the photos you moved to trash"),
        p("photos.favourite", "make these photos favourites"), p("photos.favourite", "favourite this photo"), p("photos.favourite", "add the photo to my favourites"), p("photos.favourite", "mark these pictures as favourites"), p("photos.favourite", "take this photo out of my favourites"),
        p("photos.archive", "archive these photos"), p("photos.archive", "archive this picture"), p("photos.archive", "take these out of my timeline but keep them"), p("photos.archive", "put this photo in the archive"), p("photos.archive", "unarchive these photos"),
        p("photos.similar", "list my duplicate photos"), p("photos.similar", "which photos do I have twice"), p("photos.similar", "what blurred photos do I have"), p("photos.similar", "find series of similar shots"), p("photos.similar", "how many screenshots are in my photos"),
        p("photos.compare", "compare these photos"), p("photos.compare", "which of these pictures is the sharpest"), p("photos.compare", "what is the difference between these two photos"), p("photos.compare", "which of these shots is larger"), p("photos.compare", "tell me how these photos differ"),
        p("photos.hide", "hide these photos"), p("photos.hide", "hide this picture"), p("photos.hide", "move these photos to hidden"), p("photos.hide", "put this photo in hidden"), p("photos.hide", "make these photos private in hidden"),
        p("photos.move-to-trash", "delete these photos"), p("photos.move-to-trash", "trash the selected photos"), p("photos.move-to-trash", "move this picture to the trash"),
        p("photos.move-to-trash", "get rid of these"), p("photos.move-to-trash", "delete this photo"),
    ]);
    all
}
