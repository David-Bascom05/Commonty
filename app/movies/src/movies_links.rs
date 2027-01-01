//! What a link to a film or a season shows to people without Commonty
//! (links.md, Movies): each film as it was added, by its title and year or its
//! number, and its subtitles. Nothing of what the person did with it, and
//! nothing of TMDB's.
use crate::movies::{library_now, part_of};
use commonty_app_device::device::Device;
use commonty_app_device::links::{From, Want, WHOLE};
use commonty_movies_core::library::{Kind, Video};
use commonty_movies_store::MOST_READ;
use serde_json::json;
use std::collections::BTreeSet;

/// The page's name for the picture a film has before it plays.
const TILE: &str = "tile";

/// `from`: `film/<id>` or `show/<id>/<season>`, one.
pub(crate) fn linked(device: &Device, from: &[String]) -> Result<(String, Vec<Want>), String> {
    let [one] = from else { return Err("say which film".into()) };
    let (id, season) = match one.split('/').collect::<Vec<_>>()[..] {
        ["film", id] => (id, None),
        ["show", id, n] => (id, Some(n.parse::<u32>().map_err(|_| "say which season")?)),
        _ => return Err("say which film".into()),
    };
    let lib = library_now(device)?;
    let lib = lib.read().unwrap_or_else(|e| e.into_inner());
    let library = lib.library();
    let Some(it) = library.titles.get(id) else {
        // gone for good, or one of what could not be read
        return if lib.unread() == 0 { Ok((String::new(), Vec::new())) } else { Err("the library could not be read whole".into()) };
    };
    if it.kind != if season.is_some() { Kind::Show } else { Kind::Film } {
        return Err("a film has a link, and a season of a show".into());
    }
    let title = match (season, it.year) {
        (Some(n), _) => format!("{}, season {n}", it.name),
        (None, Some(y)) => format!("{} ({y})", it.name),
        (None, None) => it.name.clone(),
    };
    if it.trashed.is_some() {
        return Ok((title, Vec::new()));
    }
    let mut wants = Vec::new();
    let Some(n) = season else {
        if let Some(v) = library.film_file(id) {
            wants_of(v, title.replace(['/', '\\'], "_"), it.still.clone(), &mut wants);
        }
        return Ok((title, wants));
    };
    let mut names = BTreeSet::new();
    for v in library.episodes(id).into_iter().filter(|v| v.season.unwrap_or(1) == n) {
        // as its file calls it: the name TMDB has is not the person's to give
        let number = v.episode.map_or(format!("S{n:02}"), |e| format!("S{n:02}E{e:02}"));
        let name = format!("{number} {}", v.parsed.episode_title).trim().replace(['/', '\\'], "_");
        // two files of one episode
        let name = std::iter::once(name.clone()).chain((2..).map(|k| format!("{name} ({k})"))).find(|x| !names.contains(x)).unwrap_or_default();
        names.insert(name.clone());
        wants_of(v, name, None, &mut wants);
    }
    Ok((title, wants))
}

/// One film or episode called `name`, and its subtitles beside it.
fn wants_of(v: &Video, name: String, still: Option<String>, wants: &mut Vec<Want>) {
    // the browser says by the sound's kind whether it can play it
    let sound = v.tracks.iter().find(|t| t.kind == "audio").map(|t| t.codec.clone());
    let (video, content) = (v.id.clone(), v.content.clone());
    let read = move |d: &Device, from: u64, to: u64| {
        let mut out = Vec::with_capacity((to - from) as usize);
        while from + (out.len() as u64) < to {
            let at = from + out.len() as u64;
            let bytes = part_of(d, &video, &content, at, (to - at).min(MOST_READ))?;
            if bytes.is_empty() {
                return Err("the film is cut short".into());
            }
            out.extend(bytes);
        }
        Ok(out)
    };
    // a picture out of the film itself; a poster is TMDB's, and not the person's to give
    let small = move |d: &Device| match &still {
        Some(name) => Ok(vec![(TILE.to_string(), crate::movies::picture_of(d, name)?)]),
        None => Ok(Vec::new()),
    };
    wants.push(Want {
        name: format!("{name}.{}", v.container),
        version: format!("{}.1", v.content),
        thing: None,
        size: v.size,
        about: json!({ "length": v.duration_ms, "sound": sound }),
        from: From::Read(Box::new(read), Box::new(small)),
    });
    // beside it, so that one that comes later does not send the film again
    let mut names = BTreeSet::new();
    for (language, stored) in &v.subtitles {
        let language = if language.is_empty() { "und" } else { language };
        let named = std::iter::once(format!("{name}.{language}.vtt")).chain((2..).map(|k| format!("{name}.{language} ({k}).vtt"))).find(|x| !names.contains(x)).unwrap_or_default();
        names.insert(named.clone());
        let from = stored.clone();
        let made = move |d: &Device| Ok(vec![(WHOLE.to_string(), crate::movies::subtitle_of(d, &from)?)]);
        wants.push(Want { name: named, version: format!("{stored}.1"), thing: None, size: 100 << 10, about: json!({ "language": language }), from: From::Made(Box::new(made)) });
    }
}
