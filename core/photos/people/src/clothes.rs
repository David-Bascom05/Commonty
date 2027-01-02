//! What somebody wears, as its colours: the shares of 64 colours under a
//! face, from a little below the chin to the chest. It says something within
//! one event alone (group.rs).
use crate::Place;

/// How many colours a side: red, green and blue in four steps each
const STEPS: usize = 4;

/// `rgb`: the picture, a byte each, without padding. Empty: nothing of it is in the picture
pub fn under(rgb: &[u8], w: usize, h: usize, face: &Place) -> Vec<f32> {
    if rgb.len() != w * h * 3 {
        return Vec::new();
    }
    let within = |v: f32, n: usize| (v * n as f32).round().clamp(0.0, n as f32) as usize;
    let (l, r) = (within(face.x - face.w * 0.4, w), within(face.x + face.w * 1.4, w));
    let (t, b) = (within(face.y + face.h * 1.35, h), within(face.y + face.h * 3.0, h));
    // less than a third of a chest says nothing
    if (b.saturating_sub(t)) as f32 <= face.h * h as f32 * 0.55 || r <= l {
        return Vec::new();
    }
    let mut n = vec![0f32; STEPS * STEPS * STEPS];
    // no more points than are needed
    let step = ((r - l).min(b - t) / 48).max(1);
    for y in (t..b).step_by(step) {
        for x in (l..r).step_by(step) {
            let at = (y * w + x) * 3;
            let c = |i: usize| f32::from(rgb[at + i]) / 256.0 * STEPS as f32 - 0.5;
            // shared between the steps on both sides, so that a little more light is no other colour
            for (r, a) in two(c(0)) {
                for (g, b) in two(c(1)) {
                    for (bl, d) in two(c(2)) {
                        n[(r * STEPS + g) * STEPS + bl] += a * b * d;
                    }
                }
            }
        }
    }
    let long = n.iter().map(|x| x * x).sum::<f32>().sqrt();
    n.iter_mut().for_each(|x| *x /= long.max(f32::MIN_POSITIVE));
    n
}

fn two(v: f32) -> [(usize, f32); 2] {
    let most = (STEPS - 1) as f32;
    let v = v.clamp(0.0, most);
    let low = v.floor();
    [(low as usize, 1.0 - (v - low)), ((low + 1.0).min(most) as usize, v - low)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_clothes_are_alike_in_other_light_and_others_are_not() {
        let (w, h) = (200, 200);
        let worn = |rgb: [u8; 3]| {
            let all: Vec<u8> = (0..w * h).flat_map(|i| if i / w > 100 { rgb.map(|c| c.saturating_add((i % 7) as u8)) } else { [200; 3] }).collect();
            under(&all, w, h, &Place { x: 0.4, y: 0.3, w: 0.15, h: 0.15 })
        };
        let like = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let red = worn([180, 30, 40]);
        assert!(like(&red, &worn([190, 38, 48])) > crate::group::DRESSED, "{}", like(&red, &worn([190, 38, 48])));
        assert!(like(&red, &worn([30, 40, 170])) < 0.5 && like(&red, &worn([120, 20, 30])) < crate::group::DRESSED);
        let p = Place { x: 0.4, y: 0.85, w: 0.15, h: 0.15 };
        assert!(under(&vec![0; w * h * 3], w, h, &p).is_empty(), "cut off at the chin");
        assert!(under(&[], w, h, &p).is_empty());
    }
}
