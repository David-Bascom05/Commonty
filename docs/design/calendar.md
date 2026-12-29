# Calendar

Status: decided 2026-12-29, nothing built yet. It goes live with Contacts, once
the boxes can hold its store: contacts.md, What it waits for.

## What it is

A person's own appointments, in one or more calendars, with reminders, on every
device. An app of its own, with a tile on Home.

Pages and Projects show rows and issues by their date. Those stay where they
are; Calendar does not copy them. An event Monty adds is a row of a Pages
database today (monty.md); that moves here once this app exists.

## The first version

Month, week, day and a list of what comes; add by pressing or dragging over a
time; move and stretch by dragging; whole days and several days; repeating
events, changed for one, for this and the following, or for all; reminders;
colours; search; iCalendar files in and out; birthdays from Contacts; an
invitation that came by mail put into the calendar. Every action has Undo.

Later: answering an invitation, a calendar shared with a family or an
organisation, inviting others. Not planned: following a calendar at a web
address, since it has to be asked for again and again and tells its host when a
device is on, and CalDAV, since it needs a server that can read the events.

## Stored

Two tables in the person's one store of Records (records.md), which every app
that stands on it shares: Calendar has no store of its own. A box sees how many
changes there are, their padded size and when they came, never a date or a
title.

**`calendar.calendars`**: `name`, `colour` (from a fixed set) and `place` in the order.

**`calendar.events`**

| Field | Type | Holds |
| --- | --- | --- |
| `calendar` | Text | which one |
| `title`, `where` | Text | |
| `notes` | Kept | written on two devices apart, both stay until one is picked |
| `when` | Text | start, end, time zone and repeat rule **together** |
| `skipped` | Set | the days of a repeating event that were taken out |
| `of`, `on` | Text | for one changed day of a repeating event: which event, and which day it stands for |
| `remind` | Set | minutes before |
| `uid`, `seq`, `from` | Text | of an invitation: its id, its version, and who sent it |
| `more` | Text | lines of a file we show nowhere, so that they go out again; at most 8 KB |

- **`when` is one field on purpose.** With start and end apart, one device moving
  an event and another making it longer could leave one that ends before it
  begins. Whole, the later change stands as somebody made it.
- **A time is kept as the clock on the wall and its zone** ("9:00,
  Europe/Berlin"), never as a moment: when a country changes its rules, nine
  stays nine. Whole days have no zone.
- **"This and the following"** ends the old event the day before and begins a new one.
- **Size** (estimate): about 400 bytes an event; 20,000 events are about 8 MB.
- **An older app**: as for Contacts (contacts.md, Stored).
- **On this device only, not synced**: which calendars are ticked, and the
  moments of the next reminders.

## Time zones

The window knows the zones through its engine. Reminders cannot rely on it: they
are worked out without a window. That takes the zones' rules, which no one should
write by hand. `jiff` (MIT or Unlicense) is already built into the app, through
Git's `gix`. It reads the zones the system keeps, and carries a copy of its own
for Windows, which keeps none in that form. `core/calendar` names it directly
(decided 2026-12-29), at the version the app has. The repeat rules are our own
code on it.

## Reminders

- **On a computer**: from the app while it runs, locked or not.
- **On Android**: an alarm of the system at the moment, so the app need not run.
  The alarm carries the moment and a random number, nothing of the event.
- **While locked** the notice says "You have an event at 3:00 PM", with no
  title: the title is sealed. Unlocked, it shows the title if the person lets
  notices show words (the switch Mail has).
- **Known gap**: an event added on one device while the phone's app stays shut
  reminds on the phone only after the phone has synced.

## Invitations by mail

Mail shows a card on a message that brings one: what, when, where, who sent it,
and "Add to calendar". Nothing goes into the calendar unasked, and nothing goes
back to the sender. A later version of the same invitation offers "Update", only
from the same checked sender; a cancellation offers "Remove". Mail and Calendar
never call each other (layers.md): the window hands it over.

## Order of work

1. `core/calendar`: iCalendar read and written, repeat rules, reminders worked
   out. No storage and no window.
2. The app on the way in that Contacts brings (contacts.md, What it waits for).
3. Reminders on computers, then on Android.
4. Mail's card.

## Threats

| Threat | Met by | Test to write |
| --- | --- | --- |
| A file or invitation made to crash or fill the app | our own reader with bounds; a bad event is skipped and counted | `core/calendar/tests/hostile.rs` |
| A repeat rule without end, or a million times a day | worked out only for the days looked at, at most 1,000 a view; repeating more often than daily is not taken | the same |
| An invitation puts itself in, or moves an event of the person's | only a press adds; an update needs the same `uid`, a higher `seq` and the same checked sender | Mail's page states |
| It names something to open or fetch (an attachment, a sound, a program) | not read; a link is shown as text and opened only by a press | hostile test |
| A reminder shows a title on a locked device | the alarm holds no title | a device test |
| A wrong hour where clocks change | wall clock and zone kept; an hour that does not exist goes to the next that does, one that comes twice is the first | tests over both changes, in several zones |
| Two devices change an event apart | `when` is whole; notes kept twice | a test with two devices |
| Events leave through Monty | in no index until ai.md's switch for Calendar is built | Monty's contract test |
