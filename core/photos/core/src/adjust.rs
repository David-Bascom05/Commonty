//! Adjust's tools that are more than one slider, as the edit keeps them
//! (photos.md, Adjust: the spec), each held to what it takes.
use crate::tools::Tool;
use serde_json::Value;

/// A curve's points, each from 0 to 1 both ways, from left to right.
pub type Curve = Vec<[f32; 2]>;
/// For light, and for red, green and blue; an empty one changes nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curves { pub light: Curve, pub each: [Curve; 3] }
pub const CURVES: [&str; 4] = ["light", "red", "green", "blue"];
/// The most points one curve has, and how near two may stand.
pub const MOST_POINTS: usize = 16;
const APART: f32 = 0.005;

/// `{ "light": [[x, y], ...], "red": ..., "green": ..., "blue": ... }`
pub fn curves(t: &Tool) -> Result<Curves, String> {
    if let Some(k) = t.set.keys().find(|k| !CURVES.contains(&k.as_str())) { return Err(format!("no curve named {k}")); }
    let one = |n: &str| -> Result<Curve, String> {
        let Some(v) = t.set.get(n) else { return Ok(Vec::new()) };
        let at = |v: &Value| v.as_f64().map(|v| v as f32).filter(|v| (0.0..=1.0).contains(v));
        let points: Curve = v.as_array().and_then(|a| a.iter().map(|p| match p.as_array()?.as_slice() { [x, y] => Some([at(x)?, at(y)?]), _ => None }).collect()).ok_or("points, each two numbers from 0 to 1")?;
        if !(2..=MOST_POINTS).contains(&points.len()) { return Err(format!("from 2 to {MOST_POINTS} points a curve")); }
        if points.windows(2).any(|w| w[1][0] - w[0][0] < APART) { return Err(format!("points from left to right, {APART} apart or more")); }
        Ok(points)
    };
    Ok(Curves { light: one("light")?, each: [one("red")?, one("green")?, one("blue")?] })
}

/// The colour mixer's eight, in their order round the circle.
pub const COLOURS: [&str; 8] = ["red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta"];
/// For each its hue, saturation and lightness, from -1 to 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mixer(pub [[f32; 3]; 8]);

/// `{ "red": [hue, saturation, lightness], ... }`, each from -100 to 100
pub fn mixer(t: &Tool) -> Result<Mixer, String> {
    let mut m = Mixer::default();
    for (k, v) in &t.set {
        let i = COLOURS.iter().position(|c| c == k).ok_or_else(|| format!("no colour named {k}"))?;
        let three: Option<Vec<f32>> = v.as_array().filter(|a| a.len() == 3).and_then(|a| a.iter().map(|v| v.as_f64().map(|v| v as f32).filter(|v| v.abs() <= 100.0)).collect());
        for (o, v) in m.0[i].iter_mut().zip(three.ok_or("three numbers a colour, from -100 to 100")?) { *o = v / 100.0; }
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_they_take_and_no_more() {
        let c = |v| curves(&Tool::new(1, v));
        assert_eq!(c(json!({ "light": [[0, 0.1], [1, 1]] })).unwrap().light, [[0.0, 0.1], [1.0, 1.0]]);
        for bad in [json!({ "light": [] }), json!({ "light": [[0, 0]] }), json!({ "light": [[0, 0], [0, 1]] }), json!({ "light": [[1, 0], [0, 1]] }), json!({ "red": [[0, 0], [1, 1.1]] }), json!({ "red": [[0, 0, 0], [1, 1]] }), json!({ "grey": [[0, 0], [1, 1]] }), json!({ "blue": 3 })] { assert!(c(bad.clone()).is_err(), "{bad}"); }
        let m = |v| mixer(&Tool::new(1, v));
        assert_eq!(m(json!({ "blue": [10, -100, 0] })).unwrap().0[5], [0.1, -1.0, 0.0]);
        for bad in [json!({ "blue": [0, 0] }), json!({ "blue": [0, 0, 101] }), json!({ "teal": [0, 0, 0] }), json!({ "blue": "x" })] { assert!(m(bad.clone()).is_err(), "{bad}"); }
    }
}
