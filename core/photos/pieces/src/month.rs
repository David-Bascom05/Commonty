//! A month's calendar, for a page to hang on a wall.
use crate::a_colour;
use commonty_fonts::{draw, lay, Align, Drawn, Ink, Shelf, Style};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Month {
    pub year: i32,
    /// 1 to 12
    pub month: u8,
    /// the day a week begins with: 0 Monday, 6 Sunday
    #[serde(default)]
    pub first: u8,
    pub font: String,
    pub weight: u16,
    pub color: String,
    /// Sundays and the month's name, if they have a colour of their own
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// what a later version keeps here
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

pub(crate) const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];

/// The weekday of a month's first day, 0 a Monday, and how many days it has.
pub(crate) fn days(year: i32, month: u8) -> (u8, u8) {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let n = match month { 2 if leap => 29, 2 => 28, 4 | 6 | 9 | 11 => 30, _ => 31 };
    // Sakamoto's sum; 0 is a Sunday there
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let d = (y + y / 4 - y / 100 + y / 400 + T[usize::from(month) - 1] + 1) % 7;
    (((d + 6) % 7) as u8, n)
}

impl Month {
    pub fn check(&self) -> Result<(), String> {
        a_colour(&self.color)?;
        if let Some(a) = &self.accent { a_colour(a)?; }
        let ok = (1..=12).contains(&self.month) && (1..=9999).contains(&self.year) && self.first < 7 && (1..=1000).contains(&self.weight) && !self.font.is_empty() && self.font.len() <= 64;
        if ok { Ok(()) } else { Err("a month that is none".into()) }
    }

    /// Its height for a width of 1: a heading and as many weeks as it has.
    pub fn height(&self) -> f32 { (2.3 + self.weeks() as f32) / 7.0 * 0.8 }
    fn weeks(&self) -> u8 { let (d, n) = days(self.year, self.month); ((d + 7 - self.first) % 7 + n).div_ceil(7) }

    pub(crate) fn draw(&self, width: f32, turn: f32, shelf: &dyn Shelf) -> Result<Drawn, String> {
        if width < 1.0 { return Ok(Drawn::default()); }
        let (col, row) = (width / 7.0, width / 7.0 * 0.8);
        let (ink, accent) = (a_colour(&self.color)?, a_colour(self.accent.as_ref().unwrap_or(&self.color))?);
        let (first, n) = days(self.year, self.month);
        let lead = (first + 7 - self.first) % 7;
        let height = self.height() * width;
        // each word by its middle
        let mut all: Vec<(String, f32, f32, f32, [u8; 4])> = vec![(format!("{} {}", MONTHS[usize::from(self.month) - 1], self.year), width / 2.0, row * 0.62, row * 0.78, accent)];
        for i in 0..7u8 {
            let d = (i + self.first) % 7;
            all.push((DAYS[usize::from(d)].into(), (f32::from(i) + 0.5) * col, row * 1.78, row * 0.38, [ink[0], ink[1], ink[2], (u16::from(ink[3]) * 6 / 10) as u8]));
        }
        for day in 1..=n {
            let at = lead + day - 1;
            let sunday = (at % 7 + self.first) % 7 == 6;
            all.push((day.to_string(), (f32::from(at % 7) + 0.5) * col, (2.3 + f32::from(at / 7) + 0.5) * row, row * 0.52, if sunday { accent } else { ink }));
        }
        let (sin, cos) = turn.to_radians().sin_cos();
        let mut drawn = Vec::new();
        for (text, x, y, size, color) in all {
            let style = Style { font: &self.font, weight: self.weight, size, align: Align::Middle, line: 1.0, spacing: 0.0, curve: 0.0 };
            let d = draw(&lay(&text, &style, shelf)?, &Ink { color, ..Ink::default() }, turn)?;
            let (dx, dy) = (x - width / 2.0, y - height / 2.0);
            drawn.push(((dx * cos - dy * sin).round() as i32 + d.left, (dx * sin + dy * cos).round() as i32 + d.top, d));
        }
        let (left, top) = (drawn.iter().map(|d| d.0).min().unwrap_or(0), drawn.iter().map(|d| d.1).min().unwrap_or(0));
        let (right, foot) = (drawn.iter().map(|d| d.0 + d.2.width as i32).max().unwrap_or(0), drawn.iter().map(|d| d.1 + d.2.height as i32).max().unwrap_or(0));
        let (w, h) = ((right - left) as u32, (foot - top) as u32);
        if u64::from(w) * u64::from(h) > 120_000_000 { return Err("a month too large to draw".into()); }
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        for (x, y, d) in &drawn {
            for r in 0..d.height as usize {
                for c in 0..d.width as usize {
                    let from = (r * d.width as usize + c) * 4;
                    let to = (((y - top) as usize + r) * w as usize + (x - left) as usize + c) * 4;
                    // the days do not touch each other
                    if d.rgba[from + 3] > rgba[to + 3] { rgba[to..to + 4].copy_from_slice(&d.rgba[from..from + 4]); }
                }
            }
        }
        Ok(Drawn { left, top, width: w, height: h, rgba })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_month_begins_on_its_day() {
        // 1 January 2027 is a Friday, 1 February 2028 a Tuesday of a leap year
        assert_eq!(days(2027, 1), (4, 31));
        assert_eq!(days(2028, 2), (1, 29));
        assert_eq!(days(1900, 2), (3, 28));
        let m = |first| Month { year: 2027, month: 1, first, font: "inter".into(), weight: 400, color: "#000000".into(), accent: None, other: Default::default() };
        assert_eq!((m(0).weeks(), m(6).weeks()), (5, 6));
    }
}
