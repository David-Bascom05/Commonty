//! A picture read: the first network finds the lines, each is laid straight, the second reads it
use crate::find::{self, Box};
use crate::letters::Letters;
use crate::order::order;
use crate::{straight, Line, Picture, Text};

/// Numbers in the shape a network gave them, the last dimension the closest together
pub struct Given {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

/// One network, ready to run
pub trait Net: Send {
    /// `input` is one picture: 3 (blue, green, red) by height by width. None: it was told to give up
    fn run(&mut self, height: usize, width: usize, input: &[f32]) -> Result<Option<Given>, String>;
}

/// The model: it can be exchanged for another that works in the same two steps
pub struct Reader {
    pub finds: std::boxed::Box<dyn Net>,
    /// as many lines are read at once
    pub reads: Vec<std::boxed::Box<dyn Net>>,
    pub letters: Letters,
}

/// How carefully a picture is looked at
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// the picture's longer side as the lines are looked for, in points
    pub longest: usize,
    /// the same when it is looked at again for letters the first look was too small for
    pub closer: Option<usize>,
}

impl Default for Look {
    fn default() -> Look {
        Look { longest: 960, closer: Some(1280) }
    }
}

/// How high the second network wants a line
const HIGH: usize = 48;
/// and how wide at least, the rest of a shorter one left empty
const WIDE: usize = 320;
/// The widest line, in points of its height
const WIDEST: usize = 3200;
/// Of a picture the most lines are read
const LINES: usize = 1000;
/// Less sure than this, a line is no text
const TEXT: f32 = 0.5;
/// Less sure than this, a line is tried the other way up too
const DOUBT: f32 = 0.8;

/// The next larger number the networks halve five times
fn whole(n: f32) -> usize {
    ((n / 32.0).round() as usize).max(1) * 32
}

impl Reader {
    /// The text in `picture`. None: a network was told to give up
    pub fn read(&mut self, picture: Picture, look: Look) -> Result<Option<Text>, String> {
        let (w, h) = (picture.width as f32, picture.height as f32);
        let Some(mut boxes) = self.seen(picture, look.longest)? else { return Ok(None) };
        // letters small in the picture show only when it is larger, and lines that stand close run together in one look or the other
        if let Some(closer) = look.closer.filter(|c| *c > look.longest && (look.longest as f32) < 2.0 * w.max(h)) {
            let Some(more) = self.seen(picture, closer)? else { return Ok(None) };
            boxes = find::both(boxes, more);
        }
        boxes.truncate(LINES);
        let sorted: Vec<Box> = order(&boxes).into_iter().map(|i| boxes[i]).collect();
        let Some(read) = self.lines(picture, &sorted)? else { return Ok(None) };
        let parts = |c: [[f32; 2]; 4]| c.map(|[x, y]| [(x / w).clamp(0.0, 1.0), (y / h).clamp(0.0, 1.0)]);
        let lines = read.into_iter().filter(|l| l.2 >= TEXT && !l.0.trim().is_empty()).map(|(text, ends, sure, corners)| Line { text, ends, sure, corners: parts(corners) }).collect();
        Ok(Some(Text { lines }))
    }

    /// Where lines are in `picture`, its longer side made `longest`. None: told to give up
    fn seen(&mut self, picture: Picture, longest: usize) -> Result<Option<Vec<Box>>, String> {
        let (w, h) = (picture.width as f32, picture.height as f32);
        // a small picture is looked at larger: small letters are found badly
        let scale = (longest as f32 / w.max(h)).min(2.0);
        let (width, height) = (whole(w * scale), whole(h * scale));
        let small = straight::sized(picture, width, height);
        let Some(mut found) = self.find(&small, width, height)? else { return Ok(None) };
        // letters on their side are found badly, and in pieces: a picture that seems to have some is looked at turned too
        if found.iter().any(|b| !b.across() && b.long()) {
            let turned: Vec<f32> = (0..width).flat_map(|x| (0..height).rev().flat_map(move |y| (0..3).map(move |c| (y * width + x) * 3 + c))).map(|i| small[i]).collect();
            let Some(on_side) = self.find(&turned, height, width)? else { return Ok(None) };
            for b in on_side.into_iter().filter(|b| b.across() && b.long()) {
                let back = Box { middle: [b.middle[1], height as f32 - b.middle[0]], along: [b.along[1], -b.along[0]], half: b.half };
                let lies_in = |o: &Box| back.holds(o.middle);
                if !found.iter().any(|o| o.across() && o.long() && lies_in(o)) {
                    found.retain(|o| !lies_in(o));
                    found.push(back);
                }
            }
        }
        let (sx, sy) = (w / width as f32, h / height as f32);
        Ok(Some(found.into_iter().map(|b| stretched(b, sx, sy)).collect()))
    }

