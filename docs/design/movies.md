# Movies

Status: designed 2026-12-10 (David's decisions M1 to M8, in conversation,
and the defaults below). What is built is listed at the end.

This page covers Movies: a member's films and TV shows, kept in their
storage, looked up, watched on any of their devices or a TV, and shared
with their family. It replaces the old system's Movies & TV page. It sits on
storage (storage.md) for the bytes and keys, shared content
(shared-content.md) and accounts (accounts.md, organisations and grants) for
shared libraries, Photos (photos.md) for the way a video plays, compute
(compute.md) for the boxes that convert, and the app (app.md) for the
screens. Music is a separate app, later.

## Goals

- Everything is instant (David's rule, as in Photos): the library, a title,
  playing, seeking. No lag, and no cheap tricks: no placeholder posters, no
  blurry picture swapped for a sharp one, no spinner standing in for work
  that could have been done ahead.
- No box sees a title, a poster, a file name or who watched what, except a
  box converting a video, and only boxes whose owners can already see that
  library convert.
- Films and shows look and behave like the old Movies & TV page: poster
  rows, a hero, a title opened in a ribbon, seasons and episodes, resume
  and next episode.
- A family shares one library; what each person has watched stays their
  own.

## Shape

- One Movies app (M1) for films and TV shows: shows have seasons and
  episodes, resume, and the next episode. It is its own app on Home and in
  the space switcher, separate from Files and Photos, on the same storage,
  keys, sharing and quota.
- A library belongs to a space (M5): the person's own, or an organisation's
  (the family library), chosen with the space switcher (app.md, Spaces).
- Movies has a tile on Home and a switch in Settings, Apps (app.md, Apps),
  like every app.
- Adding happens in Movies itself (M4): an Import screen in the app picks
  files and folders, parses their names, matches them and adds them. Files
  dropped into Files do not become films.

## The library

What a library holds, under `movies/` in its space's storage. Every object
is sealed by storage like any other (storage.md, Key hierarchy); a box sees
only opaque, padded objects.

- A video entry per file (`movies/v/<id>`, a random id): the original's
  content name, its size, length, container and tracks (codecs, sizes,
  languages), what its name said (title, year, season, episode, episode
  title), which title it belongs to, and when it was added. Every entry is
  its own object, written only when that entry changes, as in Photos
  (photos.md, Duplicates): no device writes another's entries from a stale
  view.
- A title per film or show (`movies/t/<id>`): what the person or the match
  settled on (its name and year, film or show, its TMDB id when matched).
  An episode is a video entry naming its show, season and episode; a show
  is its title and the episodes that name it. A film may have more than
  one file (a director's cut); the first added plays unless another is
  chosen.
- The looked-up details per title (`movies/m/<title>`): TMDB's name, year,
  overview, poster, backdrop, and each season's episode names, overviews,
  lengths and stills, with when they were looked up (Metadata). Kept apart
  from the title so a refresh writes only them.
- Pictures (`movies/art/<name>`): posters, backdrops, episode stills, and
  stills from a film's own frames, already at the sizes they are drawn.
- Originals (`movies/o/<content>`): the file as it came, byte for byte.
  MP4 and MOV are kept streamable (the index first) in Photos' kept form,
  rebuilt to the original on export (`mp4.rs`); everything else as it is.
  Duplicates follow Photos' rule: the same bytes are stored once, after a
  byte-for-byte check, and nothing is ever deleted or merged for it.
- Phone-friendly copies (`movies/c/<id>`), when made (Playing).
- Subtitles (`movies/s/<id>/<n>`): sidecar files that came with a video,
  and ones found later (Subtitles). Those made from the sound are
  `movies/s/<id>/<hash>-made`: made again, they replace only each other.
- Trash: removing a title says so with Undo, and Movies settings lists what
  was removed from the library shown, each with Restore. Removing a title or a file moves it to Movies' Trash, kept for the
  same time as Photos' (30 days by default), then gone. The bytes are freed
  by the same freeing pass as Photos (marks, a week's grace, references
  counted again just before). A file another device added to a title already
  in Trash goes with the title, its days counted from when it was added.

Kept on the device, sealed under its own key as Photos does: the library's
index, every title's details, every poster and backdrop at the sizes drawn,
and the opening seconds of the videos most likely to be played next
(Instant).

## Several devices

Every device writes the library's records, one file each. Threats, each with a
test (`core/movies/store/tests/devices.rs`):

- A rename, Trash or restore made from an old copy puts back what another
  device (in a family library, another person) changed: each change reads the
  record fresh and writes over what it read.
- Two devices change a record before syncing and one change is hidden in a
  conflict copy: copies are folded in field by field, from what both were made
  from (`commonty_storage::merged`). A shared library keeps no conflict copies:
  a write behind another is refused.
- Emptying Trash takes a film another device restored: entries leave after
  Trash's days, but their files are only marked, and freed at least 7 days
  later, by the mark's clock and the device's own, if storage read again has
  nothing referring to them. A record not read, or clocks that disagree, free
  nothing (as Photos).
- A film changed here while another device deleted it for good
  (`core/movies/store/src/outlived.rs`). What a person changed (name, match,
  episode, in or out of Trash) brings it back, the title with its files, as
  long as the file is there; the entry then refers to the file, so it is not
  freed. A file neither listed nor known to be deleted, or a view of storage
  over a day old, settles nothing. What the app writes by itself (a place, tracks read late, a still)
  brings nothing back. With the file gone the entry goes too, and the device
  the change was made on says once "<title> was deleted on another device."
  That device alone writes; the others only do not show an entry that will go.
  A family's shared library refuses a write behind another, so it has none.

An entry that does not come, or does not read, stops nothing else: it stays
as last read, the page says one could not be read, and asks again by itself.
Nothing is freed while any record is unread. Photos' refresh does the same.

## Names

Copied from the old system's `shelf.js` (M2), and tested on the same names:

- A film: "Title (Year).ext", "Title.Year.1080p.BluRay.x264.mkv": the title
  is what comes before the year, the episode mark or the first release tag
  (2160p, 1080p, 720p, 480p, BluRay, WEB-DL, WEBRip, HDTV, DVDRip, x264,
  x265, HEVC, H.264), with dots and underscores read as spaces.
- An episode: "Show.S01E04.Episode Title.1080p.mkv" or "Show 1x04": its
  season and number, and the episode title from what follows the mark up to
  the first release tag.
- Folders help: "Show/Season 2/…" gives the show and the season when the
  file's own name does not. A file with no season in a show is season 1.
  "Show/S01E01.mkv" and "Show (2019)/1x01.mkv" are of the show their folder
  names, also when the episode is picked alone. A folder that only holds films
  ("Downloads", "TV") names none.
- Episodes that came in before this, each as a show of its own: such a show
  offers "Put these episodes together". The person names the show once (its
  folder's name was not kept) and sees what is found, two of the same number
  not both ticked. The files stay as they are, a show of that name takes them
  in, and each person's place goes with its episode, on their own device.
- Whatever the parse says, the Import screen shows it and the person can
  change it before adding, and later from the title's ribbon.

## Metadata

As the old system (M2):

- TMDB is asked from the device, never from a box, with the title and year
  alone: `/search/movie` or `/search/tv`, the first result. Its poster
  (w500) and backdrop (w780) are fetched at once, made into the sizes drawn,
  and kept. A show's season (episode names, overviews, lengths, stills at
  w300) is asked the first time the season is shown or imported.
- Once per title: what TMDB said, or that it found nothing, is kept, and not
  asked again until it is five months old. Past six months, TMDB's terms,
  nothing of theirs is shown: the title shows only what is ours (its parsed
  name and a still from its own frames) until it has been looked up again.
- A title TMDB does not know gets a still from its own frames: a tenth of
  the way in and not past five minutes, taken on the device at import from
  the file it is adding; if the device cannot decode it then, a frame a
  minute into its first playing.
- TMDB's credit is shown, with its logo, on any screen showing something of
  theirs: "This product uses the TMDB API but is not endorsed or certified
  by TMDB."
- The details and pictures are kept sealed in the library by whoever first
  looks them up with Write. Someone who only reads a shared library looks
  up what is missing on their own device and keeps it there.
- The TMDB read token is kept out of the repository: it is the users
  Worker's secret `TMDB_TOKEN` (David, 2026-12-10). The Worker hands it to
  a member's signed-in device on a request signed by one of the account's
  ways (`POST /v1/tmdb`, dated within five minutes); the device keeps it
  sealed to its own key and asks TMDB itself, so no Worker and no box sees
  a title. A box must not do the look-ups, since it would then learn every
  title. When TMDB refuses the token the device forgets it and asks the
  Worker again. The device sends it to TMDB with no account and no
  cookie. Movies settings has
  "Look up posters and details" (on); off, nothing is asked of TMDB and
  every title shows its own still.
- TMDB learns, from the device's address, the titles and years it asks
  about. Nothing else leaves.

## Instant

David's rule (2026-12-10, as for Photos): no lag, no cheap tricks. Met by
doing the work ahead, as Photos does:

- The library's first screen is drawn from the device's own copy: its
  index, details and posters, read in one call. No network on the way to
  the first paint, offline too. Target: first paint under 100 ms.
  Nothing waits for the storage client either (a sync can hold it for
  minutes): the library's keys are made ready at the unlock, as Photos'
  are. The page's head and Import are drawn before anything is asked;
  a library slow to answer, or that does not open, says so in a quiet
  line under them, never a blank page. TMDB and the boxes that convert
  are asked behind it.
- Posters and backdrops are kept at the sizes they are drawn (and twice
  that for hi-dpi screens), all of them, on every device: a library of a
  thousand titles is about 100 MB. Decoded off the main thread, around the
  viewport, as Photos' grid. A poster not decoded by the time it is on
  screen is a bug, never something to mask.
- Warm players (photos.md, Browsing): the hero's title, the first of
  Continue watching, the title open in the ribbon and the episode Play
  would start are held as paused players, their opening range read and
  their first picture decoded, so Play only starts them. Target: play
  starts under 300 ms.
- The opening seconds (about the first four, at full quality, and from the
  resume point for a title part-way watched) of the titles in Continue
  watching, each show's next episode and the newest additions are kept on
  the device, so a start never waits on the network.
- Nothing the window draws or plays waits on the storage client (a sync
  holds it for minutes) or reads the network with the library held:
  pictures, video ranges, a conversion's reads and pieces, warming, a
  refresh (read, then taken in) and saving a place each read or write
  storage with the library free. Every poster, backdrop and still is kept
  on the device once read (not in the recent cache, whose cap Photos may
  fill), so a title reopened draws at once.
- Seeks read from the keyframe before them by ranges, in parallel. Target:
  a seek inside a directly played file shows its picture under 100 ms.
- A converted stream (Playing) is started when the ribbon opens, not when
  Play is pressed, as the old page did: by the time Play is pressed the
  first segments are here. The converting box keeps converting ahead of
  the player and keeps what it made behind, so a seek inside that window
  is as quick as a direct one; a seek outside it starts the box again at
  the keyframe before, and the walk holds that to 500 ms.
- The walk holds these as failing targets, headless, on a slow, high
  latency fake network (Tests).

## Playing

Play direct when the device can; else a box converts on the fly (M3).

- Direct: the Photos path, unchanged (photos.md, Browsing): the page reads
  the file by ranges from the app's own address, mp4box.js fragments it, a
  MediaSource plays it, nothing re-encoded. For MP4 and MOV.
- Rewrapped on the device: a Matroska (MKV) or WebM file whose codecs the
  window plays is rewrapped into fragments by the app as it reads the file
  (no re-encoding, a few percent of one core), and the page appends them.
  This is how most films play: H.264, HEVC and AV1 with AAC, Opus, AC-3 and
  E-AC-3 where the window decodes them.
- Converted: when the window cannot play a track (an old codec, a sound
  format it lacks, an image subtitle to burn in) or the link is too slow
  for the file, a box converts it on the fly: ffmpeg on the box's own
  hardware (VA-API, NVENC or Quick Sync where the box has them, else
  software), to H.264 and AAC in fragmented MP4 segments of about two
  seconds, sent to the device over the box connection the app already has
  (transport.md), never through Cloudflare. The page appends them as it
  does the others. The player measures the link: a file whose rate is more
  than four fifths of what arrives plays converted at a rate that fits.
- Which boxes convert (the default set for M3, 2026-12-10): a converting
  box sees the video, so only boxes whose owners can already see that
  library: for a personal library, the person's own boxes; for an
  organisation's library, the organisation's boxes and the boxes of its
  members who have Read on the library. Never a box of anyone else, and
  never one whose owner has opted out of hosting for others (compute.md,
  The box owner's view) unless it is the viewer's own. The viewer's own
  boxes come first, then the library owner's, then the other permitted
  boxes, each by measured speed and spare CPU. With no permitted box free,
  the device converts itself when it can (a computer); a phone says it
  cannot play this here, and offers to make a phone-friendly copy.
- The box gets only what one file needs: a reference grant for exactly that
  file's stored objects (storage.md, Key hierarchy; the album mechanism),
  and the file's chunk keys, sealed to the box's key, for this session. It
  reads the chunks from storage, decrypts them in memory, converts, and
  sends the segments sealed to the device's session. Nothing is written to
  its disk; the session ends when the player stops or after ten minutes of
  nothing asked, and the grant with it.
- ffmpeg is fed untrusted files, so it is contained: it reads only the
  session's address (`-protocol_whitelist http,tcp`), with its demuxer
  pinned to the container recorded at import from a list of real video
  demuxers (never concat, HLS or another playlist); the session answers
  only sockets held by that ffmpeg (checked by the kernel's socket
  owners, as its token is visible on its command line), bounds each
  request's size and time and the connections at once. On a computer
  ffmpeg runs in bubblewrap where it can make its namespaces (the system
  read-only, home, /tmp and run directories hidden); where it cannot
  (stock Ubuntu 24.04 keeps unprivileged user namespaces from bwrap
  unless an AppArmor profile allows it), under Landlock (read only the
  system's folders, write nothing, execute only ffmpeg and its loader, no
  TCP connect or bind of its own; Linux 6.7 and later; from Linux 6.12
  its signals and abstract sockets kept within) and a seccomp filter (TCP
  stream sockets only, no socket pairs or TCP Fast Open, signals to
  itself only; no pidfds, SysV IPC, ptrace, mounts, namespaces, BPF, keys
  or modules). Every connect ffmpeg makes is handed to the app (seccomp's
  user notification): the app connects to the session on 127.0.0.1 and
  puts that socket in place of ffmpeg's, so whatever address it names it
  reaches its session and nothing else; with neither, nothing runs and the player says "Can't
  convert safely on this device" (a box converts when one can). Always
  with limits on memory, open files and core dumps; on a box as its own system user under systemd's
  sandboxing (ProtectSystem, ProtectHome, no new privileges, a memory and
  CPU cap within the allowance).
- Allowance (compute.md, Allowance): converting on the viewer's own boxes is
  unlimited; on another permitted box it is metered background work charged
  to the viewer, at most one conversion at once per viewer on others'
  boxes.
- Phone-friendly copy (optional, M3): from a title's ribbon, "Make a
  phone-friendly copy" stores a 1080p H.264 and AAC copy (about 4 Mbit/s)
  beside the original, made by the same permitted boxes or the device. It
  plays direct on every device and over slow links. It counts against
  storage. Off by default; a library-wide setting can make one for
  everything added.
- The player: Space or K plays and pauses, the arrows go back and on ten
  seconds, F is the whole screen, M mutes; the bar counts in the film's
  own time, whatever is converted.

## Progress, ratings and Continue watching

Always per person (M5), never shared, even in a shared library:

- Where a person stopped in each video, its length, when, on which device,
  and whether it is watched (past 95%, or under two minutes left, as the
  old page), with their rating of a title (one to five stars) and their own
  list ("My list"). Kept in the person's own storage
  (`movies/p/<space>/<title>`), sealed with their keys, whichever library
  the title is in: no one else in a family, and no box, reads it.
- Saved on pause, on close, every two minutes while playing, and kept on
  the device at once; the later of two devices' records wins per video.
- A rating and My list are kept on the device at once too. What the person's
  own storage cannot take now, offline or with the boxes away, is never
  refused: it is marked, and sent with the next sync.
- Continue watching: titles part-way watched, newest first; a show stands
  for its newest episode part-way watched, else the one after the last
  watched. Play on a show plays its next episode; the end of an episode
  offers the next, which is held warm from its last minute.
- "Stopped 42 minutes in, on the app on Linux": the device's own name.

## Shared libraries

- A family library is a library in a family organisation's space
  (accounts.md, Organisations): everyone with Read on its Movies thing sees
  it, as a family library in Photos. Guests do not.
- Adding to it and fixing matches needs Write. Removing a title needs
  Write; emptying its Trash needs Owner, as deleting any shared content.
- A change to it (a name, Trash and back, episodes put together, a cover) is
  kept in the account's saves before the page is answered, so it waits for no
  service and no box, and is shown at once, over each later reading of the
  library. Behind the window it is carried there, asked again by itself (2 s,
  then up to a minute apart, and after each unlock and sync) until it is there
  (`movies_waits.rs`). Made twice it is as made once. The device it was made on
  carries it; another of the person's does after a sync that still has it ten
  minutes on. A film added with no connection waits on its cover the same way.
  A film's days in Trash begin when it gets there, not when it was put there
  with no connection, for the title and its files; emptying passes over a film
  whose Trash or restore still waits on the device. Of two names the one that
  gets there last stands: one typed with no connection weeks ago replaces one
  somebody else gave since. A start of the app counts as a try of a film to add
  only once its library was reached (after five it is given up, and said).
  Only a real refusal is told, once, with what was typed there to copy: the
  library is no longer theirs to change (the change goes), or it has no room
  (it stays and goes in later). Starting a library makes keys, so that does
  wait for the service.
- The person's own library takes the same way between a start of the app and
  the end of its first sync, when what this device knows of storage is more
  than a day old: a change shows at once, a film added waits on its cover, and
  both go in after that sync. Later changes go behind those that still wait.
- Who reads and writes is hidden from boxes as for all shared content
  (shared-content.md, Who reads and writes).
- Removing someone from the family ends their reads (a new epoch they never
  get; the boxes refuse them within 10 seconds) and their place on its
  converting boxes, at once.
- What each person watched stays in their own storage (Progress): leaving
  a family keeps it, and joining one reads none of anyone else's.
- Built (2026-12-10): the family library is the organisation's shared
  namespace "movies", one per record, its thing derived from the record
  (`blake3("commonty movies family library v1", record)`), so everyone
  finds the same one without listing. Its objects are the namespace's
  files (titles, videos, details, pictures, originals); a film plays from
  its chunks read by range straight from the boxes (`Content::range_file`),
  the namespace opened once per film. Movies came after organisations
  had records, so its key set is not made at a record's start: the first
  person who may write there starts the library ("Start the library"), an
  `Open` change that makes Movies' key set at a fresh epoch (accounts-core
  `Op::Open`, proved in `AccountsProofs/Access.lean` to happen once and only
  from a writer). Every record made before folds exactly as it did, so no
  shared Files, Git or Photos content moved epochs. Movies sits on Home in
  an organisation's space beside Files and Git, and can be hidden there.
  Its videos convert on the viewer's device for now (no box is handed a
  shared namespace's file).

## Import

The Import screen (M4):

- "Add films" and "Add a show" pick files or folders in the system's dialog
  (from Rust, as Photos' import; the window names no path).
- Each file is parsed (Names), grouped (episodes under their show and
  season), and matched (Metadata) on the device while the screen shows it:
  a row per title with its poster, name, year and kind, and per show its
  seasons and episodes found. A match can be changed by searching TMDB by
  name, or turned to "No match".
- Sidecar subtitles beside a file ("Film.en.srt", "Film.srt") come with it.
- Add stores the originals, streamed (files are large: never held whole,
  as Photos' `add_big`), takes the stills it needs, and keeps the details.
  The screen shows progress per file; closing it does not stop the upload;
  a stopped upload resumes where it stopped and nothing is half kept.
- A file already in the library (the same bytes) is added as a second
  entry for its title without storing it again.

## Player

- The picture fills the window. Over it, by the bar: play, ten seconds back
  and on, the sound, the time; the soundtrack when the film has
  several, subtitles, speed, a TV when one answers, picture
  in picture where the window can, the whole screen. Each is an icon with its
  name for a pointer that rests on it. All fade after 3 s of a still pointer.
- The soundtrack chosen plays on from the same place, and its language is the
  person's (`movies/prefs`): a film that has it opens with it, else with its
  first. An MP4 the window plays itself needs no converter for this. A box is
  told in the order's copy byte; one from before this plays the first. A TV
  plays the first.
- Paused, the picture steps back behind the film's name, its year, length and
  quality, what it is about, and what to do: Play, Start over and, for an
  episode, Next episode (also in the row while it plays). They stand low at the
  left; nothing stands in the middle of the picture, and the captions move over
  the words, however many lines these take.
- An episode's player lists the show's episodes, a season at a time, as its title
  does, with the one that plays marked; a press plays another in its place.
- An episode's last 15 seconds show the next one in the corner: its picture, its
  name and the seconds left, with Play now and Stay here. It begins by itself at
  the end; after four in a row with nobody touching anything it waits. The whole
  screen stays from one episode to the next.
- The window is told when it has all of a film: it waited at the last picture for
  good where the file says it lasts longer than its picture (subtitles past it).
  A film that all the same stands still in its last half second for 1.5 s has
  ended. Play then begins it again.
- The bar is thin until a pointer is on it; its knob stands where the played part
  ends, and shows under a pointer, by the keyboard and while paused.
- While it plays the overlay stays small and is drawn once: each large
  see-through layer over the picture made a jump 50 to 100 ms slower where no
  graphics chip draws (2026-12-26).
- A finger: a tap shows or hides the controls, two on a side jump ten seconds.

## An evening with a film

What a person does, and what happens (2026-12-29: by reading, and what is marked
tried, in tests or with the real converter):

| They | What happens | Missing |
|---|---|---|
| look for a film | Movies shows rows; Home's search finds films and shows by name or year, and an episode by its name, in their own library and their families' | |
| start it on the TV | cast to it, or the app for Android TV; a film the TV cannot play is converted by the device that casts | |
| start it in a browser | | there is no Movies in a browser |
| want subtitles in another language | every language the file or its neighbours hold, the last one chosen by itself | a subtitle file added later; a language found online |
| are rung up, and pause | the pause may last as long as it likes (tried: 95 s; before, a converted film lacked some pictures after about a minute) | on a phone the film does not stop by itself for a call |
| lose the line | what is here plays, the rest is asked for each second and goes on by itself, and after 8 s a line says so (tried; before: "This device cannot play this file yet", or the film ended early) | a jump while no box answers, on a device that cannot convert, still ends in an error |
| have a slow line | a converted film is made at 1080p and 8 Mbit/s, whatever the line | the quality does not follow the line |
| go on tomorrow elsewhere | the place is kept at a pause, at the end and every two minutes, and offered on every device | |
| missed a sentence | ten seconds back, by key, button or double tap | |
| fall asleep | after four episodes in a row untouched the next one waits | a sleep timer, as Music has; the phone's screen is not kept on by us |

## Jumps

Goals, from a key or a click to the new picture: 100 ms inside what is loaded,
300 ms elsewhere; the clock and the bar move at once, before the picture. The
walk's PlayerJumpTimes measures them until the player says it has landed;
PlayerJumpSeen measures the same jumps until the new picture stands on the page (in three passes, each three of each near by and two far, the median of all judged;
`WALK_RTT_MS` makes the link to wherever the film is converted a home network's
(5 ms) or a relay's (120 ms) answer time; the numbers are in the pull request
that made them).

- Inside what is loaded, by a key ten seconds on or back: the window's own seek.
- Far on, where nothing is loaded: the conversion is asked for and answers
  (one round trip), its first piece is fetched (another), appended, and the
  window seeks and draws: two round trips and a start of ffmpeg more than a
  jump inside what is loaded. It is asked for at the click, while the picture
  before the jump is made to stand.
- Two conversions are kept, so a jump on another's heels ends the older. Its
  refusal ("no such session") is not the film's end, which only "the end" is:
  taken for it, the film's length was cut to what was loaded and the jump landed
  there.
- The pointer resting on the bar for 0.4 s begins the conversion from a second
  before where it is (the bar lands on whole seconds) and fetches its first
  piece; a click there or up to a second and a half after it takes it, and pays no
  round trip. A box converts for others too, so: one such
  stream at a time per player; none while another conversion of this player has
  not answered or a jump waits for its picture; a new one only 1.5 s after the last was asked for (the pointer
  moving along the bar starts none after another); it is let go if the pointer
  leaves for 1.5 s, if nothing takes it in 15 s, and at once on an error, on
  casting, on closing the player, on the next video and on a lock (a lock ends
  the player). If it failed by the time a click takes it, the jump asks again the
  ordinary way, and only that failing is said.
- A film played as it is (MP4, shared/video/video.js): its pictures are given to the
  window at the time its edit list says, not at the file's raw time. x264 and
  phones write them two pictures late; the window reads no edit list of a piece,
  so a jump to a key picture's own second began at the key picture before it and
  a whole group was decoded and thrown away (85 to 113 ms, now 30).
- A jump out of the stretch being read lets go of what the window holds once the
  jump has begun and before the new pieces are given. Given over pictures it was
  playing from, they left its decoder without their key picture: grey blocks
  until the next one, one jump back and on again in 120. Not before the jump:
  with nothing held, one to where it already was set its clock wrong.
- A touch has no hover: a tap on the bar is a far jump with nothing asked ahead.
  A finger dragged along the bar and held still for 0.4 s before it lifts goes
  through the same handler (pointer events of a touch drag), untried on a phone.
- The window drops its picture as a jump begins, and shows black until the new
  one is there: a moment while it plays; paused, now and then until it plays on.
  To hold the old picture meanwhile costs a copy and the frames until it stands
  (some 95 ms drawn in software; a frame less, and black shows): not done until
  it costs a frame at most.
- No decoder is given a picture without the ones it is made from
  (`app/web/shared/video/pieces.js`), or it shows a broken one until the next
  key picture, or stops:
  - Each piece of a rewrapped or converted stream is written again without
    composition offsets under zero: the window (GStreamer's qtdemux) moves a
    piece by its own lowest one, and a key picture moved onto its neighbour's
    time was dropped, in plain playing too. The film's first pictures are decoded
    in quicker succession, so none is decoded before 0 (such were dropped too).
  - The pictures shown before the first key picture after a jump, which are made
    from ones before it (open groups, as on discs), are cut. For H.264 what the
    window holds is let go first, as it begins jumps inside it by itself.
  - A piece that ends just before the place jumped to, or lacks just that
    picture, is appended together with the next one.
  - A jump to where what is loaded ends (0.2 s before to 0.5 s after): the window
    takes the place as loaded and gives its decoder the next pictures without
    their key picture (H.264 smeared, AV1 waited for good, a rewrapped film's
    decoder stopped). That end is let go before the jump and read anew.
  - A file played as it is is read until 20 s ahead of the place by where the
    reading has come, not by what the buffers hold: sound from an earlier jump
    hid a hole in the picture, and the film stood there for good.
  - The next of several jumps begins once the picture of the one before is out
    (a quarter of a second at most): begun as it landed, it hung the window's
    player.
  - A jump in a file played as it is resets the window's buffers (`abort`)
    before it feeds them from the new place.
- If the window's decoder stops all the same, the film goes on from the same
  place, encoded anew, and that film is encoded anew while the app runs.
  One case is known: GStreamer 1.24.2's software H.264 decoder stops when it
  begins at a key picture of an open group (it makes up the pictures before it
  and loses count of them; `gst-launch-1.0` alone shows it, with nothing cut).
- A film's pieces do not each begin with a key picture. While a jump waits for
  a place not loaded, the stream it left adds nothing more: the window took that
  piece for the one it waited for, AV1's decoder refused every picture of it and
  the film stood there on a wrong picture (`tests/movies/jumps.py --edge` makes
  such jumps: two in 23 before, none since).
- A jump whose place is loaded and that has not landed in 3 s is made again;
  if that does not land in 3 s either, the player is begun again there, playing
  or paused as it was (AV1, now and then: WebKitGTK's player never landed any
  jump again), three times in half a minute at most.
- `tests/movies/jumps.py` makes 200 jumps in each of fifteen films made for it
  (H.264, HEVC, 10 bit, AV1; open and closed groups, and one with ten seconds between its key pictures; played as they are,
  rewrapped and converted) and reads the window's screen about 60 times a second:
  no green, half or foreign picture, and none that differs from what ffmpeg
  decodes in software. Black fails it too; with `--black MS` black for up to that
  long after a jump is told and not failed. It says what short and long jumps take until the screen shows them. Run by a person, not in CI: it takes
  up to an hour. `--hand` skips about with the display's own keyboard and mouse:
  arrows tapped and held, the bar dragged and clicked, playing and paused. `--gpu` is for a computer whose graphics chip decodes,
  `--green` for one that shows wrong pictures: films at the sizes films have, the wrong pictures kept, the decoder named.
- Tried and not kept: keeping the ranges of what was played when a jump begins
  another stream (a jump back is then inside what is loaded). A jump into the
  end of an earlier stream's range stalled, and the ranges fragmented over a
  slow link (a jump that never landed in 6 s). The conversion for a jump back
  is begun as for any other jump.

## Subtitles

M7:

- Embedded text tracks of a Matroska file (SRT, ASS and WebVTT; also the
  ones its maker compressed, zlib or header-stripped, as mkvmerge did until
  2013) are read by the device at import and shown by the page as WebVTT
  cues; ASS's styling is dropped, its text kept. A track in a compression
  this cannot undo (bzip2, lzo, encryption), one that unpacks to more than
  64 KB a line or 16 MB in all, and those of an MP4 stored in pieces are kept as unreadable with the reason, and the
  Subtitles menu lists them as such: a film whose subtitles cannot be shown
  says so, it never shows nothing, and one without any says "No captions in
  this film".
- Each subtitle is kept on this device too, at import and at the first read
  of one that came from another device, and read from there: a read never
  waits on a sync or a slow box. One that cannot be loaded is said in the
  player, and playback goes on.
- The timed text (tx3g) of an MP4 is read the same way, from its index and the
  text's own places. A film added before its own subtitles could be read (an
  MP4's, or compressed ones in a Matroska file, of which nothing was said) has
  them read behind the window from the stored original, a film at a time, with
  nothing held: a Matroska file's by its index, never the whole film. One the
  index does not list is said. The film being watched does not wait its turn:
  the player asks for its own as it opens, says in the menu that they are being
  read, shows them there as they come, and turns on the person's language.
- Sidecar .srt, .vtt and .ass files ("Film.en.srt", "Film.English.srt",
  "Film.en.forced.srt", "Film.srt"), in UTF-8, UTF-16 or windows-1252, are
  kept with the video and listed by their language.
- Image subtitles (PGS, VobSub) are shown by having them burned in by a
  converting box or device, for that viewing only; where nothing converts, the
  menu says so.
- Optional OpenSubtitles search, off by default (Movies settings): the
  device asks with the title, year, season, episode and language, never
  the file or its hash, and keeps the chosen file with the video. It needs
  the person's own OpenSubtitles account (entered in Settings, kept sealed
  in their storage) for downloads.
- Captions come on by themselves: in the language chosen last, else the app's
  own, else the first the film has. Off, once chosen, stays off. The language
  and size are remembered per person.

## Downloads

M7:

- "Download" on a film, an episode or a season keeps it on the device,
  sealed under the device's own key (as Photos' cache), for watching
  offline. Downloads play by the same paths, from the device.
- The phone-friendly copy is downloaded when there is one and the device is
  a phone; else the original.
- Optional auto-remove (Movies settings, off by default): a download is
  removed once watched to the end, and a show's next episodes are
  downloaded in its place, up to a number of episodes the person sets.
- A space limit per device (default a quarter of the free space), and the
  oldest watched downloads go first when it is reached.
- Downloads go when the device locks out the account or is removed, with
  the rest of its sealed data.

## Casting

M6, built last:

- Google Cast and AirPlay from the app: a cast button in the player and
  the ribbon lists the receivers on the network (mDNS); a phone or computer
  is the remote.
- A receiver fetches over plain HTTP and plays itself, so the casting device
  serves the decrypted stream to the TV: on a random port of its LAN
  address, at a URL with a random 128-bit token, for that session only. The
  server answers only that URL, only to the receiver's address once it has
  first fetched it, and only while the session lasts; it stops when the
  cast stops, the app locks, or after ten minutes with nothing asked.
- What the receiver can play (Cast's default receiver: MP4 with H.264 or
  HEVC and AAC; AirPlay: the same and HLS) is served direct; anything else
  goes through the same converting boxes or device, and the casting device
  relays the segments.
- Accepted: anyone on the home network who can see the traffic sees that
  film while it is cast. The video leaves the app only to the receiver.
- Finding TVs, the proof of what one is and playing on it are the casting
  every app shares ([casting.md](casting.md)); `movies_cast.rs` keeps the
  paired TVs, says what is played, and ends the cast at a lock.
- Closing the player leaves the TV playing; the TV button again stops it
  and the film goes on here from where it got to. Play and pause on the
  TV's own remote show in the window.
- A film the TV does not play as it is (`movies_cast_film.rs`): MP4 or MOV
  with H.264 or HEVC and AAC goes as the file. Any other goes as HLS, in
  pieces of fMP4 made where the window's own conversions are (a box, or this
  device): H.264 of eight bits and HEVC are copied, cut at the film's own
  keyframes (`core/movies/core/src/keyframes.rs` reads them from the file),
  with the sound made AAC; anything else is encoded again, in even pieces.
  A TV that refuses a film is given it encoded again, once; if it refuses
  that too, the window says so.
- The list names the whole film from the start
  (`core/movies/convert/src/hls.rs`), and a piece is made when the TV asks
  for it. So a jump, from the window or the TV's remote, is the TV asking
  for another piece: the conversion before it ends and one begins there. A
  film paused past the ten minutes above is loaded anew where it stood.
- Subtitles: a Chromecast is given the text ones beside the film and told
  which to show; an AirPlay TV gets them in the HLS list, so a film with
  one chosen goes in pieces there. Picture ones are burned in, which encodes
  the film again. They can be changed while the TV plays.

Threats of the pieces, each with a test (`movies_cast_film_test.rs`,
the shared casting's own, `hls.rs`, `keyframes.rs`, ffmpeg's `sandbox.rs`):

- Someone else on the network asks for a piece, or guesses at one: every
  name is under the same random address, to the one TV, and none answers
  once the cast ends or the film is loaded anew
  (`a_tvs_pieces_go_to_the_tv_alone`,
  `a_refused_picture_is_converted_and_the_old_address_ends`).
- A TV jumping about keeps a box busy: one conversion at a time, the one
  before ended first, and requests at once share it
  (`a_jump_begins_another_conversion_and_ends_the_one_before`,
  `requests_at_once_share_one_conversion`).
- A damaged film's index or a conversion's bytes: refused, never a panic,
  and lengths are bounded (`a_damaged_index_is_none_and_never_a_panic`,
  `damage_is_said_and_never_a_panic`).
- A receiver that is not the TV: it must prove itself (casting.md) before
  an address is sent, and nothing is served before that.
- Later, kept open: an Android TV app. The library, metadata, progress and
  players are the app's own code, so an Android TV build is the same app
  with a layout for a remote control; nothing in the library or the
  storage depends on casting.

## The screens

M8: the old Movies & TV look, redrawn in the app's style as Games was,
drawn first on a canvas for David:

- Header and space switcher as every app (app.md).
- The library: a hero (the title to continue, else the newest: its backdrop,
  a standing poster, the title, year, length, what is left, Resume and
  Start over), then rows of posters: Continue watching (wide, with
  progress), Recently added, Shows, Films, My list. Tabs All, Films, Shows;
  Import at the right. TMDB's credit at the foot.
- A title opens in the ribbon over the library, as Games: the big poster
  standing proud of the band, the title, year, length, overview, and Play or
  Resume, Start over, Download, phone-friendly copy, Remove. A show adds its
  season buttons and an episode list (a still, the number, the name, a
  line, the time left or its length), opened on the episode it goes on
  with.
- The player covers the window: the title, the bar in the film's time
  (what has played, and lighter, what is here ahead of it), ten seconds
  back and on, the sound (mute and a level, kept in the person's
  choices), subtitles, cast, the whole screen. The controls and the
  cursor go after three seconds with the pointer still while it plays and
  come back with any movement or key; paused, the controls stay. A click on the picture plays or pauses, a
  double click is the whole screen, and Space or K pauses whichever
  control was used last. The element is held to what the person asked:
  a play from anything else (a player readied ahead, a stream begun
  again) while they paused is undone. The TV button shows only while a TV
  answers on the network. CC shows only for a video with subtitles, or
  with some it cannot read: a menu of its languages and Off, the unreadable
  tracks said, and the size; the page draws the chosen
  cues over the picture itself, never touching the sound.
- Closing the player, and every two-minute save while it plays, draws the
  library and the title behind it again from this device's copy, so
  Continue watching, the progress bars and "Resume at" are current at
  once. A place saved on another device reaches this one by the change
  feed: the person's own storage signals Files, which names Movies too,
  and the Movies screen reads again in place.
- Import (above) and Movies settings (posters and details, subtitle search
  and account, downloads, auto-remove, phone-friendly copies). Built:
  posters and details on or off, subtitle language and size, auto-remove
  and the episodes kept ahead, what this device holds.

## Rules that matter, and their proofs

In `proofs/model/Movies/`:

- Who can see a library: a person's own library is read only by their
  devices; a shared library only by accounts with Read on it now, and
  never by a guest or someone removed.
- Progress is private: a progress record is written to, and read from, its
  person's own storage only; no read of a shared library, by anyone,
  returns another person's progress.
- Converting only on permitted boxes: every box chosen to convert a video
  of a library is owned by someone who can see that library, so no box
  sees a video its owner could not open.

## Tests

- The pure rules (names, grouping, next episode, Continue watching, the
  five- and six-month rules, progress merging, placement) as unit and
  property tests in `core/movies/core`.
- The walk, headless only (xvfb-run with `env -u WAYLAND_DISPLAY
  GDK_BACKEND=x11`, muted, never on a person's screen), with failing
  targets on a slow, high-latency fake network: library first paint under
  100 ms, play start under 300 ms, seek under 100 ms, a converted start
  under 1 s and a converted seek outside the converted window under 500 ms.
- The converter against real samples (H.264, HEVC, MPEG-2 and AC-3 in
  MKV), and a box test that a box whose owner cannot see a library is never
  asked to convert it.

## Order

1. This page; the canvas.
2. The core: names, the library, metadata rules, progress, placement; the
   proofs.
3. The library in the app: storage, the Import screen, TMDB, the screens,
   direct play, the walk.
4. Rewrapping on the device; converting on boxes and on the device; the
   phone-friendly copy.
5. Subtitles; downloads.
6. Casting.

## Open

- An Android TV app: later.
- Music: a separate app, later.
- Whether "Recently added" and "My list" stay as rows or become tabs: with
  the canvas.

## Built and not yet

Built:

- The rules (`core/movies/core`): names, folders and the Import screen's
  grouping; the library (seasons, episodes, the episode a show goes on
  with, Continue watching, Recently added, Trash); TMDB's five and six
  months, its search by title and year alone and its answers; each
  person's places, ratings and list, merged across devices; who sees a
  library; which boxes may convert. Property tests for the parser, the
  merge and placement.
- The proofs (`proofs/model/Movies/`): Access, Progress, Placement.
- The library on a device (`core/movies/store`): titles, videos and
  details each their own object, originals streamed in behind Photos' kept
  header, the same bytes stored once (after their stored header is read
  back), pictures kept here, opening bytes kept here from the start or the
  resume point, ranges for the player, progress only to the person's own
  storage (`Mine`), Trash and freeing.
- The app (`app/tauri/src/movies.rs`, `app/web/screens/movies/`): the
  person's own library; the `movies` command; pictures and ranges through
  the `photo:` scheme (`ma/`, `mv/`); TMDB asked from the device with the
  token the users Worker hands it (`POST /v1/tmdb`, the secret
  `TMDB_TOKEN`), kept sealed on the device; the library, the
  ribbon, the player and Import as drawn on the canvas; the Movies tile on
  Home and in Settings, Apps; the walk's steps with the timing targets.
- Converting on the person's own boxes (2026-12-10): the device places
  the conversion by `placement::choose` among the account's own boxes
  (Settings, Hardware), dials one on `commonty/movies-convert/1` and sends
  an order signed by its device key naming the box, the storage owner, a
  time within five minutes, a nonce and the stored file's chunks with
  their own keys (`Client::keyed_file`: no hash, so nothing is read to
  make it; no generation key is ever handed out). The box
  (`core/storage/net/src/convert.rs`) takes it only from a device of that
  owner, once, at most three at once and two per owner; it reads the
  sealed bytes from the owner's stripes as repair does (held to the
  owner's signed stripes, then to each chunk key's tag:
  `RefReader::chunk_keyed`), each chunk opened once per conversion and
  kept (24 MB) while ffmpeg may come back to it, and after a run of reads
  the next chunks (up to 8 MB ahead) read four at once before they are
  asked; and hands them by range over a unix socket to
  the converter service (`commonty-movies-convert`, `os/services/movies`):
  its own user, no key, no storage, a read-only system, no home, loopback
  only, a memory and processor cap, no new privileges; each conversion's
  ffmpeg runs as a user id of its own (`commonty.movies.uids`, no groups,
  no way back to privilege), and its session answers only sockets of that
  id, so one owner's hostile file cannot reach another's conversion. The
  box takes at most eight orders being read at once (two per connection)
  and checks an order's head (this box, the connection's own device, a
  device of the owner named) before it reads the rest. The device asks the
  storage Worker which boxes are the account's while it dials the box, and
  sends the order only once the Worker has said so: a box removed
  meanwhile gets none. Pieces come back on
  the stream; the device appends them as its own. A box that refuses or
  sends nothing in four seconds is passed over for the next, then this
  computer. Nothing is written to the box's disk.
- A still from a film's own frames at import, on a computer with ffmpeg
  (a tenth of the way in, not past five minutes), for a title with no
  picture; elsewhere a frame a minute into its first playing, as before.
- Track details at import (`core/movies/core/src/probe.rs`): the length
  and each track's kind, codec as MediaSource names it (avc1, hvc1, av01,
  vp09, mp4a.40.x, ac-3, ec-3, opus, …), language and picture size, read
  from an MP4's moov wherever it sits or a Matroska file's head up to its
  first cluster, never the film; every size checked, no panic on any
  bytes (property tests), and checked against ffmpeg's own files. Videos
  added before are read from storage by range at the next refresh. The
  window gets each video's length (the converted bar's length) and its
  MediaSource type.
