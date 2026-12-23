use commonty_music_core::archive::*;

#[test]
fn the_search_is_built_from_the_words_alone_and_read_as_items_with_safe_identifiers() {
    let u = search_url("  grateful \"dead\" (1977) ");
    assert!(u.starts_with("https://archive.org/advancedsearch.php?q=") && u.contains("mediatype%3Aaudio") && u.contains("rows=25") && u.ends_with("output=json"), "{u}");
    assert!(!u.contains("%22") && !u.contains("%28dead"), "quotes and brackets the person typed are not query syntax: {u}");
    let a = r#"{"response":{"docs":[
        {"identifier":"gd77-05-08","title":"Live at Barton Hall","creator":["Grateful Dead"]},
        {"identifier":"../etc","title":"x"},{"identifier":"a b","title":"y"},{"title":"no id"},{"identifier":"plain-id"}]}}"#;
    let items = read_search(a).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].id.as_str(), items[0].title.as_str(), items[0].creator.as_str()), ("gd77-05-08", "Live at Barton Hall", "Grateful Dead"));
    assert_eq!(items[1].title, "plain-id", "no title: the identifier");
    assert!(read_search("<html/>").is_err() && read_search("{}").is_err());
    assert!(ok_id("a.b-c_1") && !ok_id("") && !ok_id(".hidden") && !ok_id("a/b") && !ok_id(&"x".repeat(101)));
}

#[test]
fn an_items_audio_files_are_one_copy_of_each_recording_in_track_order_and_never_a_path_out_of_the_folder() {
    let m = r#"{"metadata":{"identifier":"gd77","title":"Barton Hall","creator":"GD"},"files":[
        {"name":"gd77d1t02.mp3","format":"VBR MP3","title":"Dancing","track":"2","length":"301.5","size":"7000000"},
        {"name":"gd77d1t02.flac","format":"Flac","title":"Dancing","track":"2","length":"301.5","size":"30000000"},
        {"name":"gd77d1t01.mp3","format":"VBR MP3","title":"Opener","track":"1","length":"120"},
        {"name":"gd77.jpg","format":"JPEG"},{"name":"gd77_spectrogram.png","format":"PNG"},
        {"name":"../outside.mp3","format":"VBR MP3"},{"name":"/abs.mp3","format":"VBR MP3"},{"name":"a/./b.mp3","format":"VBR MP3"}]}"#;
    let (item, files) = read_item(m).unwrap();
    assert_eq!((item.id.as_str(), item.title.as_str()), ("gd77", "Barton Hall"));
    assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["gd77d1t01.mp3", "gd77d1t02.flac"], "tracks in order, the lossless copy kept, no images, nothing outside the folder");
    assert_eq!((files[1].seconds, files[1].bytes, files[1].track), (Some(301), Some(30_000_000), Some(2)));
    assert_eq!(file_url("gd77", "gd77d1t02.flac").as_deref(), Some("https://archive.org/download/gd77/gd77d1t02.flac"));
    assert_eq!(file_url("gd77", "disc 1/it's.mp3").as_deref(), Some("https://archive.org/download/gd77/disc%201/it%27s.mp3"));
    assert!(file_url("gd77", "../x").is_none() && file_url("../gd77", "x").is_none() && metadata_url("a/b").is_none());
    assert!(read_item(r#"{"files":[]}"#).is_err() && read_item("nope").is_err());
}