    /// Where lines are in a picture already made the right size. None: told to give up
    fn find(&mut self, rgb: &[f32], width: usize, height: usize) -> Result<Option<Vec<Box>>, String> {
        let (mean, apart) = ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
        let Some(said) = self.finds.run(height, width, &planes(rgb, mean, apart))? else { return Ok(None) };
        if said.data.len() != width * height {
            return Err("the model that finds lines gave something else".into());
        }
        Ok(Some(find::boxes(&said.data, width, height)))
    }

    /// Each box's text, several at once
    #[allow(clippy::type_complexity)]
    fn lines(&mut self, picture: Picture, boxes: &[Box]) -> Result<Option<Vec<(String, Vec<f32>, f32, [[f32; 2]; 4])>>, String> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let letters = &self.letters;
        let work = |net: &mut std::boxed::Box<dyn Net>| {
            let mut out = Vec::new();
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(b) = boxes.get(i) else { return Ok(Some(out)) };
                let Some(read) = line(net.as_mut(), letters, picture, b)? else { return Ok(None) };
                out.push((i, read));
            }
        };
        let done: Vec<Result<Option<Vec<_>>, String>> = std::thread::scope(|s| {
            let all: Vec<_> = self.reads.iter_mut().map(|net| s.spawn(|| work(net))).collect();
            all.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("the reader failed".into()))).collect()
        });
        let mut all = Vec::new();
        for part in done {
            match part? {
                Some(part) => all.extend(part),
                None => return Ok(None),
            }
        }
        all.sort_by_key(|(i, _)| *i);
        Ok(Some(all.into_iter().map(|(_, l)| l).collect()))
    }
}

/// A box in a picture of another size
fn stretched(b: Box, sx: f32, sy: f32) -> Box {
    let [x, y] = [b.along[0] * sx, b.along[1] * sy];
    let long = x.hypot(y);
    let high = (b.along[1] * sx).hypot(b.along[0] * sy);
    Box { middle: [b.middle[0] * sx, b.middle[1] * sy], along: [x / long, y / long], half: [b.half[0] * long, b.half[1] * high] }
}

/// Points as a network takes them: blue, then green, then red
fn planes(rgb: &[f32], mean: [f32; 3], apart: [f32; 3]) -> Vec<f32> {
    (0..3).flat_map(|c| rgb.iter().skip(2 - c).step_by(3).map(move |v| (v / 255.0 - mean[c]) / apart[c])).collect()
}

type Read = (String, Vec<f32>, f32, [[f32; 2]; 4]);

fn line(net: &mut dyn Net, letters: &Letters, picture: Picture, b: &Box) -> Result<Option<Read>, String> {
    let corners = b.corners();
    let Some(first) = one(net, letters, picture, corners)? else { return Ok(None) };
    if first.2 >= DOUBT {
        return Ok(Some(first));
    }
    let [p, q, r, s] = corners;
    let Some(turned) = one(net, letters, picture, [r, s, p, q])? else { return Ok(None) };
    Ok(Some(if turned.2 > first.2 && turned.0.chars().count() * 2 > first.0.chars().count() { turned } else { first }))
}