- Rewrapping without re-encoding (2026-12-10): a file that is not MP4
  whose codecs the window plays (its MediaSource type from the import's
  reading) goes the converter's way with ffmpeg copying it (`plan::Copy`):
  the picture and sound as they are into fragmented MP4 at the file's own
  times, or the picture as it is with the sound made AAC when only the
  sound is not played. On this computer or one of the person's boxes,
  whichever converts; a few percent of one core. A film's chapters are
  left out (they came out as a third, text track), and B-frames are
  written as negative composition offsets, not an edit list, which a
  MediaSource ignores (the picture ran 83 ms behind the sound). ffmpeg
  runs at most three pieces and 64 MiB ahead of what the window asked
  for (it read a whole film into memory before); a piece not made in 20
  seconds is asked for again, never taken for the end of the film. A
  conversion that stops before its first picture says so ("the conversion
  stopped", with ffmpeg's exit status; its last error lines go to the
  app's log), never a black player waiting. ffmpeg is started from one
  thread that lives as long as the app: bubblewrap's `--die-with-parent`
  ties it to the thread that started it, and a command's short-lived
  thread ending killed it, sometimes before the film began and sometimes
  part-way.
- Subtitles (`core/movies/core/src/subtitles.rs`): sidecar SRT and
  WebVTT files beside a video and a Matroska file's text tracks (SRT,
  ASS/SSA with their styling dropped, WebVTT; read from its clusters,
  never the picture or the sound) made WebVTT at import and kept as their
  own objects (`movies/s/<video>/<n>`), gone with the video. The player's
  CC button goes through them; picture tracks (PGS, VobSub, DVB) are
  burned in by a converter (`plan::args` `burn`, on a box or here). The
  language and size chosen are the person's (`movies/prefs` in their own
  storage, every device), and a video in that language opens with it.
