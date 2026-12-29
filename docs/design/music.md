# Music

Status: designed 2026-12-20 from David's requirements and decisions of
that day, with the prior-art survey below. Nothing built. Where the survey
and the design differ, the design wins. David answered the open questions
the same day (Decided); new ones found while building go under Open.

This page covers Music: a member's own songs, a family's shared library,
personal playlists, podcasts, free catalogues and internet radio, played in
the Commonty app, by the good Subsonic apps, on speakers in the house, in
the car and in several rooms at once. It sits on storage (storage.md) for
the bytes and keys, shared content (shared-content.md) and accounts
(accounts.md) for the family library, Movies (movies.md) for most of its
patterns (library objects, metadata from the device, casting, downloads),
Passwords (passwords.md) for the in-app server, transport (transport.md)
for device-to-device links, and the app (app.md) for the screens.

## Decided

By David, 2026-12-20:

- Own files: upload from any device; CD ripping optional.
- A family library shared in a family organisation's space, with each
  person's playlists their own. Who may add, edit tags and delete in a
  shared library is set per space by its admins.
- Playlists imported from Spotify and Apple Music by matching them against
  the member's own files.
- Podcasts; free catalogues (Jamendo, the Internet Archive with the Live
  Music Archive, Free Music Archive, Musopen); internet radio (Radio
  Browser).
- The Subsonic and OpenSubsonic API, so third-party apps (Symfonium,
  Feishin, Amperfy, DSub, Tempo and others) play the Commonty library; and
  other Subsonic and Navidrome servers as a source.
- Offline downloads of albums and playlists, encrypted, within a size cap,
  and a smart cache.
- Android media controls, Android Auto and Bluetooth; Chromecast, Sonos and
  DLNA; multi-room synced playback.
- MusicBrainz, AcoustID and Cover Art Archive metadata, fetched by the
  device.
- Private listening history, sealed in the member's own space: recently and
  most played, a yearly recap, more like this. No scrobbling to anyone.
- Synced lyrics from LRCLIB, fetched by the device, and lyrics embedded in
  files.
- Original quality on Wi-Fi, a smaller copy on mobile data, with a toggle
  for the original on data. Boxes do not convert music: the importing
  device makes the smaller Opus copy at import and stores both, encrypted.
- Sharing outside Commonty: playlists as lists only. No public streaming
  of files.

By David, later on 2026-12-20, answering the open questions:

- Playing while locked: no unlock is needed after a pause of any length.
  The queue's keys stay available while the current queue exists; the
  lock-screen and notification controls (play, pause, next, previous,
  seek) work within that queue while Commonty is locked; nothing outside
  the queue opens without unlocking.
- Speakers that are not Commonty devices: both Sendspin and Snapcast.
  Turning Snapcast on says that its audio crosses the home network
  unencrypted.
- Android Auto: the help documents Auto's developer setting (unknown
  sources), which lists an app installed outside Play. Publishing on Play
  is future work.
- Libraries approved: Symphonia, libopus, cpal, androidx.media3. The later
  ones (Sendspin and Noise, Snapcast, rusty-chromaprint, CD ripping) are
  listed for David's approval when their step comes; the build stops there
  until he answers.
- The in-app Subsonic server serves HTTPS with the Passwords local
  certificate from the start. The certificate, its authority and the
  loopback server's walls are one shared crate that Passwords and Music
  both use, not two copies.

## Prior art

Surveyed 2026-12-20 from each project's repository, releases and
documentation (licences and dates from GitHub and crates.io that day).
Sources are listed at the end of this section.

The bar is Commonty's: boxes and every other server are untrusted and see
only sealed pieces; devices decrypt. Commonty is AGPL-3.0, so GPL-3.0,
GPL-2.0-or-later, MPL-2.0, Apache-2.0 and MIT code may come in;
GPL-2.0-only and proprietary code may not. For each project: what it
covers, whether it could run inside the app on each device (where the
"server" is the trusted device itself, as Passwords does), and what we
could reuse.

### Servers

| Project | Licence | Stack | State, Dec 2026 | Covers (of David's list) | Inside the app on each device? | Reuse |
| --- | --- | --- | --- | --- | --- | --- |
| Navidrome | GPL-3.0-or-later | Go, React, SQLite | 0.65.0 (2026-11-29), very active | own files, multi-user, personal playlists, full OpenSubsonic (all 10 extensions), Jellyfin API (experimental), transcoding, shares, jukebox, scrobbling. No podcasts, radio directory, catalogues, casting, tagging, import | desktop sidecar only (Go binary, ffmpeg); not Android; plaintext folder and SQLite | the reference OpenSubsonic implementation (`server/subsonic`), portable under our licence |
| Jellyfin (music) | GPL-2.0 (no "or later" found) | C#/.NET | 12.4 (2026-10-26), very active | multi-user, playlists, transcoding, lyrics, DLNA plugin, Finamp's downloads. No Subsonic, podcasts or catalogues | no (.NET server, database) | none: licence. Its API is a second client protocol (Finamp) |
| Funkwhale | AGPL-3.0 | Python/Django, Postgres, Redis | 2.0.13 (2026-11-01), active | multi-user, podcasts as channels, radios, Subsonic API, ActivityPub federation | no (full server stack) | ideas only |
| Ampache | AGPL-3.0 | PHP, MySQL | 8.5.0 (2026-12-01), active | the broadest classic set: catalogues, Subsonic and own API, podcasts, radio, UPnP, localplay | no | its conformance approach (OpenAPI schema checks) |
| Gonic | GPL-3.0 | Go, taglib (cgo), SQLite | 0.23.0 (2026-10-22), active | Subsonic-only server: multi-user, playlists, podcasts, jukebox, scrobbling, transcoding | desktop sidecar; cgo hurts Android | a compact Subsonic and podcast reference |
| Polaris | MIT | Rust (axum), embedded key-value store | 0.16.1 (2026-05-08), commits to 2026-12 | multi-user, playlists, large libraries, search. Own API, no Subsonic, no podcasts, radio, transcoding or casting | yes in principle (pure Rust), but a binary, not a library | scanner, collation and index ideas and code (MIT) |
| Koel | MIT | Laravel, Vue | 10.0.0 (2026-11-29), active | podcasts, radio, Subsonic-compatible API; multi-user is paid (Koel Plus) | no | none |
| Lyrion (LMS) | GPL-2.0-only | Perl | 9.1.0 (2026-02), 9.2 in development | library, plugins, synced multi-room on Squeezebox and Squeezelite (SlimProto) | no | none: licence; SlimProto plaintext |
| Mopidy | Apache-2.0 | Python, GStreamer | 4.0.5 (2026-10), active | MPD server; local, podcasts, radio, Subsonic and Jellyfin as sources via extensions | no | the extension model, as an idea |
| Plex, Plexamp | proprietary | | Plexamp 4.75 (2026-12) | everything, with Plex's account and cloud | no | the UX, as a reference |
| OwnTone | GPL-2.0-or-later | C, SQLite, libav | 29.4 (2026-11-22), active | AirPlay 1 and 2 and Chromecast output, AirPlay multi-room, radio, podcasts | desktop sidecar only | its AirPlay 2 sender (lives on as Music Assistant's `cliairplay`) |
| Snapcast | GPL-3.0-or-later | C++ | 0.35.0 (2026-03), 0.36 pending | multi-room sync only: a server streams timestamped chunks, clients play them on a shared clock | the Rust port (`snapcast-server`, `snapcast-client` 0.19.1, GPL-3.0, pre-1.0) runs in-process and opens no ports of its own | the protocol, for third-party Snapcast clients |
| Music Assistant | Apache-2.0 | Python 3.14 | 2.11.1 (2026-12-18), very active | 150+ providers: Sonos, Cast, AirPlay, Snapcast, DLNA, Squeezelite, Sendspin outputs; OpenSubsonic, Jellyfin, Radio Browser, Internet Archive, podcasts, MusicBrainz, AcoustID, Cover Art Archive sources. No Jamendo, FMA or Musopen | no (Python server) | the best map of how each speaker ecosystem behaves; its providers are portable under Apache-2.0 |
| Sendspin (Music Assistant's sync protocol) | spec: Community Specification 1.0; code Apache-2.0 / MIT | spec plus SDKs (Rust client crate 0.4, Kotlin, JS, Python, C++) | 1.0.0-rc2, technical preview | multi-room sync with roles (player, source, controller, metadata, artwork); Noise KKpsk2 encryption with one-time pairing; Kalman-filtered clock sync, about ±1 ms | yes: the Rust and Kotlin SDKs | the clock-sync method and message design; the protocol itself for third-party speakers |

All of them assume a plaintext folder and a database on the machine they
run on; none encrypts. Only Polaris and the Snapcast and Sendspin crates
could live inside the app as code; Navidrome and Gonic only as desktop
sidecars reading a decrypted folder, which puts plaintext on disk and does
nothing for Android.

### Clients

| App | Platforms | Licence | State, Dec 2026 | Speaks | Notable | 127.0.0.1 over plain HTTP |
| --- | --- | --- | --- | --- | --- | --- |
| Symfonium | Android, Android TV, Wear, Auto | proprietary, paid once | 16.0.0 (2026-12-16), monthly | OpenSubsonic (apiKey, playbackReport, songLyrics v2), Jellyfin, Plex, local | the best Android client: downloads, size-capped cache, Auto, Cast, UPnP, Sonos groups, mTLS; enumerates with `search3`; occasional licence check online | not verified (closed source): test on a device |
| Tempus (fork of Tempo) | Android | GPL-3.0 | 4.34.0 (2026-12-10), very active | Subsonic | gapless, ReplayGain, podcasts, radio, Auto and rudimentary Cast (Play build only); offline mode in progress | yes (cleartext allowed, user CAs trusted) |
| Tempo | Android | GPL-3.0 | 3.9.0 (2024-12), dead | | superseded by Tempus | |
| DSub2000 (fork of DSub) | Android | GPL-3.0 | 5.8.2 (2026-12-04), active | Subsonic | offline cache with a size, gapless, jukebox, folder browsing | yes (cleartext; no user CAs) |
| Ultrasonic | Android | GPL-3.0 | 4.9.0 (2026-03), slow | Subsonic | offline, several servers, jukebox | yes |
| subtracks, Navic, Youamp, Castafiore | Android (Navic also iOS) | GPL-3.0, GPL-3.0, MIT, Unlicense | active, younger | Subsonic | lighter clients | yes (subtracks, Navic) |
| Substreamer | Android, iOS, macOS | proprietary (a "GPL" label found, no source) | 8.1.5 (2026-10) | Subsonic | downloads, CarPlay, Cast | not verified |
| Finamp | Android, iOS, desktop | MPL-2.0 | 1.0.2 (2026-10-29), active | Jellyfin only | downloads, Auto, CarPlay | yes |
| Feishin (successor to Sonixd) | Windows, macOS, Linux, web | GPL-3.0 | 1.17.0 (2026-09), active | OpenSubsonic, Navidrome, Jellyfin | the strongest desktop UI (React/Electron, mpv); synced lyrics | yes |
| Supersonic | Windows, macOS, Linux | GPL-3.0 | 0.22.1 (2026-08), active | Subsonic, Jellyfin | gapless (mpv), ReplayGain, EQ, downloads, DLNA casting | yes |
| Strawberry | Windows, macOS, Linux | GPL-3.0 | 1.2.31 (2026-10) | local, Subsonic, Jellyfin, Plex, Tidal | library-centred desktop player | yes |
| Amperfy | iOS, iPadOS, macOS | GPL-3.0 | 2.1.1 (2026-08) | Subsonic, Ampache | offline, CarPlay, podcasts, radio, gapless | macOS only for us (no Commonty iPhone app) |
| play:Sub, Narjo, Arpeggi | iOS, macOS | proprietary | active | Subsonic (Narjo also Jellyfin, Plex) | | iPhone: none for us |

No app in the 2026 directories runs a Subsonic server on the phone
itself: a server inside the Commonty app on each device is new ground, but
every client above speaks to it unchanged.

### Encrypted and local-first music

Nothing mature. Spoticy claims a zero-knowledge music server (a proof of
concept, no licence or releases). Peergos streams encrypted video but has
no music player. Cryptomator on Android downloads a whole file and hands
it to another player. Diffuse (a browser player over S3, OpenSubsonic and
AT Protocol, with its own local-first sync) is the closest design, but
encrypts nothing. rclone crypt under Navidrome is common and fails our
model: the server mounts the decrypted files. As with storage, we copy
designs, not code.

### Integrations

- **OpenSubsonic** (spec Apache-2.0, OpenAPI per endpoint): 87 endpoints
  in system, browsing, lists, search, playlists, media retrieval,
  annotation, sharing, podcasts, jukebox, radio, chat, users, bookmarks
  and play queue, scanning, sonic similarity; ten extensions
  (`apiKeyAuthentication`, `formPost`, `songLyrics` v1 and v2,
  `transcodeOffset`, `transcoding`, `getPodcastEpisode`,
  `indexBasedQueue`, `playbackReport`, `sonicSimilarity`,
  `topSongsByArtistId`). No conformance suite; Ampache checks its answers
  against the spec's OpenAPI files. No server-side Rust crate; Nghe (Rust,
  AGPL-3.0) is a full server to read.
- **Free catalogues.** Jamendo API v3: a `client_id`, non-commercial, 35,000
  calls a month, attribution per track, and its terms forbid apps built to
  cache or play offline. Internet Archive: search and metadata APIs with no
  key; the Live Music Archive is non-commercial and some shows are
  stream-only by the artist's wish. Free Music Archive: the site runs, its
  API closed years ago; nothing to call. Musopen: no API, five free
  downloads a day.
- **Radio Browser**: public-domain data, no key, servers found by DNS, a
  required User-Agent, a click count per play.
- **Podcasts**: RSS fetched directly; discovery through Apple's iTunes
  Search (no key) or Podcast Index (key and secret, HMAC header). gPodder's
  sync API is a plaintext server protocol: an import and export bridge at
  most.
- **Metadata**: MusicBrainz (one request a second per address, a real
  User-Agent; core data CC0), Cover Art Archive (no key; 250, 500, 1200
  px), AcoustID (an application key; from 2027-01-01 every lookup also
  needs the user's own key; non-commercial), Chromaprint (MIT core; the
  Rust port `rusty-chromaprint` is MIT and unfinished), LRCLIB (no key).
- **Playlist import.** Spotify's API is closed to products: since 2026 a
  developer app serves its owner (with Premium) and five others, and wider
  access needs a registered business. Apple Music needs a paid developer
  account and a user token. What works for everyone without keys: files.
  Exportify and TuneMyMusic CSVs (with ISRCs), Spotify's "Download your
  data" JSON, and the Music app's playlist export on Mac and Windows (XML
  or text). SpotSonic and Spotter show the matching order that works:
  ISRC, then exact names, then fuzzy, with a confidence and an unmatched
  list.
- **Casting.** Google Cast's default receiver plays MP3, AAC, FLAC (to
  96 kHz/24-bit), Opus and Vorbis over HTTP(S), and verifies itself
  (built for Movies). UPnP renderers take a URL by SOAP
  (`SetAVTransportURI`, `SetNextAVTransportURI` for gapless where offered)
  and prove nothing about themselves. Sonos: the same UPnP on port 1400,
  plain HTTP, AAC, FLAC, MP3 and Vorbis to 48 kHz, no Opus; it groups its
  own speakers and keeps them in sync; its official local API is for
  certified partners. AirPlay 2 has no public spec.
