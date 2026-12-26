//! What a file's own name says of a song without a title tag: "03 - Artist -
//! Title.mp3" taken apart where that is plain to see, the whole name where
//! it is not (music.md, Import).
use super::Tags;

impl Tags {
    /// Fills a missing title from the file's name, and the artist and track
    /// number with it where they too are missing. Tags that are there stay.
    pub fn fill_from_name(&mut self, file: &str) {
        if self.title.as_ref().is_some_and(|t| !t.trim().is_empty()) { return; }
        let stem = match file.rsplit_once('.') {
            Some((s, end)) if !s.trim().is_empty() && (1..=5).contains(&end.len()) && end.bytes().all(|b| b.is_ascii_alphanumeric()) => s,
            _ => file,
        };
        let words = |s: &str| s.split(|c: char| c == '_' || c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        let name = words(stem).replace(" – ", " - ");
        let (number, rest) = leading_number(&name).map_or((None, name.as_str()), |(n, r)| (Some(n), r));
        let known = !self.artists.is_empty();
        let (artist, title) = match rest.split_once(" - ") {
            // one dash and no more: with two it could be an album's name, and which is which is a guess
            Some((a, t)) if !t.contains(" - ") && a.chars().any(char::is_alphabetic) && (!known || self.artists.iter().any(|x| x.to_lowercase() == a.to_lowercase())) => (Some(a), t),
            _ => (None, rest),
        };
        if title.is_empty() { return; }
        self.title = Some(title.into());
        if let (Some(a), false) = (artist, known) { self.artists = vec![a.into()]; }
        if self.track.is_none() { self.track = number; }
    }
}

// "03 Title", "3. Title", "3 - Title", "03-Title": a number of a list, and what follows it. Not
// "99 Problems", "1999", "7 rings" or "1-800-273-8255": there it is the title's own
fn leading_number(name: &str) -> Option<(u16, &str)> {
    let digits = name.bytes().take_while(u8::is_ascii_digit).count();
    let (n, rest) = name.split_at(digits);
    let listed = n.starts_with('0');
    let mark = rest.trim_start_matches(' ').trim_start_matches(['-', '.', ')']);
    let spaced = mark.starts_with(' ');
    let marked = rest.starts_with(". ") || rest.starts_with(") ") || rest.starts_with(" - ");
    if !(1..=3).contains(&digits) || (digits == 3 && !listed) || !(marked || (listed && (spaced || (mark.len() < rest.len() && !mark.starts_with(|c: char| c.is_ascii_digit()))))) { return None; }
    let title = mark.trim_start();
    n.parse().ok().filter(|n| *n > 0 && !title.is_empty()).map(|n| (n, title))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(file: &str) -> (String, String, Option<u16>) {
        let mut t = Tags::default();
        t.fill_from_name(file);
        (t.title.unwrap_or_default(), t.artists.join(", "), t.track)
    }

    #[test]
    fn a_name_is_taken_apart_only_where_it_is_plain() {
        for (file, title, artist, track) in [
            ("Harbour_Lights.mp3", "Harbour Lights", "", None),
            ("03 Harbour Lights.flac", "Harbour Lights", "", Some(3)),
            ("03-harbour_lights.mp3", "harbour lights", "", Some(3)),
            ("3. Harbour Lights.mp3", "Harbour Lights", "", Some(3)),
            ("12 - The Low Tide Choir - Harbour Lights.m4a", "Harbour Lights", "The Low Tide Choir", Some(12)),
            ("The_Low_Tide_Choir_-_Harbour_Lights.ogg", "Harbour Lights", "The Low Tide Choir", None),
            ("Theo Brandt – Small Hours.opus", "Small Hours", "Theo Brandt", None),
            ("05 - 11.mp3", "11", "", Some(5)),
            // the title's own numbers, dots and dashes
            ("99 Problems.mp3", "99 Problems", "", None),
            ("1999.mp3", "1999", "", None),
            ("1-800-273-8255.mp3", "1-800-273-8255", "", None),
            ("Mr. Blue.mp3", "Mr. Blue", "", None),
            ("Mr. Blue Sky", "Mr. Blue Sky", "", None),
            ("Up-beat.mp3", "Up-beat", "", None),
            ("Choir - Night Ferry - Rope and Rail.mp3", "Choir - Night Ferry - Rope and Rail", "", None),
            ("Track 01.mp3", "Track 01", "", None),
            ("01.mp3", "01", "", None),
            ("Ночь - Паром.mp3", "Паром", "Ночь", None),
            (".mp3", ".mp3", "", None),
            ("___.mp3", "", "", None),
            ("", "", "", None),
        ] {
            assert_eq!(named(file), (title.to_string(), artist.to_string(), track), "{file}");
        }
    }

    #[test]
    fn tags_that_are_there_stay() {
        let mut t = Tags { title: Some("Kept".into()), ..Default::default() };
        t.fill_from_name("03 A - B.mp3");
        assert_eq!((t.title.as_deref(), t.artists.len(), t.track), (Some("Kept"), 0, None));
        // an artist known: the name's is left out if it is the same, and the name is left whole if not
        let choir = || Tags { artists: vec!["The Choir".into()], track: Some(9), ..Default::default() };
        let (mut same, mut other) = (choir(), choir());
        same.fill_from_name("03 the choir - Lights.mp3");
        other.fill_from_name("Low - Lights.mp3");
        assert_eq!((same.title.as_deref(), same.track), (Some("Lights"), Some(9)));
        assert_eq!((other.title.as_deref(), other.artists.join("")), (Some("Low - Lights"), "The Choir".into()));
    }
}
