//! Radio stations from the Radio Browser directory (public domain, no key).
//! Left out of `sources` until the player takes a stream with no end. A
//! station's own picture is never asked for: each would show the member's
//! address to that station's server, so the page draws one.
use super::{json, Ask, Catalogue, Found, Kind, Page, RowName, Song, Stream, Trouble};
use commonty_music_core::radio::{search_url, take_stations, Station};

pub(crate) struct Radio;

const SERVER: &str = "https://all.api.radio-browser.info";
const ROWS: [RowName; 1] = [("stations", "Radio")];
const GENRES: [RowName; 1] = [("stations", "Radio")];

fn found(s: &Station) -> Found {
    Found { source: "radio".into(), kind: Kind::Station, id: s.id.clone(), title: s.name.clone(), by: s.country.clone(), cover: false, licence: String::new(), link: String::new() }
}
fn ok_id(id: &str) -> bool { id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') }

impl Radio {
    // only stations heard over an encrypted address
    fn stations(&self, ask: &dyn Ask, url: &str) -> Result<Vec<Station>, Trouble> {
        Ok(take_stations(&json(ask.get(url, super::MOST_ANSWER)?)?).into_iter().filter(|s| ok_id(&s.id) && s.stream.starts_with("https://") && !crate::music_remote::local_host(&s.stream)).collect())
    }
}

impl Catalogue for Radio {
    fn key(&self) -> &'static str { "radio" }
    fn rows(&self) -> &'static [RowName] { &ROWS }
    fn genres(&self) -> &'static [RowName] { &GENRES }

    /// Popular: the directory's order, by the listens other apps counted in the last day, without those that only talk.
    fn row(&self, ask: &dyn Ask, key: &str, _now: u64) -> Result<Vec<Found>, Trouble> {
        if key != "stations" { return Err(Trouble::Missing); }
        const TALK: [&str; 5] = ["news", "talk", "sports", "information", "religious"];
        Ok(self.stations(ask, &search_url(SERVER, "", None, 80))?.iter()
            .filter(|s| !s.tags.iter().any(|t| TALK.iter().any(|w| t.to_lowercase().contains(w)))).map(found).take(40).collect())
    }
    fn search(&self, ask: &dyn Ask, words: &str) -> Result<Vec<Found>, Trouble> { Ok(self.stations(ask, &search_url(SERVER, words, None, 25))?.iter().map(found).collect()) }
    fn album(&self, ask: &dyn Ask, id: &str) -> Result<Page, Trouble> {
        if !ok_id(id) { return Err(Trouble::Missing); }
        let s = self.stations(ask, &format!("{SERVER}/json/stations/byuuid/{id}"))?.into_iter().next().ok_or(Trouble::Missing)?;
        let song = Song { id: s.stream.clone(), title: s.name.clone(), by: s.country.clone(), seconds: None, bytes: 0, mime: format!("audio/{}", s.codec) };
        Ok(Page { found: found(&s), songs: vec![song], near: None })
    }
    fn artist(&self, _: &dyn Ask, _: &str) -> Result<Vec<Found>, Trouble> { Err(Trouble::Missing) }
    fn stream(&self, _: &Page, song: &Song) -> Option<Stream> { Some(Stream::Live { url: song.id.clone() }) }
    fn cover(&self, _: &str) -> Option<String> { None }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Table;
    use super::*;

    #[test]
    fn stations_are_those_of_music_over_an_encrypted_address() {
        let s = |n: u8, name: &str, url: &str, tags: &str| serde_json::json!({ "stationuuid": format!("0000000{n}-1111-2222-3333-444444444444"), "name": name, "url_resolved": url, "tags": tags, "country": "France", "codec": "MP3", "favicon": "https://f.test/x.png" });
        let t = Table::new([("json/stations", serde_json::json!([s(1, "Vinyl", "https://a.test/s", "jazz"), s(2, "Talk", "https://b.test/s", "News talk"),
            s(3, "Plain", "http://c.test/s", ""), s(4, "Home", "https://192.168.1.2/s", "")]).to_string())]);
        let row = Radio.row(&t, "stations", 0).unwrap();
        assert_eq!(row.iter().map(|f| (f.title.as_str(), f.cover)).collect::<Vec<_>>(), [("Vinyl", false)]);
        let p = Radio.album(&t, &row[0].id).unwrap();
        assert_eq!(Radio.stream(&p, &p.songs[0]), Some(Stream::Live { url: "https://a.test/s".into() }));
        assert_eq!(Radio.album(&t, "../x"), Err(Trouble::Missing));
        assert!(t.asked().iter().all(|u| u.starts_with(SERVER)));
    }
}