- **Multi-room.** Snapcast: binary over TCP 1704, client clock offset from
  timed pings, a 1000 ms buffer by default, FLAC, Opus, Vorbis or PCM; no
  encryption on the audio port. Sendspin: WebSocket, Noise-encrypted after
  a one-time pairing, Kalman-filtered clock, about ±1 ms. Lyrion's
  SlimProto: server-timed, plaintext. Cast groups, Sonos groups and
  AirPlay 2: each vendor syncs its own speakers only; Music Assistant's
  "universal groups" across ecosystems are explicitly not in sync.
- **Android**: Media3's `MediaLibraryService` gives the notification, lock
  screen, Bluetooth (AVRCP) and the browse tree Android Auto needs; a
  Tauri plugin can host it (Kotlin, manifest merged). Auto apps pass Play's
  car-quality review, which does not apply to our APK installed outside
  the store, but Android Auto itself only lists apps from Play unless the
  phone is in Auto's developer mode (Decided: documented).
- **Desktop controls**: MPRIS over D-Bus (Linux), SMTC (Windows), Now
  Playing (macOS); `souvlaki` (MIT) wraps all three; the repository already
  has `zbus`, `windows` and `objc2`.
- **Decoding**: Symphonia (MPL-2.0, pure Rust): FLAC, MP3, Vorbis, ALAC,
  WAV, AIFF gapless; AAC-LC without gapless; Opus and HE-AAC only through C
  adapters. The WebView's own `<audio>` depends on the system: on Linux,
  WebKitGTK's GStreamer plugins (AAC and Opus missing on some
  distributions), and an `<audio>` element is never gapless.
- **CD ripping**: `cd-da-reader` (MIT, pure Rust, TOC and sectors, no
  paranoia checks); libcdio and cdparanoia are GPL; AccurateRip needs
  Illustrate's written agreement.

### Assessments

**1. The OpenSubsonic API in an in-app server.** The Passwords pattern
fits better here than there: Subsonic clients take plain HTTP, so no
certificate setup would be needed on loopback (Tempus, DSub2000,
Ultrasonic, subtracks, Navic, Finamp allow cleartext; desktop clients take
any URL; Symfonium must be tried). David chose HTTPS with the Passwords
certificate from the start all the same (Decided), so one setup serves
both. It is a translation layer over the library the
app already holds, about 45 endpoints for what the clients use. What it
gives each client:

```
Covered      browsing by artist, album, folder; search; album lists;
             cover art; stream and download (original, or the stored
             Opus copy when the client asks for a low bit rate);
             playlists (the person's own); stars, ratings; play queue
             and bookmarks; lyrics (songLyrics v2 from LRCLIB and tags);
             podcasts (the person's subscriptions and episodes); internet
             radio (saved stations); scrobble -> private history only;
             getMusicFolders = the person's own library and each family
             library; similar songs from history and tags
Mapped       jukeboxControl -> Commonty's own outputs (a speaker, Sonos,
             a Cast group, a multi-room group): the client becomes a
             remote for the house
Refused      shares (outside sharing is lists only), user management,
             chat, startScan (nothing to scan), video
Client-side  the client's own downloads and cache, its gapless and
             ReplayGain, its Android Auto, its casting
```

Trust: the client runs on the trusted device but is third-party code that
reads plaintext. Its cache and downloads are its own, unencrypted, outside
the app's lock and size cap, and in Symfonium's case closed source with a
licence check to its vendor. A client casting hands the receiver a
`127.0.0.1` URL that cannot work, so casting from a client goes through
jukebox mode instead. The server answers only this device, behind a
per-device secret, and only while the app may read the library. So it is
off by default, per device, with the cost said once when it is turned on.

**2. Multi-room and speakers.** For Commonty devices (computers and phones
playing together), our own protocol over the iroh connections the app
already has: every device is already identified by the signed account
records, everything is encrypted, and each device that can read the
library fetches and decrypts the track itself, so only the clock and the
position cross the network. Sendspin's clock method (timed bursts, a
Kalman filter for offset and drift) and message roles are the design to
copy. For speakers that are not Commonty devices: Sendspin itself, whose
pairing and Noise encryption fit our model (preview today; its Rust and
Kotlin SDKs are permissive); Snapcast as the fallback for the many existing
Snapcast clients, accepting plaintext on the LAN; Cast groups and Sonos
groups each synced by their vendor, as one output each. No sync across
ecosystems: nobody has it, and faking it drifts audibly. Cast, Sonos and
DLNA all fetch a URL, so the device serves the decrypted track on its LAN
address under a random token, as Movies' casting does: the plaintext goes
to the speaker and to anyone watching the home network, nowhere else.

**3. Adopting a player UI.** Not worth it. Feishin is the only strong one
in web tech, and its GPL-3.0 is compatible, but it is React, Electron and
mpv with a large npm tree (against the dependency rule), shaped around a
server API rather than our storage, and not in Commonty's look. Tempus is
native Android, Finamp is Flutter. Our own Music screen, drawn on a canvas
first as Movies' was, from the app's kit; third-party apps stay available
through the in-app server for people who want them.

### Recommendation

Build Music as Commonty's own app on its own library format, with these
reused:

- the OpenSubsonic spec and its OpenAPI files (conformance tests),
  Navidrome's and Gonic's implementations read as references, in an
  in-app server like Passwords';
- Polaris's scanner and index ideas (MIT) and Music Assistant's providers
  (Apache-2.0) as the map of Sonos, UPnP, Radio Browser, the Internet
  Archive and podcast behaviour;
- Sendspin's clock-sync design for our device-to-device sync, and its
  protocol for third-party speakers once out of preview;
- Movies' library patterns, its LAN serving and its verified Cast;
- Symphonia, libopus and cpal for decoding, the smaller copies and output
  (Libraries, below).

Runner-up: the in-app OpenSubsonic server with no Music screen of our own,
leaving playing to Symfonium, Tempus and Feishin. About a third of the
work and the best Android player on day one, but every plaintext cache is
in someone else's app, the best Android client is closed source, there is
nothing on Linux phones or in Commonty's look, and podcasts, catalogues,
multi-room and the private history would all depend on what each client
does. It is the build order's second milestone instead, so members can
use those apps early.

Not recommended: Navidrome or Gonic as a sidecar on a decrypted folder
(plaintext on disk, no Android, a second runtime); any server on a box
(sees plaintext); Jellyfin and Lyrion (licence); Funkwhale, Ampache, Koel,
Mopidy, Music Assistant (server stacks); Plex (closed).

Risks:

- Sendspin is a preview; its spec may change. Our own device protocol does
  not depend on it.
- Android Auto lists only apps installed from Play, unless the member turns
  on Auto's developer settings (documented; Play later).
- Symfonium's behaviour on loopback is unverified until tried.
- Spotify and Apple may close the file exports too; matching then works
  only from a pasted list.
