//! What of one photo's edit goes onto another (photos.md, Adjust: the spec):
//! its light and colour, and nothing that belongs to the one photo, as where it
//! is cropped, what is drawn on it, or what was taken out of it.
use crate::recipe::Recipe;

/// The tools that may go. One that is not named here stays behind: a new one
/// is asked about by being left out of here.
pub const GIVEN: &[&str] = &[
    "exposure", "contrast", "highlights", "shadows", "whites", "blacks", "temperature", "tint", "vibrance", "saturation",
    "clarity", "dehaze", "sharpen", "noise", "curves", "mixer",
    crate::looks::LOOK, crate::over::VIGNETTE, crate::over::GRAIN,
];

impl Recipe {
    /// What of this goes onto another photo, and the names of what does not.
    pub fn given(&self) -> (Recipe, Vec<String>) {
        let given = Recipe {
            brightness: self.brightness, contrast: self.contrast, warmth: self.warmth, saturation: self.saturation, filter: self.filter.clone(),
            tools: self.tools.iter().filter(|(n, t)| GIVEN.contains(&n.as_str()) && !t.hides).map(|(n, t)| (n.clone(), t.clone())).collect(),
            ..Recipe::default()
        };
        let mut left = Vec::new();
        if self.crop.is_some() || self.straighten != 0.0 || self.turns != 0 || self.flip { left.push("crop".to_string()); }
        if !self.markup.is_empty() { left.push("markup".into()); }
        if self.trim.is_some() { left.push("trim".into()); }
        left.extend(self.tools.keys().filter(|n| !given.tools.contains_key(*n)).cloned());
        left.extend(self.other.keys().cloned());
        (given, left)
    }

    /// Another photo's light and colour in place of its own; the rest stays.
    pub fn take(&mut self, from: &Recipe) {
        let (given, _) = from.given();
        (self.brightness, self.contrast, self.warmth, self.saturation, self.filter) = (given.brightness, given.contrast, given.warmth, given.saturation, given.filter);
        self.tools.retain(|n, t| !GIVEN.contains(&n.as_str()) || t.hides);
        for (n, t) in given.tools { self.tools.entry(n).or_insert(t); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TOOLS;
    use serde_json::json;

    #[test]
    fn light_and_colour_go_and_what_belongs_to_one_photo_stays() {
        let from: Recipe = serde_json::from_value(json!({
            "turns": 1, "saturation": 0.2, "crop": { "x": 0, "y": 0, "w": 0.5, "h": 0.5 },
            "markup": [{ "kind": "blur", "rect": { "x": 0, "y": 0, "w": 0.1, "h": 0.1 }, "size": 0.02 }],
            "tools": { "exposure": { "v": 1, "amount": 1 }, "remove": { "v": 1, "hides": true }, "later": { "v": 3, "x": 1 }, "tint": { "v": 1, "hides": true, "amount": 1 } },
            "newer": 5
        })).unwrap();
        let (given, left) = from.given();
        assert_eq!(given.tools.keys().collect::<Vec<_>>(), ["exposure"]);
        assert!(given.saturation == 0.2 && given.crop.is_none() && given.markup.is_empty() && given.turns == 0 && given.other.is_empty());
        assert_eq!(left, ["crop", "markup", "later", "remove", "tint", "newer"]);
        // the other photo keeps its own of those, and its light is the given one
        let mut to: Recipe = serde_json::from_value(json!({
            "turns": 2, "contrast": 0.5, "markup": [{ "kind": "blur", "rect": { "x": 0.5, "y": 0, "w": 0.1, "h": 0.1 }, "size": 0.02 }],
            "tools": { "shadows": { "v": 1, "amount": 9 }, "remove": { "v": 1, "hides": true, "at": 2 } }
        })).unwrap();
        let own = to.clone();
        to.take(&from);
        assert!(to.turns == 2 && to.markup == own.markup && to.tools["remove"] == own.tools["remove"]);
        assert_eq!(to.tools.keys().collect::<Vec<_>>(), ["exposure", "remove"]);
        assert!(to.contrast == 0.0 && to.saturation == 0.2);
        for n in GIVEN { assert!(TOOLS.iter().any(|t| t.name == *n), "{n}"); }
    }
}
