# Photos, everyday use

Finding one's place in time, doing things with many photos, and getting photos
in and out. Photos' design is [photos.md](photos.md); this is what was chosen
and built for this part.

Chosen 2027-01-01 from a review of the real screens. What is built is said at
the end of each part; the rest is built in the order written. Nothing here
may slow opening or scrolling: `tests/window/photos-speed.mjs` measures both
with 20,000 made-up photos.

**Through the library**

- The viewer's Next and Previous go through everything the view holds. With
  fewer than three photos left on a side it reads the month beside it
  (`along.js`), and it stops at the end of the library, the album or the
  search. Another device's change leaves the photo shown where it is.
- Back to the grid, the photo last looked at is on the screen.
- Built.

**Taken back**

- Move to Trash and Hide in the viewer go on to the next photo and say so with
  Undo. So do Restore and Unhide. Undo is another change through the store's
  same calls; how deletion works is not touched.
- Keys: Delete, `f` for favourite, `e` for edit. A key held down is one press.
- A favourite is a heart: an outline, filled when on, white on its tile.
- Built.
- Undo is a request of its own. A change answers with a word, and that word,
  within a minute and once, takes back that change of those photos
  (`photos_undo.rs`). Unhiding asked for plainly needs Hidden open, as before.
- Threats, each with a test: Undo of Hide as a way round Hidden's check (only
  the word does it, for what was just hidden; a wrong one, a second use, a
  minute gone and a lock all end it).

**Many photos**

- On a computer a ring at a tile's corner shows under the mouse, and clicking
  it starts selecting; one beside a day takes the day. Shift takes a run, a
  drag paints, Ctrl and A takes all. On a phone a held finger or Select.
- What can be done stands in the head, on a phone at the foot: Add to album,
  Share, Favourite, Download, Hide, Move to Trash; in Trash Restore, in Hidden
  Unhide; in search as in the timeline. Each says what it did with one Undo,
  for just the photos it changed.
- One request does it (`photos_many.rs`), at most 1,000 photos each, through
  the store's calls for one. What was done before a failure is said and can be
  taken back.
- A program moves to Trash as before and marks favourites; hiding is asked
  for; it restores only what it put in Trash itself in the same sitting.
- Threats, each with a test: a hidden photo named among others while Hidden is
  locked (refused whole, and nothing changed); a list made long to hold the
  library (1,000); a program restoring or hiding what it may not see.
- What another part of Photos can do with selected photos it adds itself, from
  its own file, with `addAct` in `acts.js`: a title, an icon, the views it is
  for, the fewest and the most photos, and what it does. It is under More; one
  that asks for it has a button of its own on a computer.
- Built.
- Deleting chosen photos for good is not here: the store deletes what has
  expired or all of Trash, and that is not changed for this.

**One photo, and what other parts add to it**

- `one.js`: `addFact` for a row of the details, in its place by number, with a
  button after it if it can be changed; `addViewAct` for a thing to do with the
  photo shown. What is for many and for one alike is said once, with `addAct`
  and `one: true`. None of them stand where a photo is only looked at.
- `onShown` tells which photo is shown, and `drawAgain(id)` has it read and
  drawn again. Words being written in its caption are kept first.
- Built.

**Looking at one photo** (photos.md has the whole of it)

- The photo has the whole window. Over it: Back, its day and time and the town;
  Share, heart, Edit, Details, Trash, More. Add to album, Download, Keep on this device, Hide and
  what other parts add are under More; on a computer some of those have a
  button of their own.
- On a phone the ground is black. Above: Back, the date with its time, heart,
  More. Along the foot, icon and word: Share, Edit, Add to album, Trash. A tap
  hides both rows. A tap on the date, or a finger going up, raises the details
  as a sheet over the lower six tenths: date, caption, place with a small map,
  camera, file. The photo stays above it, moved up as far as the sheet needs.
- All of it goes after two seconds without movement, + and - too, zoomed or
  not. It stays while the mouse or the keyboard is on a button, or a menu is
  open. A move, a key, or a tap brings it back; that tap presses nothing.
