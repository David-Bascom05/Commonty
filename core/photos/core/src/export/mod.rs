//! The library as files any program opens (photos.md, Exporting the library):
//! what a zip of it holds, and each file's form. Where the photos come from
//! and where the zips go is the app's; reading one back is the import's
//! (core/photos/import, own.rs).
pub mod csv;
pub mod names;
pub mod original;
pub mod xmp;
pub mod zip;

use crate::dates::{self, Date, Dates, Own, Set, Sure};
use crate::facts::{As, With};
use crate::index::civil;
use crate::library::{Item, Place};
use crate::recipe::Recipe;
use serde::{Deserialize, Serialize};

pub const LIBRARY: &str = "library.json";
pub const ABOUT: &str = "READ ME.txt";
pub const MISSING: &str = "Not exported.txt";
pub const FORM: &str = "commonty-photos";
pub const VERSION: u32 = 1;

/// One photo or film, as `library.json` has it. What a field means is said in
/// `READ ME.txt`, which lies in the zip with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Photo {
    pub id: String,
    pub file: String,
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
    pub kind: String,
    pub taken: String,
    pub taken_seconds: i64,
    pub offset_minutes: i16,
    pub sure: String,
    // what the file says, where the person corrected it, and when they did
    pub file_taken: Option<String>,
    pub file_taken_seconds: Option<i64>,
    pub file_offset_minutes: Option<i16>,
    pub date_corrected: Option<i64>,
    pub date_checked: bool,
    pub date_of_file: bool,
    pub place: Option<Place>,
    pub file_place: Option<Place>,
    pub place_corrected: Option<i64>,
    pub caption: Option<String>,
    pub favourite: bool,
    pub hidden: bool,
    pub archived: bool,
    pub camera: Option<String>,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u32,
    pub people: Vec<String>,
    pub albums: Vec<String>,
    pub edits: Option<Recipe>,
    pub edited: Option<String>,
    pub motion_of: Option<String>,
    pub shared_by: Option<String>,
}

impl Photo {
    /// What the library knows of it; its place in the zip, its hash, albums
    /// and edited copy are the export's to say.
    pub fn of(i: &Item) -> Photo {
        let f = i.facts();
        let d = &f.dates;
        let (date, place) = (d.date.as_ref().filter(|s| s.to.is_some()), d.place.as_ref());
        let file = d.own.as_ref().filter(|_| date.is_some());
        Photo {
            id: hex::encode(i.id), name: i.name.clone(), bytes: i.bytes, kind: i.kind.clone(),
            taken: when(i.taken, i.offset_minutes), taken_seconds: i.taken, offset_minutes: i.offset_minutes,
            sure: sure(dates::date(i).sure).into(), file_taken: file.map(|o| when(o.taken, o.offset)), file_taken_seconds: file.map(|o| o.taken), file_offset_minutes: file.map(|o| o.offset),
            date_corrected: date.map(|s| s.at), date_checked: d.right, date_of_file: d.file_only,
            // one that was taken away is said nowhere
            file_place: d.own.as_ref().filter(|_| place.is_some_and(|s| s.to.is_some())).and_then(|o| o.place.clone()), place_corrected: place.map(|s| s.at),
            place: i.place.clone(), caption: i.caption.clone().filter(|c| !c.is_empty()), favourite: i.favourite, hidden: i.hidden, archived: f.archived, camera: i.camera.clone(),
            width: i.width, height: i.height, duration_ms: i.duration_ms, people: f.people,
            motion_of: f.with.map(|With { of, part: As::Motion }| hex::encode(of)), ..Photo::default()
        }
    }

    /// What was said of its date and place, for the library it is read into.
    /// `read`: the place its file has, as it was read there.
    pub fn dates(&self, read: Option<Place>) -> Dates {
        let mut d = Dates { file_only: self.date_of_file, right: self.date_checked, ..Dates::default() };
        if self.date_corrected.is_none() && self.place_corrected.is_none() && !d.right { return d; }
        d.own = Some(Own { taken: self.file_taken_seconds.unwrap_or(self.taken_seconds), offset: self.file_offset_minutes.unwrap_or(self.offset_minutes), place: self.file_place.clone().or(read) });
        let sure = SURE.iter().find(|s| sure(**s) == self.sure).copied().unwrap_or_default();
        d.date = self.date_corrected.map(|at| Set { at, to: Some(Date { taken: self.taken_seconds, offset: self.offset_minutes, sure }) });
        d.place = self.place_corrected.map(|at| Set { at, to: self.place.clone() });
        d
    }
}

const SURE: [Sure; 7] = [Sure::Minute, Sure::Day, Sure::Month, Sure::Season, Sure::Year, Sure::About, Sure::Decade];
fn sure(s: Sure) -> &'static str {
    match s { Sure::Minute => "minute", Sure::Day => "day", Sure::Month => "month", Sure::Season => "season", Sure::Year => "year", Sure::About => "about", Sure::Decade => "decade" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Album {
    pub id: String,
    pub name: String,
    pub about: String,
    pub created_seconds: i64,
    pub by_hand: bool,
    pub cover: Option<String>,
    pub photos: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Missing {
    pub file: String,
    pub why: String,
}

/// `library.json`: the photos of its own zip, every album whole, and what
/// could not be read up to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub form: String,
    pub version: u32,
    pub made: String,
    pub zip: u32,
    pub photos: Vec<Photo>,
    pub albums: Vec<Album>,
    pub missing: Vec<Missing>,
}

/// A moment as ISO 8601 has it, on the clock of where it was:
/// "2026-12-24T18:02:05+01:00".
pub fn when(seconds: i64, offset: i16) -> String {
    let local = seconds.saturating_add(i64::from(offset) * 60);
    let ((y, m, d), s) = (civil(local.div_euclid(86_400)), local.rem_euclid(86_400));
    let (sign, o) = if offset < 0 { ('-', -i32::from(offset)) } else { ('+', i32::from(offset)) };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, o / 60, o % 60)
}

