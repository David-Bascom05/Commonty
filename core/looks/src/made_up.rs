//! A model of a few kilobytes for tests, in the files' own form
//! (`convert.py`): nobody taught it, its numbers are set by hand. It sees
//! how red, green and blue a picture is and knows those three words, in
//! English and German; any other word means nothing to it. So every part
//! from the engine's process to a search can be tried where the real
//! model's files are not.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const WIDE: usize = 32;
const PATCH: usize = 8;
/// four patches, and a line of eight pieces
const PATCHES: usize = 4;
const LINE: usize = 8;
const SEEN: [[&str; 2]; 3] = [["red", "rot"], ["green", "grün"], ["blue", "blau"]];

type Tensors = BTreeMap<String, (Vec<usize>, u32, Vec<u8>)>;

fn plain(shape: &[usize], of: impl Fn(usize) -> f32) -> (Vec<usize>, u32, Vec<u8>) {
    (shape.to_vec(), 0, (0..shape.iter().product()).flat_map(|i| of(i).to_le_bytes()).collect())
}

/// `same`: what comes in goes out; else nothing does
fn linear(to: &mut Tensors, name: &str, from: usize, out: usize, same: bool) {
    to.insert(format!("{name}.weight"), plain(&[out, from], |i| f32::from(same && i / from == i % from)));
    to.insert(format!("{name}.bias"), plain(&[out], |_| 0.0));
}

fn norm(to: &mut Tensors, name: &str) {
    to.insert(format!("{name}.weight"), plain(&[WIDE], |_| 1.0));
    to.insert(format!("{name}.bias"), plain(&[WIDE], |_| 0.0));
}

/// Every place looks at all alike, and what it sees goes on
fn part(to: &mut Tensors, at: &str) {
    for (k, same) in [("q", false), ("k", false), ("v", true), ("out", true)] {
        linear(to, &format!("{at}{k}"), WIDE, WIDE, same);
    }
    linear(to, &format!("{at}up"), WIDE, WIDE * 4, false);
    linear(to, &format!("{at}down"), WIDE * 4, WIDE, false);
}

fn net(long: usize) -> Tensors {
    let mut to = Tensors::new();
    part(&mut to, "0.");
    for n in ["0.norm1", "0.norm2", "norm"] {
        norm(&mut to, n);
    }
    to.insert("places".into(), plain(&[long, WIDE], |_| 0.0));
    to
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u64).to_le_bytes());
    out.extend(s.as_bytes());
}

/// GGUF 3, as `convert.py` writes it
fn write(path: &Path, part: &str, long: usize, tensors: &Tensors) {
    let mut out = b"GGUF".to_vec();
    let numbers = [("looks.layers", 1), ("looks.heads", 1), ("looks.wide", WIDE), ("looks.long", long), ("looks.patch", PATCH)];
    out.extend(3u32.to_le_bytes());
    out.extend((tensors.len() as u64).to_le_bytes());
    out.extend((numbers.len() as u64 + 2).to_le_bytes());
    for (k, v) in [("general.architecture", "commonty-looks"), ("looks.part", part)] {
        text(&mut out, k);
        out.extend(8u32.to_le_bytes());
        text(&mut out, v);
    }
    for (k, v) in numbers {
        text(&mut out, k);
        out.extend(4u32.to_le_bytes());
        out.extend((v as u32).to_le_bytes());
    }
    let (mut at, mut bodies) = (0u64, Vec::new());
    for (name, (shape, kind, body)) in tensors {
        text(&mut out, name);
        out.extend((shape.len() as u32).to_le_bytes());
        shape.iter().rev().for_each(|n| out.extend((*n as u64).to_le_bytes()));
        out.extend(kind.to_le_bytes());
        out.extend(at.to_le_bytes());
        bodies.extend(body);
        bodies.resize(bodies.len().next_multiple_of(32), 0);
        at = bodies.len() as u64;
    }
    out.resize(out.len().next_multiple_of(32), 0);
    out.extend(bodies);
    std::fs::write(path, out).expect("the made-up model is written");
}

