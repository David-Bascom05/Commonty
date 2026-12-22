use commonty_music_core::import::{read, MOST_LINES, MOST_TEXT};

fn titles(t: &str) -> Vec<(String, String)> { read(t).unwrap().lines.into_iter().map(|w| (w.artist, w.title)).collect() }

#[test]
fn pasted_lines_are_artist_dash_title_and_comments_are_skipped() {
    let r = read("\u{feff}The Low Tide Choir - Harbour Lights\n\n# a comment\nOnly A Title\nMaren Holt – Rope and Rail\n").unwrap();
    assert_eq!(r.lines.iter().map(|w| (w.artist.as_str(), w.title.as_str())).collect::<Vec<_>>(),
        [("The Low Tide Choir", "Harbour Lights"), ("", "Only A Title"), ("Maren Holt", "Rope and Rail")]);
}

#[test]
fn m3u_takes_the_extinf_names_and_lengths_and_never_opens_a_path() {
    let r = read("#EXTM3U\n#PLAYLIST:Sunday\n#EXTINF:232,The Low Tide Choir - Harbour Lights\n/home/ann/music/one.flac\nC:\\Music\\Maren Holt - Rope and Rail.mp3\n#EXTINF:-1,Live - Radio\nhttp://example.test/stream\n").unwrap();
    assert_eq!(r.name.as_deref(), Some("Sunday"));
    assert_eq!((r.lines[0].artist.as_str(), r.lines[0].title.as_str(), r.lines[0].length_ms), ("The Low Tide Choir", "Harbour Lights", Some(232_000)));
    // no EXTINF: the file's name stands in, without its folder or extension
    assert_eq!((r.lines[1].artist.as_str(), r.lines[1].title.as_str()), ("Maren Holt", "Rope and Rail"));
    // an unknown length (-1) is no length
    assert_eq!(r.lines[2].length_ms, None);
}

#[test]
fn pls_and_xspf_are_read_by_their_own_tags() {
    let pls = "[playlist]\nFile1=/x/a.mp3\nTitle1=Maren Holt - Rope and Rail\nLength1=250\nFile2=/x/b.mp3\nTitle2=Night Ferry\nNumberOfEntries=2\nVersion=2\n";
    assert_eq!(titles(pls), [("Maren Holt".into(), "Rope and Rail".into()), ("".into(), "Night Ferry".into())]);
    let x = "<?xml version=\"1.0\"?><playlist version=\"1\"><title>Road trip</title><trackList>\
        <track><creator>Theo &amp; Co</creator><title>Small Hours</title><album>Small Hours</album><duration>301000</duration><location>file:///secret</location></track>\
        <track><title>No Artist</title></track></trackList></playlist>";
    let r = read(x).unwrap();
    assert_eq!(r.name.as_deref(), Some("Road trip"));
    assert_eq!((r.lines[0].artist.as_str(), r.lines[0].album.as_deref(), r.lines[0].length_ms), ("Theo & Co", Some("Small Hours"), Some(301_000)));
    assert_eq!(r.lines[1].title, "No Artist");
}

#[test]
fn exportify_and_other_csvs_are_read_by_their_headers_with_quotes_and_isrcs() {
    let csv = "Track URI,Track Name,Artist Name(s),Album Name,Duration (ms),ISRC\r\n\
        spotify:track:1,\"Harbour Lights, Reprise\",\"The Low Tide Choir;Maren Holt\",Night Ferry,232400,GBUM71029604\r\n\
        spotify:track:2,\"He said \"\"hi\"\"\",Theo,,,\r\n";
    let r = read(csv).unwrap();
    assert_eq!(r.lines.len(), 2);
    assert_eq!((r.lines[0].title.as_str(), r.lines[0].artist.as_str(), r.lines[0].isrc.as_deref(), r.lines[0].length_ms),
        ("Harbour Lights, Reprise", "The Low Tide Choir;Maren Holt", Some("GBUM71029604"), Some(232_400)));
    assert_eq!(r.lines[1].title, "He said \"hi\"");
    assert_eq!(r.lines[1].isrc, None);
    // TuneMyMusic-style headers
    assert_eq!(titles("Title,Artist,Album\nSmall Hours,Theo,Small Hours\n"), [("Theo".into(), "Small Hours".into())]);
    // a table with artists but no column of track names is refused plainly
    assert_eq!(read("Artist,Album\nX,Y\n").unwrap_err(), "no column of track names");
}

#[test]
fn spotify_json_gives_the_first_playlist_with_its_name() {
    let j = r#"{"playlists":[{"name":"Sunday","items":[{"track":{"trackName":"Harbour Lights","artistName":"The Low Tide Choir","albumName":"Night Ferry"}},{"track":null,"episode":{"name":"a podcast"}},{"track":{"trackName":"Small Hours","artistName":"Theo"}}]},{"name":"other","items":[]}]}"#;
    let r = read(j).unwrap();
    assert_eq!(r.name.as_deref(), Some("Sunday"));
    assert_eq!(r.lines.len(), 2);
    assert_eq!(r.lines[0].album.as_deref(), Some("Night Ferry"));
    // a bare list of named songs
    assert_eq!(titles(r#"[{"name":"A","artist":"B"}]"#), [("B".into(), "A".into())]);
}

#[test]
fn what_is_not_a_list_or_is_too_big_is_refused_and_a_list_is_cut() {
    assert!(read("").is_err() && read("   \n").is_err());
    assert!(read("{not json").is_err());
    assert!(read("[playlist]\nNumberOfEntries=0\n").is_err());
    assert!(read(&"x".repeat(MOST_TEXT + 1)).is_err());
    let many: String = (0..MOST_LINES + 50).map(|i| format!("Artist - Song {i}\n")).collect();
    assert_eq!(read(&many).unwrap().lines.len(), MOST_LINES);
    // control characters never reach a title
    assert_eq!(titles("A - Ti\u{7}tle\n"), [("A".into(), "Title".into())]);
}
