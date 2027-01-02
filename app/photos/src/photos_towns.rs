//! The town beside a day in the grid (docs/design/photos-everyday.md), from the world built into the app: no box is asked where a photo
//! was taken.
use crate::photos_days::{stands, Stands};
use commonty_photos_core::dates::rank;
use commonty_photos_core::library::{entry, Item};
use std::collections::{BTreeMap, HashMap};

/// The town most of a day's photos with a place are from: (month, day of the
/// month, town), the newest day first. None for a day without.
pub fn of_days<'a>(items: impl Iterator<Item = &'a Item>) -> Vec<(u32, u8, &'static str)> {
    // photos taken within a kilometre are asked for once
    let mut near: HashMap<(i32, i32), Option<&'static str>> = HashMap::new();
    let mut days: BTreeMap<(u32, Stands), BTreeMap<&'static str, u32>> = BTreeMap::new();
    for i in items {
        let Some(p) = i.place.as_ref().filter(|p| p.lat.is_finite() && p.lon.is_finite()) else { continue };
        let at = ((p.lat * 100.0).round() as i32, (p.lon * 100.0).round() as i32);
        let town = near.entry(at).or_insert_with(|| crate::map::near(f64::from(at.0) / 100.0, f64::from(at.1) / 100.0));
        let at = stands(&entry(i));
        // one whose day is not known says nothing of a day
        if let Some(t) = town.filter(|_| at.1 > 0) { *days.entry((rank(at.0), at)).or_default().entry(t).or_default() += 1; }
    }
    days.into_iter().rev().filter_map(|((_, (month, day)), towns)| {
        // as many from two: the first by name, so that every device says the same
        let most = towns.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))?.0;
        Some((month, day, *most))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(n: u8, taken: i64, place: Option<(f64, f64)>) -> Item {
        let id = hex::encode([n; 32]);
        serde_json::from_value(serde_json::json!({ "id": id, "fp": id, "content": id, "taken": taken, "bytes": 10, "width": 4, "height": 3, "media": 0,
            "name": "a.jpg", "kind": "image/jpeg", "place": place.map(|(lat, lon)| serde_json::json!({ "lat": lat, "lon": lon })) })).unwrap()
    }

    #[test]
    fn a_day_is_named_by_the_town_of_most_of_its_photos() {
        let (ny, london, day) = ((40.71, -74.0), (51.51, -0.13), 86_400);
        let all = [item(1, 0, Some(ny)), item(2, 9, Some(ny)), item(3, 20, Some(london)), item(4, 30, None), item(5, day, None), item(6, 2 * day, Some(london)), item(7, 3 * day, Some((0.0, -140.0)))];
        assert_eq!(of_days(all.iter()), [(197001, 3, "London"), (197001, 1, "New York")]);
    }
}
