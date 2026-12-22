use commonty_music_core::lookup::*;
use serde_json::json;
use std::time::{Duration, Instant};

const ID1: &str = "11111111-2222-3333-4444-555555555555";
const ID2: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";

#[test]
fn a_release_search_names_the_artist_the_album_and_its_tracks_and_nothing_else() {
    let u = release_url("The Low Tide Choir", "Night \"Ferry\"", Some(11));
    assert!(u.starts_with("https://musicbrainz.org/ws/2/release/?query="), "{u}");
    assert!(u.ends_with("&fmt=json&limit=5"));
    // quotes are escaped in the phrase and the whole is percent-encoded
    assert!(u.contains("release%3A%22Night%20%5C%22Ferry%5C%22%22") && u.contains("AND%20tracks%3A11"), "{u}");
    let q = release_url("", "Solo", None);
    assert!(!q.contains("artist") && !q.contains("tracks"));
    // a name cannot add to the query: control characters go, operators stay inside the quotes
    let hostile = release_url("x\" OR artist:*", "a\nb", None);
    assert!(!hostile.contains("%0A") && hostile.contains("%5C%22"), "{hostile}");
}

#[test]
fn the_release_chosen_is_a_strong_match_of_the_same_title_and_track_count() {
    let answer = json!({ "releases": [
        { "id": ID2, "score": 100, "title": "Night Ferry (Deluxe)", "track-count": 14, "date": "2020", "artist-credit": [{ "name": "The Low Tide Choir" }] },
        { "id": "not-an-id", "score": 100, "title": "Night Ferry", "track-count": 11, "artist-credit": [{ "name": "The Low Tide Choir" }] },
        { "id": ID1, "score": 95, "title": "night  ferry", "track-count": 11, "date": "2019-03-01", "artist-credit": [{ "name": "The Low Tide Choir" }] },
        { "id": ID2, "score": 60, "title": "Night Ferry", "track-count": 11, "artist-credit": [{ "name": "The Low Tide Choir" }] },
        { "id": ID2, "score": 99, "title": "Night Ferry", "track-count": 9, "artist-credit": [{ "name": "The Low Tide Choir" }] },
        { "id": ID2, "score": 99, "title": "Night Ferry", "track-count": 11, "artist-credit": [{ "name": "Somebody Else" }] },
    ] });
    let r = pick_release(&answer, "The Low Tide Choir", "Night Ferry", Some(11)).unwrap();
    assert_eq!((r.mbid.as_str(), r.year, r.tracks), (ID1, Some(2019), Some(11)));
    // without a track count the same-titled 9-track release is allowed, by score
    let r = pick_release(&answer, "The Low Tide Choir", "Night Ferry", None).unwrap();
    assert_eq!(r.mbid, ID2);
    // nothing fits: no release, never a guess
    assert!(pick_release(&answer, "The Low Tide Choir", "Other Album", Some(11)).is_none());
    assert!(pick_release(&json!({ "releases": [] }), "a", "b", None).is_none());
    assert!(pick_release(&json!({ "error": "busy" }), "a", "b", None).is_none());
}

#[test]
fn the_cover_asked_for_is_of_a_release_id_only_at_a_size_we_name() {
    assert_eq!(cover_url(ID1, false).unwrap(), format!("https://coverartarchive.org/release/{ID1}/front-500"));
    assert!(cover_url(ID1, true).unwrap().ends_with("front-1200"));
    assert!(cover_url("../../x", false).is_none());
    assert!(cover_url("", false).is_none());
    assert!(is_picture(&[0xFF, 0xD8, 0xFF, 0xE0]) && is_picture(b"\x89PNG\r\n") && !is_picture(b"<html>"));
}

#[test]
fn lyrics_are_asked_by_name_and_length_and_synced_lines_are_preferred() {
    let u = lyrics_url("Maren Holt", "Harbour Lights", "Night Ferry", Some(232_400));
    assert_eq!(u, "https://lrclib.net/api/get?artist_name=Maren%20Holt&track_name=Harbour%20Lights&album_name=Night%20Ferry&duration=233");
    assert_eq!(lyrics_url("a", "b", "", None), "https://lrclib.net/api/get?artist_name=a&track_name=b");
    let f = take_lyrics(&json!({ "plainLyrics": "We left at dusk\nThe ferry lights", "syncedLyrics": "[00:01.50]We left at dusk\n[00:05.00]The ferry lights" })).unwrap();
    assert_eq!(f.synced, vec![(1500, "We left at dusk".to_string()), (5000, "The ferry lights".to_string())]);
    assert!(f.plain.is_some());
    // plain only
    let p = take_lyrics(&json!({ "plainLyrics": "la la", "syncedLyrics": null })).unwrap();
    assert!(p.synced.is_empty() && p.plain.as_deref() == Some("la la"));
    // an instrumental, an empty answer, a flood
    assert!(take_lyrics(&json!({ "instrumental": true, "plainLyrics": "x" })).is_none());
    assert!(take_lyrics(&json!({ "plainLyrics": "  ", "syncedLyrics": "" })).is_none());
    assert!(take_lyrics(&json!({ "code": 404, "message": "not found" })).is_none());
    assert!(take_lyrics(&json!({ "plainLyrics": "x".repeat(MOST_LYRICS + 1) })).is_none());
}

#[test]
fn requests_are_paced_one_a_second() {
    let mut pace = Pace::default();
    let t = Instant::now();
    assert_eq!(pace.wait(t), Duration::ZERO);
    assert_eq!(pace.wait(t), Duration::from_secs(1));
    assert_eq!(pace.wait(t), Duration::from_secs(2));
    assert_eq!(pace.wait(t + Duration::from_secs(10)), Duration::ZERO);
    assert!(USER_AGENT.starts_with("Commonty/"));
}