- Symphonia's AAC has no gapless; MP4 gapless needs our own reading of the
  encoder delay (`iTunSMPB`, edit lists).
- Sonos is retiring UPnP control on S2 slowly; its local API is for
  certified partners.

### Sources

- Servers: https://github.com/navidrome/navidrome,
  https://www.navidrome.org/blog/2026/11/29/navidrome-v0-65-0/,
  https://github.com/jellyfin/jellyfin,
  https://dev.funkwhale.audio/funkwhale/funkwhale,
  https://github.com/ampache/ampache, https://github.com/sentriz/gonic,
  https://github.com/agersant/polaris, https://github.com/koel/koel,
  https://github.com/LMS-Community/slimserver,
  https://github.com/mopidy/mopidy,
  https://github.com/owntone/owntone-server,
  https://github.com/snapcast/snapcast,
  https://github.com/metaneutrons/snapcast-rs,
  https://github.com/music-assistant/server,
  https://www.music-assistant.io/faq/groups/,
  https://github.com/music-assistant/cliairplay
- Sendspin: https://www.sendspin-audio.com/spec/1.0.0-rc2/,
  https://github.com/Sendspin/spec,
  https://www.home-assistant.io/blog/2025/12/17/music-assistant-2-7
- Clients: https://symfonium.app/news/, https://github.com/eddyizm/tempus,
  https://github.com/paroj/DSub2000, https://gitlab.com/ultrasonic/ultrasonic,
  https://github.com/austinried/subtracks,
  https://github.com/finamp-app/finamp, https://github.com/jeffvli/feishin,
  https://github.com/dweymouth/supersonic,
  https://github.com/strawberrymusicplayer/strawberry,
  https://github.com/BLeeEZ/amperfy, https://www.navidrome.org/apps/
- OpenSubsonic: https://opensubsonic.github.io/,
  https://github.com/opensubsonic/opensubsonic.github.io,
  https://ampache.org/api/subsonic/, https://github.com/vnghia/nghe
- E2EE and local-first: https://github.com/tomaszs/Spoticy,
  https://tangled.org/tokono.ma/diffuse, https://rclone.org/crypt/
- Catalogues and radio: https://developer.jamendo.com/v3.0,
  https://devportal.jamendo.com/api_terms_of_use,
  https://help.archive.org/help/live-music-archive-etree-org/,
  https://en.wikipedia.org/wiki/Free_Music_Archive,
  https://en.wikipedia.org/wiki/Musopen, https://api.radio-browser.info/
- Podcasts: https://github.com/Podcastindex-org/podcast-namespace,
  https://performance-partners.apple.com/search-api,
  https://gpoddernet.readthedocs.io/en/latest/api/index.html
- Metadata: https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting,
  https://musicbrainz.org/doc/About/Data_License,
  https://musicbrainz.org/doc/Cover_Art_Archive/API,
  https://acoustid.org/webservice, https://github.com/darksv/rusty-chromaprint,
  https://lrclib.net/docs
- Playlist import:
  https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security,
  https://developer.spotify.com/documentation/web-api/references/changes/december-2026,
  https://developer.apple.com/documentation/applemusicapi/generating-developer-tokens,
  https://github.com/watsonbox/exportify,
  https://support.spotify.com/us/article/understanding-your-data/,
  https://just5ky.github.io/SpotSonic/,
  https://joestump.github.io/spotter/docs/features/playlist-management
- Casting and speakers: https://developers.google.com/cast/docs/media,
  https://docs.sonos.com/docs/supported-audio-formats,
  https://docs.sonos.com/docs/security,
  https://www.sonos.com/security-advisory-2025-0002,
  https://github.com/snapcast/snapcast/blob/develop/doc/binary_protocol.md
- Android and desktop: https://developer.android.com/media/media3/session/serve-content,
  https://developer.android.com/training/cars/media,
  https://v2.tauri.app/develop/plugins/develop-mobile/,
  https://developer.android.com/develop/background-work/services/fgs/timeout,
  https://github.com/Sinono3/souvlaki
- Decoding and ripping: https://github.com/pdeljanov/Symphonia,
  https://bugs.webkit.org/show_bug.cgi?id=297116,
  https://github.com/Bloomca/rust-cd-da-reader,
  https://www.accuraterip.com/3rdparty-access.htm

## Shape

- One Music app, its own tile on Home and switch in Settings, Apps, beside
  Movies, on the same storage, keys, sharing and quota.
- A library belongs to a space: the person's own, or a family's (or other
  organisation's), chosen with the space switcher. Playlists, history,
  stars, ratings, podcast subscriptions, downloads and settings are always
  the person's own, whichever library their songs are in.
- Everything is decrypted on the device. Boxes keep sealed, padded objects
  and never convert, look up or play anything.

```
 one device
 +---------------------------------------------------------------+
 |  Subsonic apps (Symfonium, Tempus, Feishin, ...)  [optional]  |
 |        | https://127.0.0.1:<port>/<secret>/rest/...           |
 |        v                                                      |
 |  Commonty app                                                 |
 |    music server   -- OpenSubsonic over the same library       |
 |    Music screen   -- the window                               |
 |    player         -- decode (Symphonia, libopus), output      |
 |        |              (cpal), queue, gapless, lock-time play  |
 |        +-- media controls: MediaSession, MPRIS, SMTC, macOS   |
 |        +-- outputs: this device, Cast, UPnP/Sonos (LAN URL),  |
 |        |            other Commonty devices (iroh), Sendspin   |
 |    library        -- core/music/store over the storage client |
 |    look-ups       -- MusicBrainz, CAA, LRCLIB, AcoustID,      |
 |                      Radio Browser, catalogues, podcast feeds |
 +--------|------------------------------------------------------+
          | the app's own encrypted connections (transport.md)
          v
   boxes: sealed pieces; users Worker: access records
```

Crates: `core/music/core` (pure rules: tags, grouping, rights, matching,
history, the Subsonic answers' shapes), `core/music/store` (the library in
storage), `core/music/play` (the player), `core/music/subsonic` (the
server), with platform pieces (the media service, media keys, audio output
quirks) in `app/`.

## The library

Under `music/` in its space's storage, every object sealed by storage
(storage.md, Key hierarchy):

- A track entry per file (`music/t/<id>`, a random id): the original's
  content name and size, its codec, rate, depth, channels and length, its
  tags as read (title, artists, album, album artists, track and disc,
  year, genre, ISRC, MusicBrainz ids, ReplayGain, compilation), the tags
  as edited, the small copy's content name if made, and when it was added.
  One object per entry, written only when that entry changes, as Movies.
- Albums and artists are not stored: they are the grouping of the entries
  (by MusicBrainz release id when known, else album artist and album
  name), computed on the device and kept in its index.
- Looked-up details per release and artist (`music/m/<mbid>`): what
  MusicBrainz said, when.
- Pictures (`music/art/<name>`): cover art at the sizes drawn, from the
  file's own embedded art first, then the Cover Art Archive.
- Lyrics (`music/l/<id>`): synced (LRC) and plain, embedded or from
  LRCLIB, kept with the track.
- Originals (`music/o/<content>`): the file byte for byte. The same bytes
  stored once (Movies' rule, after a byte-for-byte check), unless their song
  is in Trash or emptied: another device may free that one, so they are
  stored anew.
- Small copies (`music/c/<content>`): Opus, about 128 kbit/s, made at
  import (Quality, below).
- Trash: a song's menu moves it to Music's Trash, and the page Trash (in the
  sidebar while something is there) puts it back. Nothing leaves Trash
  by itself: its button Empty Trash asks first, and takes the songs that
  are on the page. They are gone from Trash at once on every device, also
  offline, because the click only marks them (`music/gone/<id>` ending in
  "emptied"); 30 days later any of the person's devices frees them, and only
  them. The store can also free what has been in Trash for 30 days; nothing
  in the app runs that. Both free in
  Photos' safe way, not a delete on what a device last read: it reads
  storage again first, then MARKS each track whose time is up
  (`music/gone/<id>`, the day and the Trash time it was marked for), and
  frees it only when the mark is a week old (30 days, when a person emptied
  Trash) by its own date and by when this device first saw it, and a read then still has the track in that same
  Trash. A track brought back, edited or put in Trash again by any device
  in between loses its mark and stays; a mark dated from the future (a
  clock that disagrees) stops the pass. Freed: its lyrics, the entry's last
  version a signed tombstone, and the original and small copy only when no
  entry refers to them. An entry that cannot be fetched or read stops the
  pass, since it may name any file; it is read again each time.
- A device away for longer than that may have put a song back, or added its
  file again, before it heard of the freeing. Its word stands: a version
  whose Trash was changed since the one that was freed wins over the
  tombstone. If the file is gone from storage, the song is shown on no
  device until one that holds the file whole (a download, the cache) has
  stored it again, which it does behind the screens. And a device whose view
  of storage is more than a day old stores an added file anew, whatever it
  thinks is there.
- Two devices changing one entry at once: storage keeps both, the second as
  "music/t/<id> (conflict from <device>)". Every device reads those copies
  too and merges them field by field, never by taking one: each version
  carries how many times its tags changed and Trash was entered or left;
  the tags and the Trash state of the one changed more win (ties by the
  later writer), a cover or small copy and lyrics are kept if either has
  them. Each copy is judged by the rights first, as any version is, and
  one refused is left out and named.
- A limit, not hidden: one shared space is described by a single list of its
  files, at most 16 MiB, which is roughly 5 to 6 GB of content. A family's
  music library lives in one shared space, so a large one reaches that
  limit (a person's own library lives in their own space, with its own
  list). The limit is being looked at in storage; until it moves, a family
  library near it will refuse new songs, and Music settings will say how
  full it is.

The person's own, in their own space whichever library a song is in
(`music/p/...`):

- playlists (`music/p/pl/<id>`): an ordered list of references (library
  space, track id), a name, a picture, and when changed;
- the catalogues' songs that are in playlists (`music/p/free`): what each is
  drawn and played from (its record, its names, its size). A playlist names
  one by the space `free` and an id made from its catalogue, record and song;
- stars and ratings per track, album and artist;
- the listening history (History, below);
- podcast subscriptions and episode places;
- saved radio stations and catalogue favourites;
- settings (quality, downloads, lookups, the Subsonic server).

Kept on the device, sealed under its own key as Photos and Movies do: the
library's index, every cover at the sizes drawn, the opening seconds of
the tracks most likely next, downloads and the smart cache.

## Rights in a shared library

- Three rights, each set per space by its admins in Settings,
  Organisations (David, 2026-12-20): add songs, edit tags (and lyrics,
  pictures, matches), delete (to Trash). Each is given to owners and
  admins, to every member, or to named members. The default: every member
  adds; owners and admins edit and delete.
- The setting is part of the organisation's signed record, a change only
  owners and admins may make, as `hide` is (app.md, Apps).
- Every entry is signed by its writer's device (storage.md, Signed
  entries). A device takes an added entry only from a writer with the add
  right at the record's position the entry names and at the position
  storage recorded when it took the entry in (its ordering receipt, never
  the writer's claim; the named one never after it, nor before the last
  entry taken), a changed one only from one with edit, a trashed one only
  with delete; anything else is ignored
  and the window says who tried. The rights are folded by the same rules
  on every device.
- Lyrics, looked-up details and the library's settings are signed and
  folded the same way: lyrics and details need edit (a file's own lyrics
  come with the add that brought it), the settings an owner or admin. An
  object missing from storage removes nothing; freeing leaves the entry's
  signed tombstone, taken only from an owner. Until storage records an
  ingest position of its own, `core/music/store` uses the newest record
  position the device knew when it first saw a version, and folds nothing
  while its view of the access record is more than a day old
  (`RECORD_LAG`).
- Storage's Write is still needed for any of them (the box gate checks
  that). A member who has Write but not the music right can write objects
  no honest device will take; they cannot destroy anything, because
  emptying Trash and freeing bytes need Owner, as all shared content.

