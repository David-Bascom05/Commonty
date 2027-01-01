//! Which of the things found have the colour that was asked for. The model of
//! words knows "car" well and "red" badly: of four frisbees all are "the yellow
//! frisbee" to it. So the colour is looked at, pixel by pixel, in what was cut out.
use commonty_photos_select::{Found, Mask};

const NAMES: [&str; 11] = ["red", "orange", "yellow", "green", "blue", "purple", "pink", "brown", "white", "black", "grey"];
/// What one person calls red another calls pink: a neighbour counts half.
const NEAR: [&[usize]; 11] = [&[1, 6], &[0, 2, 7], &[1, 3], &[2], &[5], &[4, 6], &[0, 5], &[1], &[10], &[10], &[8, 9]];
/// This much of a thing has the colour, or it is not called by it.
const LEAST: f32 = 0.12;
/// Shade and shine are on everything, so black, white and grey need more.
const LEAST_GREY: f32 = 0.25;
/// And no less than this part of what the one that fits best has.
const BESIDE: f32 = 0.6;
/// Called by a colour they do not have.
const SAID_ONLY: [&str; 6] = ["wine", "tea", "juice", "light", "lights", "pepper"];

/// The colour a name begins with, where something is named after it.
pub(crate) fn asked(name: &str) -> Option<usize> {
    let words: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
    let (first, last) = (words.first()?, words.last()?);
    if words.len() < 2 || SAID_ONLY.contains(&last.as_str()) { return None; }
    NAMES.iter().position(|n| n == first).or(match first.as_str() { "gray" | "silver" => Some(10), "golden" => Some(2), "violet" => Some(5), _ => None })
}

// what a pixel in sRGB is called
fn called([r, g, b]: [f32; 3]) -> usize {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let c = most - least;
    let s = if most > 0.0 { c / most } else { 0.0 };
    if most < 0.18 { return 9; }
    if s < 0.18 || c < 0.07 { return if most > 0.72 { 8 } else if most < 0.3 { 9 } else { 10 }; }
    let h = 60.0 * if most == r { ((g - b) / c).rem_euclid(6.0) } else if most == g { (b - r) / c + 2.0 } else { (r - g) / c + 4.0 };
    match h {
        h if !(14.0..340.0).contains(&h) => if s < 0.5 && most > 0.65 { 6 } else { 0 },
        h if h < 46.0 && (most < 0.6 || s < 0.45) => 7,
        h if h < 40.0 => 1,
        h if h < 68.0 => 2,
        h if h < 165.0 => 3,
        h if h < 258.0 => 4,
        h if h < 300.0 => 5,
        _ => 6,
    }
}

// how much of what is selected has the colour; `rgb` is the photo made small
fn part(rgb: &[[f32; 3]], w: usize, h: usize, m: &Mask, colour: usize) -> f32 {
    let (mut all, mut has) = (0u32, 0.0);
    for (i, p) in rgb.iter().enumerate() {
        if m.at(((i % w) as f32 + 0.5) / w as f32, ((i / w) as f32 + 0.5) / h as f32) < 0.5 { continue; }
        let c = called(*p);
        all += 1;
        if c == colour { has += 1.0; } else if NEAR[colour].contains(&c) { has += 0.5; }
    }
    if all == 0 { 0.0 } else { has / all as f32 }
}

/// Of the things found, those of the colour: none where none has it.
pub(crate) fn of_colour(found: Vec<Found>, colour: usize, rgb: &[[f32; 3]], w: usize, h: usize) -> Vec<Found> {
    let parts: Vec<f32> = found.iter().map(|f| part(rgb, w, h, &f.mask, colour)).collect();
    let least = (parts.iter().copied().fold(0.0, f32::max) * BESIDE).max(if colour >= 8 { LEAST_GREY } else { LEAST });
    found.into_iter().zip(parts).filter(|(_, p)| *p >= least).map(|(f, _)| f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // five things in a row, each in a colour of its own and in shade at its foot
    fn row(colours: &[[f32; 3]]) -> (Vec<[f32; 3]>, usize, usize, Vec<Found>) {
        let (w, h) = (10 * colours.len(), 10);
        let rgb = (0..w * h).map(|i| colours[i % w / 10].map(|v| if i / w > 7 { v * 0.1 } else { v })).collect();
        let found = (0..colours.len()).map(|k| Found { name: k.to_string(), sure: 0.5, mask: Mask::new(w as u32, h as u32, (0..w * h).map(|i| if i % w / 10 == k { 255 } else { 0 }).collect()).unwrap() }).collect();
        (rgb, w, h, found)
    }
    fn of(name: &str, colours: &[[f32; 3]]) -> Vec<String> {
        let (rgb, w, h, found) = row(colours);
        of_colour(found, asked(name).unwrap(), &rgb, w, h).into_iter().map(|f| f.name).collect()
    }

    const CARS: [[f32; 3]; 5] = [[0.8, 0.1, 0.1], [0.1, 0.2, 0.7], [0.9, 0.9, 0.92], [0.1, 0.1, 0.11], [0.85, 0.75, 0.1]];

    #[test]
    fn the_red_car_is_the_red_one() {
        for (name, which) in [("red car", "0"), ("blue car", "1"), ("white car", "2"), ("black car", "3"), ("Yellow cars", "4")] { assert_eq!(of(name, &CARS), [which], "{name}"); }
        assert!(of("green car", &CARS[..4]).is_empty(), "there is none, and another is not it");
        assert!(of("black car", &[CARS[0], CARS[2]]).is_empty(), "shade is on every car");
        assert_eq!(of("red car", &[CARS[0], CARS[0], CARS[1]]), ["0", "1"], "both");
    }

    #[test]
    fn only_a_things_own_colour_is_looked_at() {
        for name in ["car", "red", "orange", "white wine", "green tea", "redhead girl", "traffic light"] { assert_eq!(asked(name), None, "{name}"); }
        assert_eq!((asked("gray cat"), asked("Red car")), (Some(10), Some(0)));
    }
}