- Downloads: "Keep on this device" is the shared piece (storage.md, Kept on
  this device); Movies only says which stored files a thing is
  (`app/movies/src/movies_here.rs`, `Movies::files_of`): each video as it was
  added, with its subtitles.
  - By ids that outlive a rename: a film (`f/<title>`), a season
    (`s/<show>/<n>`), a show's next episodes (`n/<show>`), one file
    (`v/<video>`). An episode added to a kept season comes by itself, after a
    sync too, with Movies not opened.
  - "Remove once watched" (off by default): a film watched to the end is let go
    of, and a season is its episodes not watched and the show's next ones, as
    many as were chosen.
  - What Movies downloaded by itself before is taken over (`take_over`): kept
    first, and its old parts go only once all of the video is there, or the
    person let go of it. Until then it plays from them. An earlier version
    finds what was not taken over as it left it, and downloads the rest anew.
  - A family's library is another account's records, which the shared piece
    does not keep yet: there Movies still keeps 4 MiB parts sealed under its
    own cache key, within a quarter of the free space, the oldest watched
    making room.

  | Threat | Met by | Tested |
  | --- | --- | --- |
  | A film downloaded before is lost, or does not play while it moves | its old parts go last | `a_download_of_before_is_taken_over_and_plays_all_the_while` |
  | One let go of comes back by itself | what is taken over is marked, once | `a_download_of_before_let_go_of_does_not_come_back` |
  | A library not read yet looks empty, and what is kept is thrown out | an error, on which nothing goes | `a_library_not_read_yet_lets_go_of_nothing` |
  | A film in Trash stays on the disk | it is no file of what is kept until it is back | `a_film_in_trash_is_not_kept_and_is_again_once_put_back` |
  | Watched films go though nobody chose that | only with "Remove once watched" | `a_film_watched_to_the_end_is_let_go_of_only_where_that_was_chosen` |
