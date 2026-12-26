//! The library's films and episodes as files with names a person reads, for
//! Files (docs/design/files.md, Apps' folders): "Movies/Arrival (2016)/arrival.mkv",
//! "Movies/Otters/Season 1/otters 1x02.mkv". Made from the library's own
//! records; what is stored is neither renamed nor moved. Trash is not in it.
use commonty_app_core::names;
use commonty_movies_core::library::{Kind, Library, Title, Video};

// the file's own name, without a folder it came with
fn own(v: &Video) -> String {
    let last = v.name.rsplit(['/', '\\']).next().unwrap_or_default();
    names::one_name(last).unwrap_or_else(|| if v.container.is_empty() { "Untitled".into() } else { format!("Untitled.{}", v.container) })
}

/// Each with its whole name. `called`: a title's name and year as Movies shows them
pub fn named<'a>(lib: &'a Library, called: impl Fn(&Title) -> (String, Option<u32>)) -> Vec<(String, &'a Video)> {
    // the first added keeps the plain name, of titles and of files
    let mut titles: Vec<&Title> = lib.titles().filter(|t| lib.videos_of(&t.id).next().is_some()).collect();
    titles.sort_by(|a, b| a.added.cmp(&b.added).then_with(|| a.id.cmp(&b.id)));
    let folders = names::told_apart(titles.iter().map(|t| {
        let (name, year) = called(t);
        let name = names::one_name(&name).unwrap_or_else(|| "Untitled".into());
        match year { Some(y) if t.kind == Kind::Film => format!("{name} ({y})"), _ => name }
    }));
    let mut all: Vec<(String, &Video)> = Vec::new();
    for (t, folder) in titles.iter().zip(folders) {
        for v in lib.videos_of(&t.id) {
            let season = if t.kind == Kind::Show { format!("/Season {}", v.season.unwrap_or(1)) } else { String::new() };
            all.push((format!("Movies/{folder}{season}/{}", own(v)), v));
        }
    }
    all.sort_by(|(_, a), (_, b)| a.added.cmp(&b.added).then_with(|| a.id.cmp(&b.id)));
    let (plain, videos): (Vec<String>, Vec<&Video>) = all.into_iter().unzip();
    names::told_apart(plain).into_iter().zip(videos).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_film_is_in_its_titles_folder_and_an_episode_in_its_seasons() {
        let title = |id: &str, kind: &str, name: &str, year: Option<u32>, trashed: Option<i64>| json!({ "id": id, "kind": kind, "name": name, "year": year, "added": 1, "trashed": trashed });
        let video = |id: &str, title: &str, name: &str, season: Option<u32>, added: i64| json!({ "id": id, "content": id, "name": name, "size": 5, "container": "mkv",
            "parsed": serde_json::to_value(commonty_movies_core::name::parse(name)).unwrap(), "title": title, "season": season, "added": added });
        let (film, show) = (serde_json::to_value(Kind::Film).unwrap(), serde_json::to_value(Kind::Show).unwrap());
        let (film, show) = (film.as_str().unwrap(), show.as_str().unwrap());
        let mut lib = Library::default();
        for t in [title("a", film, "Face/Off", Some(1997), None), title("b", film, "face-off", Some(1997), None), title("c", show, "Otters", Some(2020), None),
            title("d", film, "Gone", None, Some(9)), title("e", film, "Empty", None, None)] {
            let t: Title = serde_json::from_value(t).unwrap();
            lib.titles.insert(t.id.clone(), t);
        }
        for v in [video("1", "a", "Films/face.mkv", None, 1), video("2", "a", "face.mkv", None, 2), video("3", "b", "other.mkv", None, 3),
            video("4", "c", "o 2x01.mkv", Some(2), 4), video("5", "c", "o.mkv", None, 5), video("6", "d", "gone.mkv", None, 6), video("7", "b", "..", None, 7)] {
            let v: Video = serde_json::from_value(v).unwrap();
            lib.videos.insert(v.id.clone(), v);
        }
        let got: Vec<(String, &str)> = named(&lib, |t| (t.name.clone(), t.year)).into_iter().map(|(n, v)| (n, v.id.as_str())).collect();
        let want = [("Movies/Face-Off (1997)/face.mkv", "1"), ("Movies/Face-Off (1997)/face (2).mkv", "2"), ("Movies/face-off (1997) (2)/other.mkv", "3"),
            ("Movies/Otters/Season 2/o 2x01.mkv", "4"), ("Movies/Otters/Season 1/o.mkv", "5"), ("Movies/face-off (1997) (2)/Untitled.mkv", "7")];
        assert_eq!(got, want.map(|(n, i)| (n.to_string(), i)));
    }
}
