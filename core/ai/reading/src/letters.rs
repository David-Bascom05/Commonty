//! The characters of a line: the second network says for each narrow strip of it how likely each character is, or none

/// The characters a model knows, by its own numbers; 0 is none
#[derive(Debug, Clone, PartialEq)]
pub struct Letters(Vec<String>);

impl Letters {
    /// From the settings a PP-OCR model is published with (`inference.yml`): the list `character_dict`, and a space after it
    pub fn read(settings: &str) -> Result<Letters, String> {
        let bad = || "the model's list of characters is not whole".to_string();
        let mut lines = settings.lines().skip_while(|l| l.trim() != "character_dict:");
        lines.next().ok_or_else(bad)?;
        let mut all = vec![String::new()];
        for l in lines {
            let Some(item) = l.trim_start_matches(' ').strip_prefix('-') else { break };
            // one space parts them, and an ideographic space is a character of its own
            all.push(plain(item.strip_prefix(' ').unwrap_or(item)).ok_or_else(bad)?);
        }
        if all.len() < 2 {
            return Err(bad());
        }
        all.push(" ".into());
        Ok(Letters(all))
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The line in `said`, of `strips` strips: its characters, where each ends (as parts of all strips), and how sure
    /// it is. None: as many numbers as do not fit
    pub fn line(&self, said: &[f32], strips: usize) -> Option<(String, Vec<f32>, f32)> {
        let n = self.0.len();
        if strips == 0 || said.len() != strips * n {
            return None;
        }
        // (character, first strip, last strip, how sure)
        let mut runs: Vec<(usize, usize, usize, f32)> = Vec::new();
        for (t, each) in said.chunks_exact(n).enumerate() {
            let (best, sure) = each.iter().enumerate().fold((0, f32::MIN), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
            match runs.last_mut() {
                Some(r) if r.0 == best && r.2 + 1 == t => (r.2, r.3) = (t, r.3.max(sure)),
                _ => runs.push((best, t, t, sure)),
            }
        }
        runs.retain(|r| r.0 != 0);
        let middle = |r: &(usize, usize, usize, f32)| (r.1 + r.2 + 1) as f32 / 2.0 / strips as f32;
        let (mut text, mut ends) = (String::new(), Vec::new());
        for (i, r) in runs.iter().enumerate() {
            // a character ends half way to the next
            let end = runs.get(i + 1).map_or(1.0, |next| (middle(r) + middle(next)) / 2.0);
            let begins = ends.last().copied().unwrap_or(0.0);
            let chars = self.0[r.0].chars().count();
            text.push_str(&self.0[r.0]);
            ends.extend((1..=chars).map(|k| begins + (end - begins) * k as f32 / chars as f32));
        }
        let sure = if runs.is_empty() { 0.0 } else { runs.iter().map(|r| r.3).sum::<f32>() / runs.len() as f32 };
        Some((text, ends, sure))
    }
}

/// An item of a YAML list: bare, or in one of its two marks
fn plain(item: &str) -> Option<String> {
    if let Some(s) = item.strip_prefix('\'').filter(|s| !s.is_empty()) {
        return Some(s.trim_end().strip_suffix('\'')?.replace("''", "'"));
    }
    let Some(s) = item.strip_prefix('"').filter(|s| !s.is_empty()) else { return Some(item.to_string()) };
    let (mut out, mut from) = (String::new(), s.trim_end().strip_suffix('"')?.chars());
    while let Some(c) = from.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let long = match from.next()? {
            'x' => 2,
            'u' => 4,
            'U' => 8,
            't' => { out.push('\t'); continue }
            'n' => { out.push('\n'); continue }
            '_' => { out.push('\u{a0}'); continue }
            c @ ('"' | '\\' | '/' | ' ') => { out.push(c); continue }
            _ => return None,
        };
        let code: String = from.by_ref().take(long).collect();
        out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEW: &str = "PostProcess:\n  name: CTCLabelDecode\n  character_dict:\n  - a\n  - ''''\n  - '#'\n  - \"\\u4F60\"\n  - \u{3000}\nafter: x\n";

    #[test]
    fn the_characters_are_read_as_the_model_was_published_with_them() {
        let l = Letters::read(FEW).unwrap();
        assert_eq!(l.0, ["", "a", "'", "#", "你", "\u{3000}", " "]);
        assert!(Letters::read("nothing: here").is_err() && Letters::read("character_dict:\n").is_err());
    }

    #[test]
    fn strips_become_characters_each_with_its_place() {
        let l = Letters::read(FEW).unwrap();
        // a a _ a 你 _ _ _
        let said: Vec<f32> = [1, 1, 0, 1, 4, 0, 0, 0].iter().flat_map(|c| (0..7).map(move |i| if i == *c { 0.9 } else { 0.01 })).collect();
        let (text, ends, sure) = l.line(&said, 8).unwrap();
        assert_eq!(text, "aa你");
        assert_eq!(ends, [(1.0 + 3.5) / 16.0, (3.5 + 4.5) / 16.0, 1.0]);
        assert!((sure - 0.9).abs() < 1e-6);
        assert_eq!(l.line(&[0.0; 7], 2), None);
        let none: Vec<f32> = (0..14).map(|i| if i % 7 == 0 { 1.0 } else { 0.0 }).collect();
        assert_eq!(l.line(&none, 2), Some((String::new(), vec![], 0.0)));
    }
}