## Import

- "Add music" picks files and folders in the system's dialog (from Rust).
  Each file is read on the device: our own tag reader (ID3v1, ID3v2.3 and
  2.4, FLAC and Ogg Vorbis comments, Opus tags, MP4 `ilst`, APE), bounded
  and fuzzed, as Movies' probe. Embedded art and lyrics come with it.
- A file without a title tag gets one from its name: the ending off,
  underscores as spaces, and a leading track number and "Artist - Title"
  taken apart where they are plain ("99 Problems" and a name with two
  dashes stay whole). It is kept with the tags as read, so lists, the queue,
  the player and search all show it. A song added before this kept no file
  name: it stays "Untitled" until it is removed and added again.
- The screen shows what was read, grouped into albums, with what
  MusicBrainz suggests (Metadata); the person can change it before adding.
- Add streams the original in, makes the small copy, keeps the pictures
  and the entry. Progress per file; closing does not stop it; a stopped
  import resumes.
- A file already in the library is added as a second entry without
  storing it again.
- CD ripping (later, optional): the disc's TOC read on a computer, its
  MusicBrainz disc id computed by us, the release looked up, the tracks
  read and kept as FLAC. No AccurateRip (its access needs an agreement);
  each sector read twice and compared instead.

## Quality

- Original quality on Wi-Fi and wired; on mobile data, the small copy. A
  toggle in Music settings plays the original on data too. The player asks
  the system whether the network is metered (Android's
  `ConnectivityManager`, Windows' cost, NetworkManager's metered flag on
  Linux, macOS' constrained path).
  It is asked when something is pressed and while Music is looked at, at most
  every 10 seconds, and counts from the next song opened. Not asked on a Mac
  yet: there the original plays.
- Boxes do not convert (David, 2026-12-20). The importing device makes an
  Opus copy, about 128 kbit/s VBR, 48 kHz, stored beside the original,
  both sealed. Not made when the original is already lossy at 160 kbit/s
  or less: that plays as it is everywhere.
- Songs added without one (an import stopped part-way, a device that could
  not) get one later from any device with the add right and the library
  open, on power and idle.
- The cost: about a fifth more space for a lossless library, two fifths
  for one of 320 kbit/s MP3s. Music settings says how much the copies
  take, and a library-wide switch turns them off.

## Playing

- A player of our own in Rust (`core/music/play`), not the window's
  `<audio>`: gapless, the same codecs on every system, and playing on with
  the window closed or the phone locked. Symphonia decodes the originals
  (FLAC, MP3, AAC, ALAC, Vorbis, WAV, AIFF), libopus the small copies and
  Opus files, cpal writes to the system's output (AAudio on Android).
- The next track is opened and its first second decoded before the
  current one ends; MP3 and MP4 encoder delays are read from their tags
  and cut, so albums play without gaps. ReplayGain by track or album.
  A file whose tags do not say how loud it is, is measured as it is added
  (BS.1770, to -18 LUFS), and its entry keeps that (`Track::loud`).
- Reads go by range from storage, the whole of each chunk, in parallel
  ahead of the play head, decrypted in memory; nothing plaintext is
  written to disk.
- Instant: the library draws from the device's index and covers with no
  network (first paint under 100 ms, as Movies); the first seconds of the
  queue's next tracks, the most played and the newest are kept on the
  device, so a play starts under 200 ms.
- The queue, the shuffle, the repeat and the place are the person's,
  synced, so another device can carry on.

### Playing while locked

The app locks with the phone (app.md), but music must play on in a pocket
(David, 2026-12-20). A playing session keeps only what it needs: the file
keys of the current queue's tracks, in memory, not the space's key.
Locked, the lock screen's and notification's controls (play, pause, next,
previous, seek) work within that queue, however long it was paused;
nothing outside it can be browsed, searched, added or played until
Commonty is unlocked. The keys go when the queue ends or is cleared, when
the app quits, or when the device is locked out or removed. Unlocking
returns to full use; a new queue made after unlocking replaces the old
one's keys.

An episode or a catalogue's song is a public file of the web and has no key
of the person's: it plays on too, read by the player as it goes, some
seconds ahead. Whose it is goes with it in the queue (`FileHandle::of`) and
is gone with it. Nothing sounds different at the
lock: it is not opened anew. A song of a server the person added
stops, as its address lets in whoever has it. A queue goes on only if every
song of it can. After the unlock an episode's place is kept, also of one that
ended meanwhile (`music_history.rs`).

## Media controls, the car and Bluetooth

- Android: the system's own `MediaSession` and `MediaStyle` notification, in
  Kotlin in the app, with a `mediaPlayback` foreground service while playing,
  passing each press to the Rust player; no Media3 (David, 2026-12-26). The
  lock screen and Bluetooth (AVRCP) controls come with the session.
  The service (`Media.kt`) is told the queue's titles, artists and covers
  while Commonty is unlocked, keeps them in memory only, and forgets them
  when the queue ends or a lock drops it. It asks the player what plays once
  a second while it plays, and at each press. Paused for ten minutes, it is
  no longer a foreground service: its notification stays, and Android may
  stop the app. Music pauses for a call, for another app's sound and when
  the headphones come out; after a call it plays on.
  Its browse tree (recent, playlists, albums, artists, podcasts, radio)
  serves Android Auto; it reads only the device's sealed index, and
  answers "Unlock Commonty on the phone" while locked beyond the queue.
- Android Auto lists apps installed outside Play only with its developer
  setting on (David, 2026-12-20): the help page for Music says how (Auto's
  settings, tap the version ten times, then the menu's Developer settings,
  Unknown sources). Publishing on Play is future work.
- Linux: MPRIS over D-Bus (`zbus`, already in the tree). Windows: SMTC
  (`windows`). macOS: Now Playing (`objc2`). Written ourselves, each a
  few hundred lines, rather than `souvlaki`.

## Metadata and lyrics

As Movies' TMDB, from the device only:

- Tags first: files tagged with MusicBrainz ids (Picard, beets) are taken
  as they are.
- Otherwise MusicBrainz is asked with the album's artist, name and track
  count, at most one request a second, with a User-Agent naming Commonty;
  the Cover Art Archive for the front cover (500 and 1200 px).
- AcoustID, optional, off by default: it needs the person's own user key
  from 2027 (entered in Settings, sealed in their storage). The
  fingerprint is made on the device (Libraries).
- Lyrics: embedded (ID3 `USLT` and `SYLT`, Vorbis `LYRICS`) first, then
  LRCLIB (`/api/get` with artist, title, album and length), synced lines
  preferred. Kept with the track in the library by whoever looks them up
  with the edit right; others keep theirs on the device.
- Each look-up service learns, from the device's address, what it was
  asked. Off until the person turns it on, where the first songs are added
  or in Music settings; off, nothing is asked. Covers and lyrics are two
  choices. While albums without a picture are there and nothing was chosen
  for covers, Home asks in one line: "Look up missing covers? MusicBrainz and
  the Cover Art Archive learn which albums they are.", Yes or No; the answer
  is kept on all devices and never asked for again. It is a record of its own
  (`music/p/covers`): an app from before the question writes the settings
  without it and so cannot drop it. No record is never a yes, whatever is
  chosen for lyrics. A version from before the question knows one choice for
  both and goes by the one for lyrics.
- One run asks for up to 150 covers, then for the lyrics of up to 40 songs,
  and each cover is shown as it comes. That a service has nothing is
  remembered; that it did not answer is not, and it is asked at the next
  visit.

## History

- Every play longer than half the track or four minutes is a line in the
  person's own storage (`music/p/h/<device>/<month>`): the track
  reference, when, how long, on which device. Each device appends its own,
  so nothing conflicts.
- Recently played, most played (this month, this year, ever), the yearly
  recap and "more like this" (by shared artists, genres, MusicBrainz tags
  and what the person plays next to it) are computed on the device from
  those lines and the library.
- Never sent anywhere: no Last.fm, no ListenBrainz (David, 2026-12-20). A
  Subsonic client's `scrobble` lands here.
- Music settings can pause history and clear it. Cleared is a time in the
  person's settings (`history_from`): lines before it are shown nowhere and
  written nowhere again, whatever another device still has, and the objects
  that hold them are deleted.
- As built (`music_history.rs`): the player says which song is over and how
  much of it sounded (`Player::listened`); a pause and a jump leave it one
  play, a repeat is another. It is written behind the page the next time
  the window asks how the player is, so what played with the window closed or the app
  locked waits in memory and is lost if the app ends first. Of a catalogue's
  song its name is kept beside those of playlists. An episode is not in it.
- Shown: Your listening (this month, a year, ever; songs, artists, how much),
  opened from Home, and Most played on an artist's page.

## Downloads and the smart cache

- Download on an album, a playlist, all songs or one song: "Keep on this
  device", the shared piece (storage.md, Kept on this device). Music only says
  which stored files a thing is (`app/music/src/music_here.rs`,
  `Music::files_of`): each song's original and its small copy (either may be
  what plays), its cover and its words. By ids: `a/<album>`, `p/<playlist>`,
  `t/<track>`, `all`. A song added to an album or a playlist later comes by
  itself, after a sync too, with Music not opened. An album's id is made of its
  artist and title (`AlbumKey`): a change of those tags is another album, and
  is not followed; the app has no way to change them yet.
- What is kept plays with no box, read through storage as ever; the queue that
  plays while locked is still the smart cache's (Playing while locked), filled
  from what is kept.
- A catalogue's song is not in the person's storage and is not kept. A podcast
  is not yet.

  | Threat | Met by | Tested |
  | --- | --- | --- |
  | A library not read yet looks empty, and what is kept is thrown out | an error, on which nothing goes | `a_library_not_read_yet_lets_go_of_nothing` |
  | A song in Trash, or taken from a list, stays on the disk | it is no file of what is kept | `a_kept_playlist_is_its_songs_and_one_in_trash_is_let_go_of` |
  | An id reaches another app's files | an id is a kind and one word; files come from the library's own entries | `a_kept_playlist_is_its_songs_and_one_in_trash_is_let_go_of` |
- No cap of Music's own: the shared piece leaves room on the disk, and
  Storage in Settings shows what each thing kept takes.
- The smart cache, inside its own cap (default 2 GB on a phone): the
  queue's next tracks, the most played of the last month, the newest
  additions to playlists the person plays, and the next episodes of
  podcasts they follow. Evicted least recently played first, never a
  download.