/// Its two files, written into `folder`: the pictures' and the words'
pub fn model(folder: &Path) -> (PathBuf, PathBuf) {
    let (pictures, words) = (folder.join("pictures.gguf"), folder.join("words.gguf"));
    let mut to = net(PATCHES);
    let dots = PATCH * PATCH;
    // the mean of a patch's red goes to the first number, of its green to the second, of its blue to the third
    to.insert("patch.weight".into(), plain(&[WIDE, 3 * dots], |i| if i / (3 * dots) == i % (3 * dots) / dots { 1.0 / dots as f32 } else { 0.0 }));
    to.insert("patch.bias".into(), plain(&[WIDE], |_| 0.0));
    to.insert("head.probe".into(), plain(&[1, WIDE], |_| 0.0));
    part(&mut to, "head.");
    norm(&mut to, "head.norm");
    write(&pictures, "pictures", PATCHES, &to);

    let mut to = net(LINE);
    linear(&mut to, "head", WIDE, WIDE, true);
    let mut list: Vec<(u8, String)> = ["<pad>", "<eos>", "<bos>", "<unk>"].iter().map(|t| (3, t.to_string())).collect();
    list.extend((0..=255u8).map(|b| (6, format!("<0x{b:02X}>"))));
    let mut means: Vec<Option<usize>> = vec![None; list.len()];
    // a word is joined letter by letter, so its beginnings are pieces too
    for (n, word) in SEEN.iter().enumerate().flat_map(|(n, w)| w.iter().map(move |w| (n, w))) {
        for (to, _) in word.char_indices().skip(1).chain([(word.len(), ' ')]) {
            let piece = &word[..to];
            if piece.chars().count() > 1 && !list.iter().any(|(_, t)| t == piece) {
                list.push((1, piece.into()));
                means.push((piece == *word).then_some(n));
            }
        }
    }
    let body: Vec<u8> = list.iter().flat_map(|(kind, t)| [vec![*kind], (t.len() as u16).to_le_bytes().to_vec(), t.as_bytes().to_vec()].concat()).collect();
    to.insert("pieces".into(), (vec![body.len()], 24, body));
    // ggml's Q8_0: a scale in two bytes (1.0), and 32 whole numbers
    let rows: Vec<u8> = means.iter().flat_map(|m| [vec![0x00, 0x3c], (0..WIDE).map(|i| u8::from(*m == Some(i)) * 100).collect()].concat()).collect();
    to.insert("rows".into(), (vec![means.len(), WIDE], 8, rows));
    write(&words, "words", LINE, &to);
    (pictures, words)
}

#[cfg(test)]
mod tests {
    use crate::model::{Pictures, Words};
    use crate::vectors::{Many, Small};

    fn plain(rgb: [u8; 3]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(20, 20, image::Rgb(rgb)).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn the_made_up_model_finds_a_colour_by_its_word() {
        let dir = tempfile::tempdir().unwrap();
        let (p, w) = super::model(dir.path());
        let (mut p, mut w) = (Pictures::open(&p, false, 1).unwrap(), Words::open(&w, 1).unwrap());
        let mut many = Many::new(super::WIDE);
        for c in [[250, 10, 10], [10, 250, 10], [10, 10, 250]] {
            assert!(many.push(&p.vector(&plain(c)).unwrap()));
        }
        let mut near = |line: &str| -> Option<Vec<f32>> { w.vector(line).ok().map(|v: Small| many.near(&v, 1)) };
        for (n, line) in [(0, "red"), (1, "green"), (2, "Blue"), (0, "rot"), (1, "grün"), (2, "blau")] {
            let likes = near(line).unwrap();
            for (i, l) in likes.iter().enumerate() {
                assert!(if i == n { *l > 0.3 } else { *l < 0.0 }, "{line}: {likes:?}");
            }
        }
        // a word it does not know is like nothing
        assert!(near("dog").is_none_or(|l| l.iter().all(|l| l.abs() < 0.05)));
    }
}
