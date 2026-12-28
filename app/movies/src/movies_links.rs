//! What a link to a film shows to people without Commonty (links.md, Movies):
//! the film as it was added, by its title and year, and its subtitles. Nothing
//! of what the person did with it, and nothing of TMDB's.
use crate::movies::{library_now, part_of};
use commonty_app_device::device::Device;
use commonty_app_device::links::{From, Want, WHOLE};
use commonty_movies_core::library::Kind;
use commonty_movies_store::MOST_READ;
use serde_json::json;

/// The page's name for the picture a film has before it plays.
const TILE: &str = "tile";

/// `from`: `film/<id>`, one.
pub(crate) fn linked(device: &Device, from: &[String]) -> Result<(String, Vec<Want>), String> {
    let [one] = from else { return Err("say which film".into()) };
    let id = one.strip_prefix("film/").ok_or("say which film")?;
    let lib = library_now(device)?;
    let lib = lib.read().unwrap_or_else(|e| e.into_inner());
    let Some(film) = lib.library().titles.get(id) else {
        // gone for good, or one of what could not be read
        return if lib.unread() == 0 { Ok((String::new(), Vec::new())) } else { Err("the library could not be read whole".into()) };
    };
    if film.kind != Kind::Film {
        return Err("only a film has a link".into());
    }
    let title = match film.year {
        Some(y) => format!("{} ({y})", film.name),
        None => film.name.clone(),
    };
    let Some(v) = lib.library().film_file(id).filter(|_| film.trashed.is_none()) else { return Ok((title, Vec::new())) };
    let name = title.replace(['/', '\\'], "_");

    // the browser says by the sound's kind whether it can play it
    let sound = v.tracks.iter().find(|t| t.kind == "audio").map(|t| t.codec.clone());
    let (video, content, still) = (v.id.clone(), v.content.clone(), film.still.clone());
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
    let mut wants = vec![Want {
        name: format!("{name}.{}", v.container),
        version: format!("{}.1", v.content),
        size: v.size,
        about: json!({ "length": v.duration_ms, "sound": sound }),
        from: From::Read(Box::new(read), Box::new(small)),
    }];
    // beside it, so that one that comes later does not send the film again
    let mut names = std::collections::BTreeSet::new();
    for (language, stored) in &v.subtitles {
        let language = if language.is_empty() { "und" } else { language };
        let named = std::iter::once(format!("{name}.{language}.vtt")).chain((2..).map(|k| format!("{name}.{language} ({k}).vtt"))).find(|x| !names.contains(x)).unwrap_or_default();
        names.insert(named.clone());
        let from = stored.clone();
        let made = move |d: &Device| Ok(vec![(WHOLE.to_string(), crate::movies::subtitle_of(d, &from)?)]);
        wants.push(Want { name: named, version: format!("{stored}.1"), size: 100 << 10, about: json!({ "language": language }), from: From::Made(Box::new(made)) });
    }
    Ok((title, wants))
}
