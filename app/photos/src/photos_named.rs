//! The library's photos as files with names a person reads, for Files
//! (docs/design/files.md, Apps' folders): "Photos/2026/12 December/lake.jpg".
//! Made from the library's own records; what is stored is neither renamed nor
//! moved. Hidden photos and those in Trash are not in it.
use commonty_app_core::names;
use commonty_photos_core::dates::{self, Sure};
use commonty_photos_core::index::civil;
use commonty_photos_core::library::Item;

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

// the file's own name, without a folder it came with; none: when it was taken
fn own(i: &Item, (y, m, d): (i64, i64, i64), second: i64) -> String {
    let last = i.name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = last.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    if !name.trim_matches('.').is_empty() {
        return name.to_string();
    }
    let end = i.kind.rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
    let end = match end.as_str() {
        "jpeg" => "jpg",
        "quicktime" => "mov",
        e if !e.is_empty() && e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric()) => e,
        _ => if i.media == 1 { "mp4" } else { "jpg" },
    };
    format!("{y:04}-{m:02}-{d:02} {:02}.{:02}.{:02}.{end}", second / 3600, second / 60 % 60, second % 60)
}

/// Each with its whole name. Two of one name in a month are told apart as
/// Files does it, "lake (2).jpg", the earlier taken keeping the plain one
pub fn named(mut items: Vec<&Item>) -> Vec<(String, &Item)> {
    items.sort_by(|a, b| a.taken.cmp(&b.taken).then(a.id.cmp(&b.id)));
    let plain: Vec<String> = items.iter().map(|i| {
        // where it was taken, as the timeline's months are
        let local = i.taken + i64::from(i.offset_minutes) * 60;
        let day = civil(local.div_euclid(86_400));
        let own = own(i, day, local.rem_euclid(86_400));
        // a date known by less than a month has no month's folder
        match dates::date(i).sure {
            Sure::Decade => format!("Photos/{:04}s/{own}", day.0),
            Sure::Season | Sure::Year | Sure::About => format!("Photos/{:04}/{own}", day.0),
            _ => format!("Photos/{:04}/{:02} {}/{own}", day.0, day.1, MONTHS[(day.1 - 1) as usize]),
        }
    }).collect();
    names::told_apart(plain).into_iter().zip(items).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-24 18:02:05 UTC
    const T: i64 = 1_798_135_325;

    fn item(n: u8, name: &str, taken: i64) -> Item {
        serde_json::from_value(serde_json::json!({ "id": hex::encode([n; 32]), "fp": hex::encode([n; 32]), "content": hex::encode([n; 32]),
            "taken": taken, "bytes": 10, "width": 4, "height": 3, "media": 0, "name": name, "kind": "image/jpeg" })).unwrap()
    }
    fn names(items: &[Item]) -> Vec<String> { named(items.iter().collect()).into_iter().map(|(n, _)| n).collect() }

    #[test]
    fn a_date_known_by_its_year_has_no_months_folder() {
        let mut i = item(1, "a.jpg", T);
        for (said, folder) in [("about 1974", "Photos/1974/a.jpg"), ("the 90s", "Photos/1990s/a.jpg"), ("June 1974", "Photos/1974/06 June/a.jpg")] {
            dates::make(&mut i, &dates::Change::At(dates::read(said).unwrap()), T).unwrap();
            assert!(names(&[i.clone()])[0] == folder, "{said}: {:?}", names(&[i.clone()]));
        }
    }

    #[test]
    fn a_photo_is_called_as_its_file_was_in_its_year_and_month() {
        assert_eq!(names(&[item(1, "lake.jpg", T), item(2, "DCIM/100/dock.jpg", T + 1), item(3, "C:\\Pictures\\pier.jpg", T + 2)]),
            ["Photos/2026/12 December/lake.jpg", "Photos/2026/12 December/dock.jpg", "Photos/2026/12 December/pier.jpg"]);
    }

    #[test]
    fn one_without_a_name_is_called_by_when_it_was_taken() {
        for name in ["", "  ", "..", "a/"] {
            assert_eq!(names(&[item(1, name, T)]), ["Photos/2026/12 December/2026-12-24 18.02.05.jpg"], "{name:?}");
        }
        let mut film = item(1, "", T);
        (film.kind, film.media) = ("video/quicktime".into(), 1);
        assert!(names(&[film])[0].ends_with("18.02.05.mov"));
    }

    // the clock where it was taken says the month, as in the timeline
    #[test]
    fn the_month_is_the_one_where_it_was_taken() {
        let mut i = item(1, "party.jpg", 1_798_761_600 - 60); // 2026-12-31 23:59 UTC
        i.offset_minutes = 60;
        assert_eq!(names(&[i]), ["Photos/2027/01 January/party.jpg"]);
    }

    #[test]
    fn two_of_one_name_are_told_apart_and_stay_so_in_any_order() {
        let l = [item(3, "Lake.jpg", T + 9), item(1, "lake.jpg", T), item(2, "lake (2).jpg", T + 5), item(4, "lake.jpg", T - 40 * 86_400)];
        let want = ["Photos/2026/11 November/lake.jpg", "Photos/2026/12 December/lake.jpg", "Photos/2026/12 December/lake (2).jpg", "Photos/2026/12 December/Lake (3).jpg"];
        assert_eq!(names(&l), want);
        let mut back = l.clone();
        back.reverse();
        assert_eq!(names(&back), want);
    }
}