- Jamendo's terms forbid caching for offline play: its tracks stream only
  and are never downloaded or cached past the queue.
- Downloads and the cache go when the device is locked out or removed.

## Sources beyond the library

- **Podcasts.** Subscriptions by feed address, a search through Apple's
  iTunes Search (no key) and, if the users Worker holds one, Podcast Index
  (its key handed to signed-in devices as the TMDB token is). Feeds fetched
  by the device when the app runs, every few hours; never by a box, which
  would learn every subscription. RSS read with `quick-xml` (no DTDs, no
  entities, size capped), Podcasting 2.0 chapters and transcripts kept.
  Episode places synced in the person's storage; OPML import and export.
  Built: a description is shown as plain lines (its tags left out, no
  picture or address in it asked), two lines of it in the list and the whole
  on the episode's own page. Home has "New episodes": up to three of each
  podcast followed, none older than 30 days or heard to its end. It is drawn
  from what the device kept, sealed; a feed is asked behind it when that is
  three hours old, and one that does not answer at a visit ten minutes
  later (`podcast_news.rs`).
- **Free catalogues.** Jamendo (stream only, credit and link per track;
  the client id handed by the users Worker), the Internet Archive with the
  Live Music Archive (search and metadata, honouring stream-only files),
  Musopen and Free Music Archive by importing files the person downloaded
  (neither has an API). A catalogue track can be starred and put in
  playlists; "Add to library" stores it when its licence and the archive
  allow downloading.
- **Internet radio.** Radio Browser, its servers found by DNS, a User-Agent
  naming Commonty, a click counted when a station starts. Streams played by
  the player (MP3, AAC, Ogg, HLS), ICY titles shown. Saved stations are the
  person's.
- **Other Subsonic servers.** Added with an address and the person's
  account there (sealed in their storage); browsed and played beside the
  library, cached like the library, marked as from elsewhere. That server
  sees what is played, as it always did; nothing from Commonty is sent to
  it.

### The catalogue

Music opens as a music service: Home is full of covers from the first
visit, a search answers while it is typed. What is outside the library sits
behind one interface (`app/music/src/catalogue/`, `Catalogue`): its rows for
Home, its genres, search, album, artist, where a song is read, the cover's
address. A source says what to ask and reads the answer. Asking, waiting,
keeping and leaving out what is down is done once for all of them
(`shelf.rs`).

- **The Internet Archive** is the first source: its netlabel records with an
  MP3, given under Creative Commons or the public domain. Not the rest of
  its audio, much of which was put there by people with no right to. What
  is for noncommercial use alone is left out (`NONCOMMERCIAL`): the Archive
  counts access only subscribers have as commercial. The licence is read
  again from the item before it is opened. An item found on the page
  Internet Archive… (Add music) that has such a licence opens as a record,
  so it can be saved and put in playlists; any other only plays there.
- **Radio Browser** is written and tested, and switched off (`PLAYS_LIVE`):
  the player reads files that have an end. Stations over https only; no
  station's own picture is asked for, which would show the member's address
  to that station's server.

**Home** is drawn from what the last visit left on the device and asks
nobody. Rows older than six hours are asked for behind it, one question at a
time, and the page is told as each comes. A source that does not answer in 8
seconds is left alone for 20, or for as long as it says (429, 503). Its rows
stay as they were; with none kept they are not there. A row with fewer than
four records, and a record already in a row above, are left out.

**Popular** is what people kept. Plays are easily made by a program: some
labels have as many plays this month as in all their years. So a record's
score is its favourites, plus twice its reviews weighted by their stars,
plus four times the logarithm of its plays without this month's, plus twice
the logarithm of this week's, counted up to three times its usual week. One
record of a maker and two of a label in a row. New is by the date it came,
under the same limits. Left out of rows: speech, samples and tests, records
made by a machine by the hundred, a label's number for a name, no maker.
Titles are cleaned of the label's number and the maker's name.

**Search** sends a source the words typed, after a pause of 250 ms and only
if no letter was typed since. Each search carries a number that grows; an
answer a newer one overtook says so and carries nothing. The last word may
be half typed, and a word of four letters or more may have one wrong; where
that finds nothing, a word of seven or more is asked for once more with two.
The order is how well a record matches, then how popular it is. Where the
source has nothing, the records this device has seen that nearly match are
shown: what the suggestions name is found below them too. The page has one
row of albums and one of artists: the library's own first, then what was
saved, then the source's. One that is in the library already, by its title
and maker without accents, signs and capitals, stands once, as the person's
own. With "Your
music" chosen in place of "Everything" (on the search's page, and before a
letter is typed) no source is asked and the words stay on the device; the
choice is kept on the device.

**Suggestions** come from the device alone: the library, playlists, recent
searches, what was played and what the catalogues answered before. One
letter wrong or two swapped in a word of four to six letters, two in a
longer one ("bethoven", "beehtoven"). 62 ms for 50,000 songs and a wrong
letter on the build machine (2026-12-25). Before anything is typed: the
recent searches, each removable, and the genres.

**Kept on the device**: answers, covers, the last 30 searches and the last
100 records played, sealed under a key of this device, each file named by a
keyed hash, bounded in number. They are not synced. Forgetting a search also
forgets what was answered to it and to its first letters.

**Playing** a record queues all its songs from the one pressed. Their sizes
are in the listing. The first 256 KB are asked for in one request, sent to
the server the Archive names for the item, and each 64 KB is used as it lands:
the first sound waits for the first of them, or for the one behind a picture
in the file's tag. The first 8 KB name where the sound begins behind a picture
longer than that answer: that place is asked for at once, and the rest of the
picture is let go. The start of a song is asked for ahead when the pointer rests on
it for 120 ms or a finger touches it, when its record is opened, and when one
of the three songs before it plays: a press then waits for nothing. The first
eight songs and records on the screen are made ready too, once the page stands
still for 400 ms: one after the other, behind what plays, no more of them when
the page shows others, and none on a metered network. The last
40 such starts are kept in memory. The next song, whatever its source, is also
opened as soon as the one before it plays with half its buffer behind it, and
Next plays what was opened. A record's songs are asked for once, however many
wait for them, and not behind the rows of Home. A jump reads near its place by the file's own table
(within a hundredth of the song), not all before it. In a FLAC the place is worked out
from the time and put right by the frames found there, one or two requests, and
lands exactly. A song or a jump let go
of ends its wait: the next does not wait for an answer nobody needs.
While the last 64 KB in hand plays, the next 256 KB are asked for, and each 64 KB
of them too is used as it lands: a song plays on where the line is not much faster
than the song. The starts of the songs that follow come one after another, behind
what the song that plays needs. A press has the line to itself: what is on its way for the songs asked ahead
and for the song left stops there, and is asked for anew when it is wanted.

**Another server's album and a plain item of the Archive** play the same way:
the whole album or item from the song pressed, the next one opened before it is
due, and the start of a song asked for ahead when the pointer rests on it, the
first one's when the page is opened.
The sizes are as the server or the Archive listed them; a server that sends another
copy than it listed says how long that is with its first answer. Where one size
is missing only the song pressed is opened, and an item's page goes on to the
next file itself. A server is asked over the connections its page came by. An
episode is asked for ahead in the same way, the newest not yet heard when its podcast is opened. A feed, an album or an item a page has
shown is not asked for again for 15 minutes by a press on that page.

With the network away a song is not passed over. What was fetched plays on;
then it is silent, and goes on where it was, by itself, within a few seconds
of the network's return. A read that found nobody counts as that only while
the users service does not answer either (asked then, with nothing of the
person's in it); with the network there it is the file's own fault, and the
next song plays. A record opened or pressed meanwhile comes when it is back.

**Radio and the mix** (`catalogue/mix.rs`) keep it playing, from the sources
there are and no other. A radio begins with the song pressed (a song's menu,
the radio symbol of a record, album, artist or playlist, a song of Home) and
goes on into others: of a song of one's own, the songs by the same people and
of its genres in the library, one of each in turn, and records of the same
genre in the catalogue; of a record, the maker's others and the records of
the genres it stands in, or the popular ones when no genre of it is on the
device. The mix goes by the last 10 records and 10 own songs pressed on this
device and by what is near to them, asking nobody what that is; with nothing
played it takes the popular records and the library. One song of each record
in turn, none twice, whole songs (1 to 15 minutes) before others. The first
song sounds as fast as any; five more are found behind it and added when
fewer than three are left, so a record is asked for when it is about to play.
A source that does not answer is left alone for a minute. The own songs
pressed are kept as the records played are (sealed, on this device, 100),
forgotten with them, and not kept while history is paused. Home shows the mix,
radios of the makers played and of the person's artists, from the first visit
on too, when they are those of the popular records, and a song of each
of the 12 most popular records; those records are asked for once and kept.

**How long it took** is a line in `music.log` beside the device's files:
`press 412 ms` or `jump 38 ms`, from what the person did to the first sound
handed to the output. The milliseconds and nothing else: no title, artist,
address or time of day. Past 64 KB it begins again. It never leaves the
device.

The commands: `catalogueHome`, `catalogueRow`, `catalogueSearch` (one source
at a time, so a slow one holds up no other), `catalogueSuggest`,
`catalogueRecent`, `catalogueAlbum`, `catalogueArtist`, `catalogueWarm`,
`cataloguePlay`, `radio`. With
`kept` a row, search, album or artist answers from the device alone. Covers
are at `photo:` `/<token>/mr/<source>/<id>`.

**On the screen** (David, 2026-12-25: built into the app and looked at
there, no more pictures first). Home opens with the person's own quick
tiles, what was played lately and rows of covers, each with a play button;
adding music is under `+`, not on Home. Rows come in place: one that did not
change stays where it was scrolled. The first time, their places are shown
until they come; with no network and nothing of one's own, Home says how to
add songs. A record can be saved: it is then among the albums of the sidebar, on Home
and in the search, on every device (`music/p/saved`, by catalogue and id,
the later word of each standing; its songs stay with the catalogue).
A record opens with its cover, its songs, each with a play
button at its left that is always there (pause for
the one that plays), its maker, and at the foot
its licence and where it is from. The large play button of a record, album,
artist or playlist is a pause button while a song of it sounds, and goes on
where it was paused; a list that has played to its end begins anew, and a
song started from another list that has it too leaves the button at play.
Beside it Save, Follow, radio, plus and More are symbols with a name and a
tooltip; saved or followed, the heart is amber with a dot under it. A press shows in the bar at once, and the
newest press is the one that plays. Music's own settings are a page of
Music, opened from the person menu as every app's are.

Covers are everywhere a song or a list is named: each song's row, the queue,
the suggestions. A playlist and an artist have the cover of their first song
that has one. A podcast's picture and another Subsonic server's covers are
asked of the podcast's and the server's own address when they are shown, kept
in memory until the lock, 64 MB together; what is no picture is not shown.

The page takes the window's whole width: a whole number of covers shares each
row (three to eight, by the width of the page beside the sidebar), and they
grow with it. A phone's row stays cut at its side, which says that it goes on.

The page changes only where something changed (`fill` in music.js): a sync
that ends, a song added or taken out, the next song and a dialog leave every
other row, cover and scroll place as they are. What the app answers never
puts back what the person did after it was asked. Home keeps the rows it
stands with for the whole visit, only longer at their ends; what a catalogue
has in another order by then is there at the next visit.

On a phone the sidebar is the Library tab, beside Home and Search at the
foot. A press on the cover in the bar or beside the names opens the player over
the page, on a phone a press anywhere in the bar but its buttons; a second
press, Esc or its button closes it. In both the bar and the player the title
leads to the album or the record, as the player's large cover does, the
artist's name to the artist, and "Playing from" to the playlist, album,
artist, mix or radio the song was started from. The page says that at the press and the app keeps it with that queue, for as
long as the queue plays and in memory only.

The player shows what is known of the song (`hub.js`): its cover, title,
artist, album and where it plays from, the next five songs of the queue, its
lyrics with the line sung now, five more songs of its album, and more albums
or records by who made it. A part nothing is known for is not there. The
bar stays under it with its controls.

The bar's controls are symbols of the kit, each with its name and a tooltip:
shuffle, previous, play, next and repeat over the position, and at the right
lyrics, queue, where it plays, volume and full screen. One that is on is amber
with a dot under it, repeat one has a 1. The volume is this device's alone,
kept in the page's own storage; it moves in steps too small to hear and is
not shown while another speaker plays. In a window under 1000 px the volume
is its mute button, and on a phone, which has its own buttons for it, it is
not there, nor is full screen; there shuffle, repeat and the buttons at the
right are in the open player.

**The queue** is the person's to change. A song's menu, a playlist's, an
album's and a record's has "Play next" (after the song that plays) and "Add to
queue" (after the last); with nothing queued they play. In the queue a song is
taken out by its cross and moved by its handle, by the arrows on it or from
its menu. What plays goes on; taken out itself, it gives way to the next. A
song put in by hand is not of the list that plays, so "Playing from" is not
said of it. The queue opens at the song that plays, and what was moved stays
so when shuffle is turned on and off again.

**Keys**, inside the app: on Music's page Space plays and pauses, the left and
right arrows go 5 seconds back and on (several are one jump), and up and down
go through the songs from the one in focus. What is typed in a field, a menu
or a dialog stays there, and a button the keyboard stands on is pressed by
Space as elsewhere. A keyboard's media keys (play, pause, stop, next,
previous) work on every page of Commonty while its window has the focus.