- Not seen, the buttons are still there for a screen reader.
- Fingers have no arrows and no + and -.
- A screen says `whole: true` to have the window without the header (app.js).
- A finger sideways draws the photo with it, the one beside it next to it; a
  third of the way, or a throw, goes on, less goes back, and the last one is
  held (`follow.js`). Down makes it smaller and closes; up brings the details,
  and down from there the photo first. Two taps zoom to that place and back.
  While zoomed a finger moves the photo. Over a video too, but not over its
  controls at the foot.
- Each has a key and a button: arrows, Escape and Back, `i` and Details; + - 0.
  The buttons for zooming are a computer's: a phone has two taps and two
  fingers.
- It opens out of its tile and closes back into it, 150 ms, sharp from the
  first frame (`grow.js`). Where its tile is not in sight it fades.
- Less movement, when the system asks for it: the same is done and nothing
  slides, grows or follows.
- The ones beside it are decoded ahead on both sides, five in the way last
  gone, within a limit in bytes that depends on the device's memory.
- A strip of small photos lies along the foot with the bars, the one shown in
  the middle. Dragged, thrown or turned with the wheel it runs along them: on
  the way each is shown by its picture alone, one read at a time and the newest
  next, and its details, its video and what is ahead come where it stops. The
  strip's pictures are the grid's own small ones. It is drawn after the photo
  has been, never before. To a screen reader and the keyboard it is not there:
  the arrows do the same (`strip.js`).
- Not yet: shared albums in this viewer.

**Where one is in time**

- Days have headings, "Mon, Nov 24", with the town most of the day's photos
  are from. Days with few photos stand beside each other in a row, each under
  its own heading, so a quiet month does not become a column.
- The month at the top of the grid stands in the head.
- At the right edge the years, as a scroll bar: dragged, it says the month
  beside the hand; a click goes there. On a phone it shows while scrolling.
- A photo whose day is not known stands under no day: after the days of its
  month, or under its season, year or decade, which have a heading alone.
- Days are counted by the device with the months (`photos_days.rs`), so the grid is
  laid out whole before any month is read. Their towns are asked for once the
  first screen has drawn.
- A day's photos stand together by the day where each was taken, whatever the
  clock's offset, on every device alike.
- Built.

**Dates in words**

- "yesterday", "last summer", "May 2019", "last Friday", "this month", a
  season with or without its year: one pure function from words to days
  (`when.rs`), which Photos' search asks. The one search (search.md) can ask it
  too.
- "last" is the latest that has ended, "this" the one now or the latest begun.
  Seasons are by whole months, the northern ones unless most of the photos with
  a place were taken south of the equator. A word that is also a name still
  finds the name.
- A date that is not sure is found only when all the time it may mean lies in
  the days asked for (`dates::span`): "1974" finds "about 1974", "winter 1974"
  does not. It is found by its own words too. "1990s" is ten years.
- A winter is the year's it begins in. Weeks begin on Monday.
- A program's search asks the same function, with the day in UTC.
- Threat, with a test: a program finding out, by searching, the name of an album
  it was not given.
- Built.

**In and out**

- An empty library is three buttons: on a phone Back up this phone, Import
  from Google Photos, Add photos; on a computer Add photos, Import from Google
  Photos, Back up a folder.
- A phone is a narrow screen used by a finger, upright or on its side, said in one place
  (`kit/handheld.js`, and the same words in the style sheets). Its layouts are
  for it alone: a computer's window has the computer's pages at any width.
- On a phone the list of sections opens over the whole screen, from the button
  left of the app's name (the kit's header). No bar of sections under the
  header and none at the foot: the photos go down to the window's end. Monty is
  the last line of that list, not on the photos.
- Backup says first how much is backed up, and the timeline says it while it
  runs. How long Trash keeps photos is set in Trash.
- Share, first in the viewer and in the selecting head: a family's or a
  friend's shared album, new or there already. Links and Android's own sheet
  add their rows to the same list, with `addWay` in `share.js`. An album made
  for it takes the name typed. Undo takes out what was not there before.
- Trash says on each photo how many days it has left: `left`, from the store's
  own time for it.
- Built.

## What a program may ask

```
photos.favourite   ids, on       marks favourites
photos.hide        ids           asks each time, by how many
photos.restore     ids           only what it moved to Trash itself since the unlock
```

## By the keyboard, and as a screen reader has it