/// A side file's name in one of several zips: "library-2.json", so that all
/// of them can be unpacked into one folder and none is written over.
pub fn numbered(name: &str, zip: u32) -> String {
    let (stem, end) = names::ending(name);
    if zip > 1 { format!("{stem}-{zip}{end}") } else { name.into() }
}

/// The files beside the photos in one zip, each by its name. `file_of` names
/// where a photo of any of the zips lies. What is the same in each zip has the
/// same name in each.
pub fn side_files(l: &Library, file_of: &dyn Fn(&str) -> Option<String>) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = vec![
        (ABOUT.to_string(), about().into_bytes()),
        (numbered(LIBRARY, l.zip), serde_json::to_vec_pretty(l).map_err(|e| e.to_string())?),
        (numbered("photos.csv", l.zip), csv::photos(l)),
        ("albums.csv".to_string(), csv::albums(l, file_of)),
    ];
    let mut told = names::Names::default();
    for a in &l.albums {
        let files: Vec<String> = a.photos.iter().filter_map(|p| file_of(p)).collect();
        // lines as Windows' Notepad ends them too
        out.push((told.apart(&format!("Albums/{}.txt", names::folder(&a.name, "Album"))), files.iter().flat_map(|f| [f.as_str(), "\r\n"]).collect::<String>().into_bytes()));
    }
    if !l.missing.is_empty() {
        out.push((numbered(MISSING, l.zip), l.missing.iter().map(|m| format!("{}: {}\r\n", m.file, m.why)).collect::<String>().into_bytes()));
    }
    Ok(out)
}

/// The form, in words, for whoever opens the zip with something else.
pub fn about() -> String {
    format!("{}\n", ABOUT_TEXT.trim()).replace('\n', "\r\n")
}
const ABOUT_TEXT: &str = r#"
Photos from Commonty

Photos/        the photos and films as they came, by year and month. An edited
               one has a copy beside it, its name ending in "-edited".
Hidden/        those hidden in Photos, when they were asked for
*.xmp          beside each photo: its date, place, caption, rating, people,
               albums and edit, as Lightroom, digiKam, darktable and Immich
               read them
Albums/        a list of each album's photos, in the album's order. When it was
               chosen so, an album's photos lie in a folder there instead.
photos.csv     tables of the photos and the albums. A text that a spreadsheet
albums.csv     would run as a formula has a ' before it.
library.json   everything, for a program. Its form is below.
Not exported.txt   what could not be read, and why; not there when all were

Of several zips each opens by itself: it has its own photos, and every album
whole, also where some of its photos are in another zip. The files of the
second are library-2.json, photos-2.csv, and so on, so that all can be unpacked
into one folder.

library.json (UTF-8, form "commonty-photos", version 1)

form, version   as above
made            when the export was made
zip             which of the zips this is, from 1
photos          those in this zip, each with
  id              its name in albums
  file            where it is in the zip
  name            what its file was called
  bytes, sha256   its length, and the SHA-256 of the file
  kind            what it is ("jpeg", "video", "heic")
  taken           when it was taken, on the clock of where it was (ISO 8601)
  taken_seconds   the same in seconds since 1970 UTC
  offset_minutes  that clock, in minutes ahead of UTC
  sure            how much of the date is known: minute, day, month, season,
                  year, about (that year) or decade. What is not known is at
                  its beginning: a photo of 1974 is taken on 1 January
  file_taken, file_taken_seconds, file_offset_minutes
                  the same of the date in the file, when the person corrected
                  it; else null
  date_corrected  when they did, in seconds since 1970 UTC; else null
  date_checked    true: the person looked at the date, and it is right
  date_of_file    true: the date is only when its file was last written
  place           lat and lon in degrees (WGS 84), or null
  file_place      the file's, when the person gave another; else null
  place_corrected when they did or took it away, in seconds; else null
  caption         its text, or null
  favourite, hidden, archived   true or false
  camera          what took it, or null
  width, height   in pixels
  duration_ms     a film's length; 0 for a photo
  people          who is in it, when that was asked for
  albums          the names of its albums
  edits           how it was edited, or null: turns (quarter turns clockwise),
                  flip, straighten (degrees), crop (x, y, w, h: fractions of the
                  turned picture), brightness, contrast, warmth, saturation (-1
                  to 1), filter, trim (from and to, in ms) and markup
  edited          where the copy with the edit drawn in is, or null
  motion_of       for the moving half of a Live or motion photo, the id of the
                  photo it belongs to; else null
  shared_by       whose it is, when it came from a shared album; else null
albums          each with
  id              its own name, which two albums never share
  name, about     as the person wrote them
  created_seconds when it was made, in seconds since 1970 UTC
  by_hand         true: in an order of the person's own; false: by date
  cover           the id of the photo on its front, or null: the first
  photos          the ids of its photos, in order
missing         what could not be read: file and why
"#;

#[cfg(test)]
mod tests;