- Checked under systemd in a VM (`tests/movies/convert-vm`, 2026-12-10):
  two conversions at once on the box's converter service, each as its own
  user id with no other group and no capability left (it drops them all,
  so it cannot become root again), and neither reads the other's files,
  sees or signals its processes, reads its /proc, or reaches its session.
  The run found that conversions kept the unit's ambient capabilities after
  changing user; every conversion was refused by the check that it could
  not change back, so no box ever converted. Fixed in the same change.
- Picture subtitles burned in, tested on a real DVD subtitle made without
  ffmpeg (`core/movies/convert/tests/fixtures/vobsub.sh`: spumux, mencoder,
  mkvmerge): import names the track a picture one, and the burned picture
  shows it while it is on and not after. A subtitle already on screen at a
  seek is read from eight seconds before, so it shows at once.
- Converting on the device (`app/tauri/src/movies_convert.rs`, Linux): a
  file the window cannot play (MKV, an old codec) is converted by ffmpeg,
  contained as above, reading the file by ranges from a session on
  127.0.0.1 that answers only its sockets (`core/movies/convert`,
  decrypted in memory, never written out); the window appends its pieces
  and a seek outside them starts it again there.

Not yet:

- MP4 files whose index is at the end start only once that is read.
  Rewrapping in the app's own code (no ffmpeg), so a phone with no box
  rewraps too; converting on boxes
  other than the viewer's own (the library owner's and, for a family
  library, its members' boxes: they need the box to know whose it is,
  which it does not, and the metered allowance); the phone-friendly copy;
  hardware encoders on a computer (a box takes `commonty.movies.encoder`).
- OpenSubtitles search (off by default,
  needs the person's own account in Settings); the subtitle size and
  language and size are also in Movies settings.
- A family library's videos converted on boxes (the library owner's and
  members' boxes): they convert on the viewer's device.

## Setting up and checking

- The TMDB token is set once with `wrangler secret put TMDB_TOKEN --name
  commonty-users`; until then the Worker answers 404 and nothing is looked
  up. Deploys keep it.
- Converting runs on every storing box (`commonty.movies.enable`) unless its
  facts say `"movies": false`; `movies-convert-vm` is the converter
  service's VM test.
- Converting a family library's videos on boxes is not built.
- Casting verifies the receiver (Casting above). Its tests use fake
  receivers on local sockets with test keys made in the test; it has not
  been tried on a real Chromecast or AirPlay TV.
