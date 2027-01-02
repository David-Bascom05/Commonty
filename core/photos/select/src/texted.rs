//! Text in a photo, by name or ready: another program of ours says where its
//! lines are, `letters` what of them is ink. Only places come from that reader.
//! What the text says never gets here, so it can ask for nothing.
use crate::{letters, Ask, Found, Mask, Picture, Reading, Ready, Why};
use commonty_photos_core::recipe::Point;

/// A photo with more lines than this is a page: it is taken out by hand.
const MOST: usize = 300;

/// What a finder answers, and text beside it. `lines`: the four corners of
/// each line, round, from 0 to 1 of the photo as taken; asked only for text.
pub struct Texted<'a> {
    pub reading: &'a dyn Reading,
    pub picture: &'a Picture,
    pub lines: &'a (dyn Fn() -> Result<Vec<[Point; 4]>, Why> + Sync),
}

// whether words name text, and what it stands on: "the text on the wall"
fn named(words: &str) -> Option<Option<String>> {
    let low = words.trim().to_lowercase();
    let low = ["all the ", "all ", "the ", "any "].iter().find_map(|a| low.strip_prefix(a)).unwrap_or(&low);
    let rest = ["text", "writing", "letters", "lettering", "words"].iter().find_map(|n| low.strip_prefix(n))?;
    if rest.is_empty() { return Some(None); }
    let on = [" on ", " in "].iter().find_map(|o| rest.strip_prefix(o))?.trim();
    let on = ["the ", "a ", "an ", "this "].iter().find_map(|a| on.strip_prefix(a)).unwrap_or(on);
    Some((!matches!(on, "photo" | "picture" | "image" | "")).then(|| on.into()))
}

impl Reading for Texted<'_> {
    fn find(&self, ask: &Ask) -> Result<Vec<Found>, Why> {
        let on = match ask { Ask::Ready(Ready::Text) => None, Ask::Words(w) => match named(w) { Some(on) => on, None => return self.reading.find(ask) }, _ => return self.reading.find(ask) };
        let all = (self.lines)()?;
        if all.len() > MOST { return Err(Why::Failed("there is too much text in this photo: outline what should go".into())); }
        let ground = match on { Some(on) if !all.is_empty() => Some(self.reading.find(&Ask::Words(on))?), _ => None };
        let mut out = vec![];
        for line in all {
            let mid = line.iter().fold((0.0, 0.0), |s, p| (s.0 + p.x / 4.0, s.1 + p.y / 4.0));
            if ground.as_ref().is_some_and(|g| !g.iter().any(|f| f.mask.at(mid.0, mid.1) >= 0.5)) { continue; }
            let mask = letters(self.picture, &line)?;
            if !mask.is_empty() { out.push(Found { name: "text".into(), sure: 1.0, mask }); }
        }
        Ok(out)
    }
    fn ahead(&self) { self.reading.ahead(); }
    fn mend(&self, now: &Mask, places: &[(Point, bool)]) -> Result<Option<Mask>, Why> { self.reading.mend(now, places) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Finder, How, Plain, Selecting};

    // two dark bars, as two lines of writing; the upper one on a red board
    fn page() -> Picture {
        Picture::new(200, 200, (0..40_000).map(|i| {
            let (x, y) = (i % 200, i / 200);
            if (20..120).contains(&x) && ((40..50).contains(&y) || (140..150).contains(&y)) && x % 10 < 5 { [0.01; 3] } else if y < 80 { [0.6, 0.05, 0.05] } else { [0.7; 3] }
        }).collect()).unwrap()
    }
    fn line(y: f32) -> [Point; 4] { [(0.1, y), (0.6, y), (0.6, y + 0.05), (0.1, y + 0.05)].map(|(x, y)| Point { x, y }) }

    // a finder that knows one thing, the board
    struct Board;
    impl Reading for Board {
        fn find(&self, ask: &Ask) -> Result<Vec<Found>, Why> {
            let Ask::Words(w) = ask else { return Err(Why::NeedsModel) };
            Ok(if w == "board" { vec![Found { name: "board".into(), sure: 1.0, mask: Mask::new(200, 200, (0..40_000).map(|i| if i < 16_000 { 255 } else { 0 }).collect())? }] } else { vec![] })
        }
    }

    #[test]
    fn all_the_text_or_what_stands_on_a_thing() {
        let p = page();
        let both = || Ok(vec![line(0.2), line(0.7)]);
        let t = Texted { reading: &Board, picture: &p, lines: &both };
        for ask in [Ask::Ready(Ready::Text), Ask::Words("the text".into()), Ask::Words("all text in the photo".into())] { assert_eq!(t.find(&ask).unwrap().len(), 2, "{ask:?}"); }
        let one = t.find(&Ask::Words("the text on the board".into())).unwrap();
        assert!(one.len() == 1 && one[0].mask.at(0.11, 0.22) > 0.5 && one[0].mask.at(0.11, 0.72) < 0.5);
        assert!(t.find(&Ask::Words("writing on the wall".into())).unwrap().is_empty(), "no wall, no writing on it");
        assert!(t.find(&Ask::Words("textbook".into())).unwrap().is_empty(), "a thing, and not text");
        // each line is one thing, which a tap takes off
        let mut s = Selecting::new("p", p.clone()).unwrap();
        assert_eq!(s.ask(&t, Ask::Ready(Ready::Text), How::New).unwrap(), 2);
    }

    #[test]
    fn nothing_is_read_unless_text_is_asked_for() {
        let p = page();
        let never = || panic!("read");
        let plain = Plain.read(&p).unwrap();
        let t = Texted { reading: &*plain, picture: &p, lines: &never };
        assert!(t.find(&Ask::Point(Point { x: 0.5, y: 0.5 })).is_ok());
        let none = || Err(Why::NeedsModel);
        assert_eq!(Texted { lines: &none, ..t }.find(&Ask::Ready(Ready::Text)).err(), Some(Why::NeedsModel));
        let many = || Ok(vec![line(0.2); MOST + 1]);
        assert!(Texted { reading: &Board, picture: &p, lines: &many }.find(&Ask::Ready(Ready::Text)).is_err());
    }
}