- The grid is one Tab stop. The arrows, Home, End and the Page keys go from
  photo to photo through the whole view, drawn yet or not; up and down keep to
  their column. Enter opens, Space takes, `d` takes its day. Back from a photo the keys go on from
  the one last looked at (`keys.js`).
- The ring is drawn inside the tile, 3 px navy with a white line, so it is seen
  on any photo and no edge cuts it.
- A tile is called by all that is known in a line: "Video, 42 seconds, Nov 24,
  2025, 4:12 PM, New York, favourite". Months and days are headings. The rows
  stand in the page in the order they are seen.
- A right click, or the menu key, has what the bars offer, in words: for the
  tile, for all that are taken when it is one of them, and on the open photo.
  A held finger selects and has no menu (`rightclick.js`).
- Not yet: a day taken by the keyboard alone, and the caption in a tile's name.

## Videos, and what goes wrong

- One bar for every video, turned or not: play, the way through it, the time,
  the sound, the whole screen. What was played is white. It comes and goes with
  the other bars. Space plays and stops, `m` is the sound, an arrow on the line
  goes five seconds. The sound taken away stays away for the next one, until
  the app is closed (`shared/photo/film.js`).
- What could not be read says so where it belongs, in a few words, with Try
  again and the kit's Copy details: a month in its place in the grid, the
  library in the head, a photo where it would stand (`trouble.js`). The grid
  keeps what it has meanwhile.
- The map no longer counts its missing parts: nobody can do anything about them.

## The details under a photo

- Three columns over the whole width: what it is (the caption, when it was
  taken, the albums it is in, and what other parts add), where it is from, and
  how it was made. On a phone one column. A row says by its number which
  column it stands in (`one.js`).
- The camera and how it was set are one line: "NIKON Z 50, 35 mm, f/6.3,
  1/125, ISO 400". The camera stands there at once; the rest is read from the
  original and comes when it is there. The lens has a line of its own.
- A place is said by its name, with a small map under it. In numbers it is said
  only where no town is near. The map is the app's own, drawn once the details
  are looked at, one for all photos looked at, and given back when the viewer
  is left (`smallmap.js`). A press opens the map there.
- Nothing empty stands between a photo and its details: the photo stays where
  it is until they have come up to its foot, and goes up with them from there.

## The map

- Each photo and each group is a small picture, a group by its newest, with how
  many it has. The circles the map draws itself stand under them, so there is
  something at once, and more than 200 at a time stay circles (`mappins.js`).
- A press on a group shows its photos in a strip under the map, newest first.
  One opened from there goes on through that group alone, and back from it is
  the map with the strip as it was. To look closer: the wheel, two fingers, or
  plus.
- While nobody has moved the map, a window that changes its shape shows all the
  photos again. Once moved it stays, and a group whose photos are under it
  stays in sight.

## Sharing an album

- With whom, and what becomes of it, stand in one box before anything happens:
  the album moves there, and what of its description, cover and order it has
  stays behind. One button, Share (`sharebox.js`).

## Two sizes of tile

- About 180 and about 110 pixels. First the large on a computer and the small
  on a phone. Ctrl and the wheel, a pinch, and the keys + and - go from one to
  the other; the photo under the hand stays at its height (`sizes.js`).
- Kept on this device alone: it is about this screen. The page shows nothing
  of it.
- One change for each turn of the wheel and each pinch. The window itself is
  not zoomed by a pinch on the grid.
- The sidebar is 200 pixels wide.
- Import is still in the sidebar: a tour of Monty's points there.

## Pictures that do not come

- Where a row's photos are known and none of their pictures come, the month
  says "These photos could not be read" once, with Try again. One picture that
  does not come leaves its tile with a sign for a photo or a video.

## The next photo in a library of 100,000

Measured with made-up photos in Chromium (`tests/window/photos-next.mjs`): 60
presses of the arrow in the middle of the library, looked at (400 ms between
them) and pressed fast (120 ms).

- The next photo's picture was in the page in the very next frame at every
  press, at 1600 x 900 and at 390 x 844, as with 2,000 photos.
- The page's own work for a press: 1 ms in the middle, 1.4 ms at the 95th of a
  hundred, 3.6 ms at most.
- Not measured: a middling laptop, a phone, the app's own windows.
