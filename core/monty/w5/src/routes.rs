//! Where a place opens today (monty.md, Navigation, 5): W2's typed route
//! names and an item of the place, to the screen and parameters the window's
//! own `go(...)` takes. Only the app's router opens a screen; this checks the
//! item and names the call. An item that does not fit the place is refused.
use crate::files::normalise;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub screen: &'static str,
    pub params: Vec<(&'static str, String)>,
}

fn open(screen: &'static str, params: Vec<(&'static str, String)>) -> Result<Open, String> {
    Ok(Open { screen, params })
}

/// ids the services make: letters, digits, `-` and `_`
fn key(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then(|| s.to_string())
}

fn item<'a>(item: Option<&'a str>, prefix: &str) -> Result<&'a str, String> {
    item.and_then(|i| i.strip_prefix(prefix)).ok_or_else(|| "that does not fit this place".to_string())
}

/// `place` is a manifest place id; `item` an index item id, when the place takes one
pub fn open_place(place: &str, it: Option<&str>) -> Result<Open, String> {
    let view = |v: &str| open("photos", vec![("view", v.to_string())]);
    match place {
        "files.home" => open("files", vec![]),
        "files.folder" => {
            let path = normalise(item(it, "files:folder:")?).ok_or("not a folder")?;
            open("files", vec![("folder", path)])
        }
        "files.file" => {
            let name = normalise(item(it, "files:file:")?).ok_or("not a file")?;
            open("file", vec![("name", name)])
        }
        "photos.timeline" => view("timeline"),
        "photos.favourites" => view("favourites"),
        "photos.archived" => view("archive"),
        "photos.clean" => open("photoClean", vec![]),
        "photos.map" => view("map"),
        "photos.hidden" => view("hidden"),
        "photos.trash" => view("trash"),
        "photos.import" => view("import"),
        "photos.albums" => open("photoAlbums", vec![]),
        "photos.collages" => open("photoCollages", vec![]),
        "photos.backup" => open("photoSettings", vec![]),
        "photos.album" => open("photoShared", vec![("album", key(item(it, "photos:album:")?).ok_or("not an album")?)]),
        "movies.all" => open("movies", vec![("tab", "all".into())]),
        "movies.films" => open("movies", vec![("tab", "films".into())]),
        "movies.shows" => open("movies", vec![("tab", "shows".into())]),
        "movies.title" => open("movies", vec![("title", key(item(it, "movies:title:")?).ok_or("not a title")?)]),
        _ => Err("no such place".into()),
    }
}
