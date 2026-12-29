# Contacts

Status: decided 2026-12-29. Built: `core/contacts` (files in and out, names in
order, likely doubles). It goes live only once the boxes can hold its store
(What it waits for, below). Calendar is its sister: calendar.md.

## What it is

The people a person knows, whether they use Commonty or not: names, email
addresses, phone numbers, postal addresses, birthdays, a note, a picture. An app
of its own, with a tile on Home.

- **Friends stay what they are** (people.md): a friend said yes, a contact did
  not. A contact may name a Commonty username, and then shows that friend's
  picture. Nothing is told to anybody because they are a contact.
- **Mail** offers contacts in To, Cc and Bcc beside whom the person wrote with,
  and a sender has "Add to contacts". A contact's name never stands in for a
  sender who was not checked: the address stays beside it.
- **No access comes from it**: no file, album or server opens because someone is
  a contact (accounts.md, Access).

## The first version

A list by name with search, a contact's page, add, change, delete with Undo,
groups, vCard files in and out, two contacts made one, and the birthdays shown
in Calendar. Full width, on a phone too.

Not in it: the phone's own contacts (its permission, device-backups.md), CardDAV,
contacts shared with a family or an organisation, and finding people by their
phone number, which is not planned at all.

## Stored

Two tables in the person's one store of Records (records.md), which every app
that stands on it shares: Contacts has no store of its own. It is sealed and
synced as records are: a box sees how many changes there are, their padded size
and when they came, and not which app made them.

**`contacts.people`**

| Field | Type | Holds |
| --- | --- | --- |
| `name`, `given`, `family`, `org`, `role` | Text | as shown, and its parts for sorting and vCard |
| `note` | Kept | free text; written on two devices apart, both stay until one is picked |
| `birthday` | Text | `1990-03-09`, or `--03-09` without a year |
| `groups` | Set | group names |
| `username` | Text | a Commonty username, if the person set one |
| `picture` | Bytes | JPEG made on the device, 160 by 160, at most 8 KB, without where it was taken |
| `uid` | Text | the vCard's own id, so the same file read twice adds nobody twice |
| `more` | Text | lines of a vCard we show nowhere, so that they go out again as they came; at most 8 KB |

**`contacts.ways`**: one record for each address or number, with `person`, `kind` (email,
phone, postal, link), `label`, `value` and `place` in the order. A record each,
so that a number added on the phone and another on the laptop both stay.

- **Size** (estimates): about 600 bytes a person, and up to 8 KB with a picture.
  5,000 people are about 3 MB without pictures.
- **Two devices**: different fields both stay; the same field, the later write;
  the note is kept twice.
- **Deleting** hides the person with their `ways`; Undo brings both back.
- **Two made one**: the `ways` move to one, the other is deleted. Undo reverses it.
- **An older app** that knows Records keeps tables it does not know and passes
  them on; one from before Records never sees them.
- **Limits**: 20,000 people, 100 `ways` each, 4 KB a value; more is refused with
  what was left out named.

## What it waits for

1. **Records**: Contacts would be the first app to stand on it. The boxes
   released so far (up to v0.48) keep no Records, and records.md says an app moves
   only when the oldest supported box can.
2. **A way in for apps**: `app/device` holds the person's one store, lends it to
   each app, syncs it behind the window and closes it at a lock. Not there yet. It
   belongs to core, and Calendar needs the same one.

### What an app needs of the way in

Asked for by Contacts and Calendar (2026-12-29); for whoever builds it to agree
or change.

1. One `Db` for each person, opened by the device in a folder of its own, never
   by an app.
2. Each app registers its tables and indexes before the store is opened.
3. `device.records(app)` lends the store for one closure, as `with_client` lends
   the client; an app writes only tables that begin with its own name.
4. An edit is on the disk when it returns. It waits for no box, no sync and no
   other app's work on the network.
5. The device syncs the store behind the window: with all its boxes, in their
   fixed order, on the signal of a change and after edits.
6. After a sync each app hears which of its tables changed, as
   `Service::synced` tells it of files today.
7. A lock closes the store and drops all that was read from it. A device removed
   from the account deletes the folder.
8. While no box of the person's can hold records, the device says so, and
   Contacts and Calendar stay hidden.
9. `Db::unsent()` and `Db::recover` are shown in one place for all apps, each
   change under its app's name. `.github/tests/test_records_apps.py` asks each
   app for the calls today, and has to accept that one place.
10. For tests: two devices and a box in `World`, with sync, lock, restart and a
    box that is away.

## Order of work

1. `core/contacts` (built): vCard 2.1, 3.0 and 4.0 read, 3.0 written, which every
   program reads; names sorted; likely doubles found. A Commonty username is
   neither written to a file nor read from one: a card from somebody else must
   not tie a person to an account.
2. The way in for apps, with whoever looks after Records.
3. The app: the tables, the page, files in and out.
4. Mail: To, Cc and Bcc, and "Add to contacts".

Mail and Contacts never call each other (layers.md): the window asks both, as it
does for the shared picker of people.

## Threats

| Threat | Met by | Test |
| --- | --- | --- |
| A vCard made to crash or fill the app | our own reader, with bounds on lines, fields, nesting and pictures; what does not come in is named | `core/contacts/tests/hostile.rs`; `what_does_not_come_in_is_named` |
| A card names a picture or link to be fetched | nothing is ever fetched; only a picture inside the file is read, and made anew before it is kept | `a_picture_that_is_only_pointed_to_stays_a_line` |
| A card's text is taken for the app's own (a name with line breaks, or that turns the writing direction) | control characters are taken out as it is read, direction characters where it is shown | `core/contacts/tests/hostile.rs`; the page's, to write |
| A contact's name makes an unchecked sender look known | the checked address decides, and stands beside the name | to write: Mail's page states |
| Two devices change one person apart | the table above | to write: two devices |
| Words left behind after a lock or a removed device | the person's store closes with the lock and goes with the device | to write: a device test |
| Contacts leave through Monty | not offered to a model, and in no index, until ai.md's switch for Contacts is built | to write: Monty's contract test |