**A song of a catalogue in a playlist** stands beside the person's own: from
the plus beside the song that plays, a song's menu (the button at the end of
its row, a right click or a long press) or a record's plus, which adds all of
it. It is drawn, played from the playlist and taken out with the catalogue
asked nothing but the sound itself, which stays there: one the catalogue took
away does not play. An app from before this neither shows such a song nor
drops it when it writes the playlist.

`+` beside "Your library" makes a
playlist or a folder of playlists and nothing else; songs, podcasts and
servers are added under "Add music". A song's row and an album have "Add to a
playlist". A change is on the page at once and then kept; one refused is
taken back and says why. Folders are one record of the person's own
(`music/p/folders`): the folders by id, and for each playlist the folder it
was last put in, the later word of each standing. The playlists do not name
their folder, so an app from before folders cannot drop it by writing a
playlist. A folder removed leaves its playlists, in none.

Search (`app/web/screens/music/search.js`) stands under the header's own
field. At each letter the results behind it follow (the person's own at once,
the catalogues' records under them, so nothing already there moves) and a
list of names from this device stands over them: Enter takes the one lit, the
arrows move it, Esc closes it, a play button plays without opening. Enter
before the list for the last letter is here waits for that list. With nothing
typed it holds the searches made before, forgotten one at a time or all, and
the genres. What is chosen or searched for with Enter is remembered; what is
only typed is not.

## Playlist import

- From files, no keys: Exportify and TuneMyMusic CSVs, Spotify's "Download
  your data" JSON, the Music app's playlist export (XML or text) on Mac and
  Windows, M3U and XSPF, and a pasted list of "artist - title" lines.
- Optional, for a person with their own Spotify developer app: its client
  id in Settings, PKCE sign-in, their playlists read. Not offered for
  Apple Music (a paid developer account).
- Matching, on the device, against every library the person can read:
  ISRC, then MusicBrainz recording id, then normalised artist and title
  with the length within three seconds, then fuzzy with a confidence. The
  screen shows each line's match and how sure it is; unmatched lines stay
  in the playlist as placeholders the person can fill, and can be searched
  in the free catalogues.

## Sharing outside Commonty

- A playlist can be shared as a list (David, 2026-12-20): a link to a
  public page showing its titles, artists, albums and lengths, nothing
  else. The list is sealed under a key after `#` in the link, as other
  links (storage.md), so the box holding it cannot read it. No audio, no
  cover art from the library, no file of any kind.
- Someone with Commonty can import a shared list, matched against their
  own libraries as above.
- No public streaming of files, ever.

## Casting and speakers

- One output picker in the player: this device, Commonty devices nearby,
  Cast devices and groups, UPnP renderers, Sonos rooms and groups, and
  (later) Sendspin and Snapcast speakers.
- Cast: the shared verified path ([casting.md](casting.md)), loading the
  device's LAN URL; Cast plays Opus, FLAC, AAC and MP3, so the copy being
  played is sent as it is. A Cast group is one output, synced by Google.
- UPnP and Sonos: found by SSDP, controlled by SOAP (`SetAVTransportURI`,
  `SetNextAVTransportURI` where the renderer offers it, for gapless), with
  DIDL-Lite titles. Written ourselves (`quick-xml`). Sonos takes AAC,
  FLAC, MP3 and Vorbis to 48 kHz: an Opus small copy or a higher rate is
  decoded and served to it as FLAC or WAV by the device. A Sonos group is
  one output, synced by Sonos.
- The LAN URL, as Movies: a random port on the LAN address, a random
  128-bit token, one session, ranges answered, only to the receiver's
  address once it has fetched, until the cast stops, the app locks with
  nothing playing, or ten minutes of nothing asked.
- UPnP renderers prove nothing about themselves; Sonos's are remembered by
  their id, and one whose address or id changes is shown as new.

## Multi-room

- A group is made in the output picker from Commonty devices, and later
  Sendspin or Snapcast speakers. One device leads (the one whose queue it
  is); the others follow.
- Between Commonty devices: a protocol of ours over the iroh connections
  the app already has (transport.md), each peer checked against the
  signed account and organisation records. The leader sends the queue, the
  track, its start time on the leader's clock and the position; each
  follower that can read the library fetches and decrypts the track
  itself, so no audio crosses the network. A follower that cannot (a
  guest's device, a member without Read) is sent the decoded audio as FLAC
  over the same connection, once the leader's person has added it.
- Clocks: Sendspin's method, timed bursts on iroh datagrams and a Kalman
  filter for offset and drift; each device's output latency measured from
  its audio system and corrected. Target: within 2 ms between wired or
  Wi-Fi devices; Bluetooth outputs are refused for groups, their delay
  moving too much.
- Speakers that are not Commonty devices (later): the leader serves
  Sendspin, each speaker paired once by its code, then Noise-encrypted;
  and Snapcast for existing Snapcast clients (David, 2026-12-20),
  plaintext on the home network, accepted as casting is. Snapcast is off
  until turned on, and turning it on says: "Snapcast speakers get the
  music unencrypted over your home network."
- Cast groups and Sonos groups are not mixed with these: they sync only
  their own speakers.

## The in-app Subsonic server

- Off by default, turned on per device in Music settings, with the PIN.
  It says once: "Apps you connect can read your music and keep their own
  copies, outside Commonty's encryption."
- Listens on `127.0.0.1` (and `::1`) on a port picked once. HTTPS from
  the start (David, 2026-12-20), with the device's local certificate made
  for Passwords (passwords.md, Local HTTPS): one authority, one trust
  step, shared by both servers. The certificate, the secret path, the
  owner check, the Host and CORS walls and the slowing of guesses are one
  shared crate (`core/loopback`) used by Passwords and Music, not copied.
  A device that set up Passwords needs no second step; one that did not
  is taken through the same setup from Music settings.
- Every address under a per-device secret,
  `https://127.0.0.1:<port>/<secret>/rest/...`, 130 bits, as Passwords;
  the user name is `commonty` and the password a second random
  secret (an API key beside them), all shown with copy buttons and
  replaced with one press (which ends every client's access). Token auth (`t`, `s`: MD5 of the password
  and salt), plain `p` and `enc:`, and `apiKeyAuthentication`. MD5's
  weakness does not matter for a random secret on loopback.
- As Passwords: the other end's owner checked on computers (connections
  from another user closed); `Host` must be its own; CORS only for
  extension and desktop-app origins, never a web page's; wrong secrets
  slowed.
- Answers while the app can read the library; while locked, only `stream`
  for the playing session's queue (Playing while locked), else 401.
- About 45 endpoints, XML and JSON, tested against the spec's OpenAPI
  files; the mapping is in Assessments, 1. `jukeboxControl` drives the
  output picker and multi-room groups.
- On Android it lives in the media service while playing and in the
  app's foreground service otherwise (not `dataSync`, capped at six hours
  a day).

## The screens

Drawn on a canvas for David first, in the app's style:

- Home of Music: continue (the queue), recently played, recently added,
  playlists, and the person's most played; tabs Library, Playlists,
  Podcasts, Radio, Discover (catalogues); Import at the right.
- Library: albums (a cover grid), artists, songs (a list), genres; search
  over every library the person reads, each result saying which.
- An album or artist opens in the ribbon, as Movies' titles.
- Now playing: the cover, the bar, synced lyrics beside it, the queue,
  outputs; a mini player at the foot of every Music screen.
- Music settings: quality on data, downloads and cache caps, look-ups on
  or off, history, the Subsonic server, the small copies; per space, for
  admins, the rights.

## Threats

Each with its test.