fn one(net: &mut dyn Net, letters: &Letters, picture: Picture, corners: [[f32; 2]; 4]) -> Result<Option<Read>, String> {
    let apart = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]).max(1.0);
    let [a, b, _, d] = corners;
    let width = ((HIGH as f32 * apart(a, b) / apart(a, d)).ceil() as usize).clamp(8, WIDEST);
    // the engine keeps what it made ready for one width: few of them
    let all = width.max(WIDE).next_multiple_of(32);
    let laid = planes(&straight::line(picture, corners, width, HIGH), [0.5; 3], [0.5; 3]);
    let mut input = vec![0f32; 3 * HIGH * all];
    laid.chunks_exact(width).zip(input.chunks_exact_mut(all)).for_each(|(from, to)| to[..width].copy_from_slice(from));
    let Some(said) = net.run(HIGH, all, &input)? else { return Ok(None) };
    let strips = said.data.len() / letters.len();
    let (text, ends, sure) = letters.line(&said.data, strips).ok_or("the model that reads lines knows other characters than its list")?;
    // parts of the line, not of what was given with it
    let ends = ends.iter().map(|e| (e * all as f32 / width as f32).min(1.0)).collect();
    Ok(Some((text, ends, sure, corners)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finds one line where the picture is dark, and reads its width as letters
    struct Finds;
    impl Net for Finds {
        fn run(&mut self, height: usize, width: usize, input: &[f32]) -> Result<Option<Given>, String> {
            assert_eq!(input.len(), 3 * height * width);
            let data = input[..width * height].iter().map(|v| if *v < 0.0 { 0.95 } else { 0.02 }).collect();
            Ok(Some(Given { shape: vec![1, 1, height, width], data }))
        }
    }

    struct Reads(f32);
    impl Net for Reads {
        fn run(&mut self, height: usize, width: usize, input: &[f32]) -> Result<Option<Given>, String> {
            assert!(height == 48 && width.is_multiple_of(32) && input.len() == 3 * height * width);
            let strips = width / 8;
            let data = (0..strips).flat_map(|t| if t % 2 == 1 && t < 20 { [0.0, self.0, 0.0] } else { [1.0, 0.0, 0.0] }).collect();
            Ok(Some(Given { shape: vec![1, strips, 3], data }))
        }
    }

    struct Stopped;
    impl Net for Stopped {
        fn run(&mut self, _: usize, _: usize, _: &[f32]) -> Result<Option<Given>, String> {
            Ok(None)
        }
    }

    fn page() -> Vec<u8> {
        let mut rgb = vec![255u8; 640 * 480 * 3];
        for y in 100..120 {
            rgb[(y * 640 + 200) * 3..(y * 640 + 400) * 3].fill(0);
        }
        rgb
    }

    fn reader(reads: Vec<std::boxed::Box<dyn Net>>) -> Reader {
        Reader { finds: std::boxed::Box::new(Finds), reads, letters: Letters::read("character_dict:\n- x\n").unwrap() }
    }

    #[test]
    fn a_line_comes_out_with_its_place_in_the_picture() {
        let rgb = page();
        let mut r = reader(vec![std::boxed::Box::new(Reads(0.9)), std::boxed::Box::new(Reads(0.9))]);
        let text = r.read(Picture::of(640, 480, &rgb).unwrap(), Look::default()).unwrap().unwrap();
        assert_eq!(text.joined(), "xxxxxxxxxx");
        let [a, _, c, _] = text.lines[0].corners;
        assert!(a[0] > 0.28 && a[0] < 200.0 / 640.0 && a[1] < 100.0 / 480.0 && a[1] > 0.16, "{a:?}");
        assert!(c[0] > 400.0 / 640.0 && c[0] < 0.66 && c[1] > 120.0 / 480.0 && c[1] < 0.3, "{c:?}");
        let [p, q, ..] = text.lines[0].part(2, 4);
        assert!(p[0] > a[0] && q[0] > p[0] && q[0] < c[0]);
    }

    #[test]
    fn what_it_is_unsure_of_is_no_text_and_a_stop_is_no_error() {
        let rgb = page();
        let picture = Picture::of(640, 480, &rgb).unwrap();
        assert!(reader(vec![std::boxed::Box::new(Reads(0.4))]).read(picture, Look::default()).unwrap().unwrap().lines.is_empty());
        assert_eq!(reader(vec![std::boxed::Box::new(Stopped)]).read(picture, Look::default()), Ok(None));
    }
}