```
T1  A box reads titles, artists, covers, lyrics or audio.
    Met: every object sealed and padded by storage.
    Test: import and play a library with known strings; scan every
    object the boxes received; no string, no cover bytes, no audio frame
    found.
T2  A box learns what is played from reads.
    Met: whole chunks read ahead, padded sizes; history only in the
    person's storage. Accepted: a box can see the same object read again.
    Test: a play reads only whole padded chunks; no request names a
    track.
T3  A family member reads another's playlists, history, stars or podcasts.
    Met: all in the person's own space.
    Test: proof (proofs/model/Music/Private) and a test that no read of a
    family library returns them.
T4  A member without the right adds, edits or deletes in a shared library.
    Met: devices fold the space's rights and ignore entries against them;
    freeing needs Owner.
    Test: entries from a writer without each right are ignored on every
    device; proof (Rights).
T5  A removed member reads songs added after.
    Met: a new epoch (storage.md).
    Test: the shared-content removal test run on the music namespace.
T6  Another program on the device uses the Subsonic server.
    Met: off by default; the secret; owner check on computers; slowed
    guesses; replaceable secret.
    Test: wrong secret and other user refused; an old secret refused
    after replacing it.
T7  A web page reaches the loopback server (DNS rebinding, CSRF).
    Met: Host check; no CORS for web origins; the secret.
    Test: a request with a foreign Host or a web Origin is refused.
T8  A Subsonic client keeps plaintext.
    Accepted, said when turned on; server off by default, closed at lock
    beyond the playing queue.
    Test: off on a new device; after lock only the queue streams.
T8a A program on the device reads the Subsonic traffic or poses as the
    server.
    Met: HTTPS with the shared local certificate (loopback only, its
    authority's key erased).
    Test: the shared crate's certificate tests; a plain HTTP request is
    refused.
T9  Someone on the home network fetches a cast stream.
    Met: 128-bit token, one receiver address, session lifetime.
    Accepted: traffic on the home network is plaintext.
    Test: another address, an expired token and a stopped session are
    refused.
T10 A fake speaker on the network gets music.
    Met: Cast verified (Movies); UPnP and Sonos remembered by id, a
    changed one shown as new; only the current track's URL is ever sent.
    Test: the Movies Cast refusals; a renderer whose id changed is not
    used without the person.
T11 A hostile file attacks the decoder or tag reader.
    Met: Symphonia (Rust); our tag reader bounded; libopus only decodes
    our own copies and Opus files after Ogg checks; the player in its own
    thread with a memory cap.
    Test: fuzzing and property tests (no panic, sizes checked) on tags
    and containers; a corpus of broken files.
T12 Look-up services learn the library.
    Accepted per service, each switchable off; never a box or Worker.
    Test: with look-ups off, an import and a play make no request outside
    the boxes.
T13 A shared playlist leaks music.
    Met: lists only, sealed under the link's key.
    Test: the shared object holds only the listed fields; no file key or
    object reference.
T14 A device on the network joins a group and hears it.
    Met: iroh with signed records; Sendspin paired; Snapcast off until
    turned on, its plaintext said when it is.
    Test: an unknown key refused before any message; an unpaired
    Sendspin client gets nothing.
T15 Downloads read after the device is lost.
    Met: sealed under the device key, gone at lock-out.
    Test: after lock-out no part opens.
T16 A box rolls back or forges library entries.
    Met: signed heads, anti-rollback (storage.md).
    Test: storage's rollback tests on the music namespace.
T17 A podcast feed attacks the parser.
    Met: no DTDs or entities, size and depth caps.
    Test: billion laughs, external entity and a 1 GB feed refused.
T18 Mobile data spent on originals against the setting.
    Test: a metered network plays the small copy unless the toggle is on.
T19 Lock-time playback widens what a stolen locked phone reveals.
    Met: only the current queue's file keys, and the addresses of its public
    files, are held, never the space's key nor a server's password; locked, the controls move only within that queue (David,
    2026-12-20: no unlock after any pause). Accepted: a thief holding the
    locked phone can play the queue's songs.
    Test: locked, nothing outside the queue opens (browse, search, another
    track, the Subsonic server beyond the queue); next, previous and seek
    stay within it; the keys are gone when the queue is cleared, the app
    quits or the device is locked out.
T20 A catalogue learns who listens.
    Met: asked from this device with the words or an item's id and the
    app's name alone; no cookie, account, box or name. Accepted: it sees
    the device's address, the words searched, what is played and what is
    asked for ahead (opened, touched, pointed at or on the screen).
    Test: every address asked in the catalogue's tests is the source's own
    and holds only the words or the id.
T21 A lost device, or another program on it, shows what was searched for.
    Met: answers and recent searches sealed under the device's key, files
    named by a keyed hash, the key let go at the lock.
    Test: neither the words nor the answer is in the file or its name; a
    forgotten search leaves no answer; a lock stops the refresh.
T22 What a catalogue answers is hostile: a script for a cover, an address
    of the person's own network, a file outside its item, a huge answer.
    Met: a cover is a JPEG, PNG, GIF or WebP by its first bytes; https
    only, after a redirect too, no address of this network; names checked; answers bounded.
    Test: an SVG cover, a station at 192.168.1.2, `../` in an id or a file
    name and a file of no size are refused; words typed stay words in the
    question.
T23 A catalogue plays what it may not.
    Met: only licences known to allow it, read again from the item.
    Test: noncommercial, unknown and missing licences, and an item only
    lent, are refused.
T24 A change to playlists on one device undoes another's: a song taken that
    is not the one seen, a folder's removal that takes its playlists along.
    Met: a song is taken by its place and its id together; folders are apart
    from playlists, and each folder's and each place's later word stands.
    Test: two devices change different things unseen and both stand; where
    the list changed meanwhile the same song goes, never the one now at its
    place, and one already gone is no error; a folder removed leaves its
    playlists, and one made in it meanwhile is made outside it; a folders
    record that cannot be read is never written over.
```

## Libraries

Approved by David on 2026-12-20: Symphonia, libopus, cpal and
androidx.media3. The later ones are listed for his approval when their
step comes, and the build stops there until he answers.

- **Symphonia** (MPL-2.0, Rust): decoding originals. Security-critical:
  it parses untrusted files, and a memory-safe decoder is the safe way;
  writing our own decoders is not reasonable.
- **libopus**, through a thin binding (`opus` or `audiopus` crate; libopus
  BSD-3): the small copies and Opus playback. Unavoidable: the reference
  Opus codec, no Rust encoder of its quality.
- **cpal** (Apache-2.0): audio output on every system (ALSA/PipeWire,
  WASAPI, CoreAudio, AAudio). Unavoidable short of four backends of our
  own.
- **androidx.media3** was approved and is not used: Android's own session
  and notification are enough (David, 2026-12-26).
- Later, each for David's approval when its step comes: `sendspin` (MIT
  or Apache-2.0) or our
  own implementation of the spec, with `snow` (Noise, Apache-2.0 or MIT,
  security-critical); `snapcast-server` (GPL-3.0) only if Snapcast output
  is wanted; `rusty-chromaprint` (MIT) for AcoustID; `cd-da-reader` (MIT)
  and a FLAC encoder for CD ripping.

Written ourselves: tag reading, the Subsonic server (on `axum`, already
used), MusicBrainz, LRCLIB, Radio Browser, catalogue and feed clients,
SSDP, UPnP and Sonos control, MPRIS, SMTC and Now Playing, playlist file
parsing and matching, the multi-room protocol.

## Build plan

David, 2026-12-20: the whole service is the feature, so Music lands as
three pull requests, each a meaningful whole, this page folded into the
first:

1. The library and playing: this page; `core/music/core` (the tag reader,
   grouping, rights, history, matching, with property tests and the
   proofs Access, Private and Rights); `core/music/store` (the library in
   storage, originals and small copies, playlists, history, Trash, the
   family library, started as Movies' is); `core/music/play`
   (Symphonia, libopus, cpal, gapless, reading by range, playing while
   locked within the queue); Import (tags, the Opus copies, pictures from
   files); the Music screen (library, ribbon, now playing, queue, the
   walk's timing targets); quality on metered networks, downloads and the
   smart cache.
   When part 1 was built, three pieces of it moved to part 2 (2026-12-22,
   see Built and not yet): the family library in the app (it needs the
   signed Music rights record in accounts), the system's metered-network
   signal feeding the player's quality (the player takes it; each platform
   gives it differently), and the screens for downloads and cache caps (the
   store and the queue's own caching are built).
2. Beyond the library: the in-app Subsonic server over HTTPS on the
   shared loopback crate (with Passwords' step 1), tested against the
   OpenAPI files; the free catalogues and Radio Browser; podcasts;
   MusicBrainz, the Cover Art Archive, LRCLIB and embedded lyrics,
   AcoustID optional; other Subsonic servers as sources; playlist import
   and sharing playlists as lists.
3. Out of the device: casting (Cast, UPnP, Sonos and DLNA); multi-room
   between Commonty devices, then Sendspin and Snapcast speakers (their
   libraries to David first); media controls (MediaSession and Android Auto,
   MPRIS, SMTC, Now Playing); CD ripping (optional; its libraries to David
   first).

## Gaps

What Music lacks beside Navidrome, Plexamp and Spotify, in the order it is
built (David, 2026-12-26). Each says what it does, how it is built, the
shared part it stands on, and its state. The state is changed in the pull
request that changes it: **not begun**, **waiting** (for what), **open** (a
pull request), **in main**.

1. **Search that finds what it suggests.**
   - Does: a press on a suggestion always finds it, and what is typed is
     looked for in every source, each shown as it answers.
   - How: The catalogue, Search. Built in `app/music/src/catalogue` and
     Music's page.
   - Stands on: nothing outside Music.
   - State: built (#1639).
2. **The phone's controls, and the car.**
   - Does: play, pause, next, previous and seek on the lock screen, in the
     notification and on headphones; the music plays on after the lock. After
     that, the car's screen.
   - How: Android's own `MediaSession` and `MediaStyle` notification, with a
     foreground service of the `mediaPlayback` type while something plays; in
     Kotlin in the app, passing each press to the Rust player. No Media3 and
     no other library. Locked it works within the queue kept whole on the
     phone (Playing while locked) and shows that queue's title, artist and
     cover, nothing more. The car: Android's own `MediaBrowserService` over
     the same session, as far as it goes without a library or a store
     account; Android Auto lists it with its developer setting on.
   - Stands on: the app's Kotlin beside its other services
     (`app/android`), and `OfflineFile` in the store.
   - State: the controls are built (`Media.kt`, `music_phone.rs`), not yet
     tried on a phone or an emulator. The car's screen is not begun.
3. **A family's library.**
   - Does: an organisation has a music library, played and added to by its
     members; playlists, stars and history stay each person's own.
   - How: as Movies' family library and with no sharing of Music's own: the
     organisation's shared namespace `kind-5`, one for each access record,
     its thing derived from the record, started once by a member who may
     write (`Op::Open`). `app/music/src/music_family.rs` is what Music adds to
     the shared part. The header's space switcher says which library shows.
     - In the access record Music is the kind `kind-5` (accounts.md, Kinds of
       things). "Start the library" is offered once every app and box of
       the record's people knows it (`Device::takes_kind`), by itself.
     - A change there (tags, Trash, putting back, emptying) is kept with core's
       saves on this device (`Saves::keep_here`) and shown at once; no network
       is asked. It goes out behind that, after each unlock and after each
       sync, joined with what the others changed meanwhile. Taken off the
       library, or allowed only to read, the person is told once which songs
       were not changed, and sees the library as the others have it. With no room on
       the boxes it is said once, and the change waits. A song added is the same:
       its files are kept with `KeptFiles` until the boxes have them, and play
       from there (`music_family.rs`, `change`, `add` and `send`).
     - A song is in a queue or a playlist with the library it is in, so those
       of both libraries play in one queue. The playlist stays the person's.
     - Where a writer stood is folded from the access record at the position
       an entry names. That they could write when it came in is storage's
       word (who signed the file, checked at its ordered position), so
       a song stays when the person who added it leaves. An entry that
       names another writer than its signer is not read, and a mark that
       empties Trash counts only from an Owner.
     - A change is made on the device and stored, or neither: without a box
       in reach it is said not to have worked. The shared part has a waiting
       line for shared files (`Device::queue_shared_file`), not yet
       for an app's own namespace; Music uses that once it is there.
     - Read plays; a guest has it only where it is given. Write adds songs,
       edits their tags, lyrics and pictures, and puts them in Trash. Only an
       Owner empties Trash. That is Movies' rule; the finer setting in Rights
       in a shared library (who adds, who edits, who deletes) comes on top of
       it and can only take away.
     - People outside the organisation: by the links every app shares. A
       playlist goes out as a list only (Sharing outside Commonty).
   - Stands on: organisations and the access record (accounts.md), shared
     content (shared-content.md), the shared part for links.
   - State: built, and switched on. Not in it: looked-up lyrics and
     covers, its songs in the Subsonic server, and keeping them on the
     device for playing offline. An
     organisation cannot hide Music in its space yet (the users
     service's list of apps to hide).
4. **Playing one's own library: crossfade, equalizer, sleep timer.**
   - Does: one song fades into the next over a time the person sets; an album
     played in its order stays gapless and never fades. An equalizer with a
     few presets and the person's own bands. A sleep timer: after some
     minutes, at the end of the song, or at the end of the album.
   - How: in the player (`core/music/play`), on the decoded samples, before
     the volume. The crossfade mixes the end of the stream that plays with
     the next one, which is open by then. The equalizer is a row of
     second-order filters, written here, and lowers the whole by as much as
     its highest band raises, so that nothing clips. The timer is the
     player's own, so it holds with the window closed or the phone locked.
     A speaker sent the file itself (Casting) gets neither fade nor
     equalizer, and the setting says so.
   - Where: Music's settings, full width; the timer also in the player. The
     equalizer and the crossfade are kept on this device, as its speakers or
     headphones are its own.
   - Stands on: nothing outside Music; no new library.
   - State: built (`core/music/play`: `player.rs`, `equalizer.rs`;
     `app/music/src/music_sound.rs`). The next song counts as the one that
     plays from the moment it comes in; a fade takes no more than a third of
     either song. "End of the album" stops where the next song is of another
     album. After its minutes the music goes quiet over five seconds, then
     pauses.
5. **Adding songs from a phone.**
   - Does: "Add music" on a phone picks songs, or a folder with all in it, in
     the system's dialog.
   - How: the phone gives each file's name and address; Import opens one
     after another by its descriptor and reads it by range, as a file on a
     computer. No copy is made on the phone's storage.
   - Stands on: the apps' shared picked files (`app/shared/take`, `picked.rs`)
     and the phone's picker (`app/device`, `Phone.kt`), as Photos and Mail.
   - State: built, a whole folder too. Not yet tried on a phone.
6. **Download.**
   - Does: a song, an album or a playlist kept on the device, to play without
     a network; what is kept and its size in Music's settings.
   - How: "Keep on this device", the shared piece every app uses. Music says
     which files belong to what was chosen; keeping, sizes, room and removal
     are the shared piece's (Downloads and the smart cache).
   - Stands on: the shared piece (storage.md, Kept on this device).
   - State: built for the person's own songs, albums and playlists. A
     family's library, a podcast and a catalogue's song are not kept yet.
7. **A watched folder** on a computer.
   - Does: songs put into a folder the person chose are added by themselves.
     It goes one way: a file deleted there stays in Music.
   - How: looked through after each unlock and every few minutes; a file still
     being written waits, and what was taken is remembered, sealed on this
     device (`music_folders.rs`). A file whose very bytes are a song in the
     library already is not added again, nor is one added by hand; one deleted in Music does not come
     back. The folders are chosen in Music's settings.
   - Stands on: the apps' shared watcher (`app/shared/take`, `watched.rs`,
     `app/web/shared/take/watched.js`), as Photos' backup.
   - State: built.
8. **Chromecast.**
   - Does: plays on a Google Cast speaker or TV, chosen where the other
     speakers are.
   - How: Movies' own Cast part (`movies_cast.rs`, `movies_cast_auth.rs`:
     finding, framing, the device check with its pinned roots, playing) in a
     shared place both use, not a copy. Music gives it a song's address on
     the home network, as it does for Sonos (`music_cast_serve.rs`), and the
     container the speaker can play (Casting).
   - Stands on: that shared part.
   - State: waiting. The shared part is written, `app/shared/cast` in the
     draft #1694, and Music begins when that is in main. Music's own to
     write: serving the song, what is loaded again, paired TVs kept sealed,
     and the end of the cast at a lock.
9. **Media keys on computers.**
   - Does: a keyboard's or headphones' keys control the player while another
     window has the focus, and the system's own media panel shows the song.
     Today they work only in Commonty's window.
   - How: MPRIS over D-Bus on Linux (`zbus`), the System Media Transport
     Controls on Windows (`windows`), Now Playing on a Mac (`objc2`), each
     written here. Locked, as on the phone.
   - Stands on: those three, which the app has already; no new library.
   - State: Linux and Windows built (`app/music/src/music_keys.rs`): the
     song's title, artist and album, play, pause, next, previous, and on
     Linux a jump. The player says when something changes (`on_change`), on
     the thread that holds the sound output, so it holds locked too, within
     the queue. Without the cover: Linux takes it
     only as a file in the open. Not yet tried on a real desktop or on
     Windows. The Mac is not begun.

Beside Spotify alone, looked at as a new person with no music of their own
(2026-12-28), in the order it is built:

10. **What was listened to, and an artist's page.**
    - Does: most played this month, this year and ever; an artist's page
      begins with the songs played most and their albums, not one long list.
    - State: built (History).
11. **A playlist in the person's own order.**
    - Does: a row is dragged, or moved by the arrows on its handle; four
      covers make a playlist's picture.
    - State: built. In a list of more than 200 songs a row is dragged within
      those drawn at the time.
12. **Nothing empty at the first visit.**
    - Does: the side offers what is popular, or what begins each kind, until
      something is saved. Without a network at the very first opening there is
      only "Add your music": nothing to play is on the device. While Music is
      open a catalogue that did not answer is asked again by itself, every 20
      seconds and later once a minute, not before the time it named itself,
      and as soon as the network is back; Home fills while it is looked at.
    - State: built.
13. **Podcasts as Spotify has them**: speed, chapters, an episode's
    description, new episodes on Home.
    - State: built. The speed (0.5 to 3) is this device's, for all episodes and
      never for songs, at the voice's own pitch (`play/src/stretch.rs`).
      Chapters come from the feed (Podlove) or the file it names (Podcasting
      2.0), asked when the episode's page or the player is opened; those
      written into the sound's own file are not read. A podcast is found by its name or followed by its address, and goes on where it was left.
14. **Finding and sorting within a playlist.** State: not begun.
15. **A playlist several people add to.**
    - Stands on: shared content, as the family library.
    - State: not begun.
16. **Following an artist**, with what is new of theirs. State: not begun; a
    catalogue's records can be saved.
17. **The mix learns**: Your mix goes by what was played last on this device,
    not yet by History. State: not begun.
18. **Going on where another device stopped.** The queue is kept for every
    device; playing on another one from here (Spotify Connect) is not begun.
19. **Charts and songs of the big labels.** Not to be had: Commonty plays the
    person's own files and what is free to play.

## Built and not yet

Part 1 as it stands (2026-12-21). Built and tested here: the tag reader,
grouping, rights and the fold of signed versions (core/music/core, with
the Lean models); the library over storage, the person's own records,
Trash, downloads and the smart cache (core/music/store); the player
(core/music/play: Symphonia, libopus, cpal, gapless, ReplayGain, the null
output tests use); in the app (app/tauri/src/music.rs) the person's own
library, Import of files and folders (tags, covers, lyrics, the small Opus
copy), playing it on the system's output, covers by the `photo:` scheme,
the screens as David approved them (Home with its tiles and shelves, album,
playlist and artist pages, the bar with Queue and Lyrics, Music in
Settings with its way back), and Music in Settings, Apps and on Home.

Not yet, and what each waits for:

- **Playing while locked** is built for what is kept whole on this device
  and for the web's public files (podcasts, catalogues).
  Each stored object's parts are sealed under a key of their own (made from
  the cache key and the object's name); the app keeps the queue in the smart
  cache behind the window, and at a lock a queue every track of which is
  kept is given handles that hold one file's key each (`OfflineFile`) and
  plays on within the queue. A queue with a track not yet kept is dropped
  at the lock, with its keys, and the player stops. Tests: the store's
  `t19_a_kept_file_plays_from_its_own_key_alone`, the app's
  `a_queue_kept_whole_plays_on_when_locked_and_any_other_stops`.
- **A family library in the app** is built (Gaps, 3) with Movies' rule. The
  finer setting (who adds, edits and deletes: `Rights`) is not: the access
  record does not hold it yet.
- **Part 2, as built (2026-12-22, branch music-subsonic):** the OpenSubsonic
  server (core/music/subsonic; app/tauri/src/music_server.rs, off until
  turned on with the PIN, user name `commonty`, locked it streams only the
  queue's kept files), look-ups (LRCLIB lyrics, MusicBrainz release, Cover
  Art Archive cover; one request a second, off with one switch), and
  playlist import from M3U, PLS, XSPF, Exportify and TuneMyMusic CSVs,
  Spotify's JSON and pasted lines, matched on the device and looked over
  before saving (unmatched lines are left out: a playlist holds songs of
  the library, so the placeholders are not built). Not yet in part 2: Radio
  Browser and the free catalogues, podcasts, other Subsonic servers as
  sources, sharing a playlist as a list.
- **Metered detection, downloads and the cache from the window,** history
  (`played`), playlists and stars written from the window, the speaker
  picker beyond "This device", Radio and Podcasts (part 2),
  casting and media controls (part 3). Their places on the screens are
  drawn and say "Soon" or are left out; nothing claims them.
- **The walk's timing steps** (first paint under 100 ms, play under 200
  ms) are in the walk (app/tauri/src/walk_music.rs, the Music steps) and
  hold; `lake build` of the accounts proofs needs the laptop (Lean).
- **Storage's own ingest position** per object version: the store uses the
  newest record position the device knew when it first saw the version.

## Open

- Is Music free to everyone, subscriber or not? If so the Archive's records
  for noncommercial use may be played too (The catalogue, `NONCOMMERCIAL`).
  David decides.

David answered the first five questions on 2026-12-20 (Decided). New ones
found while building go here.

## Part 3 as it stands (2026-12-23)

Built and tested: casting to UPnP and Sonos renderers (core/music/cast: SSDP,
descriptions, SOAP, DIDL-Lite, the one-session audio address; the app's
`music_cast.rs` and `music_cast_serve.rs`), the speaker picker in the bar,
and the bar following the speaker (controls, place, the next song). Tested
against renderers written for the tests on loopback; not yet against a real
speaker.

Not yet, and what each waits for:

- **Google Cast**: the verified path is shared now, `app/shared/cast`
  ([casting.md](casting.md)): finding receivers, the proof of what one is,
  and playing. Music has yet to use it (its `Plays`, and its own end at a
  lock).
- **Multi-room** between Commonty devices, then Sendspin and Snapcast: the
  last two need David's OK on libraries.
- **Media controls** are built on the systems' own interfaces, without a
  library (Gaps, 2 and 9).
- **CD ripping**: its library needs David's OK first.
