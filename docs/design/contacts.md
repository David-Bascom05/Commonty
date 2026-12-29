# Contacts

Status: proposed 2026-12-29, nothing built. What is stored needs a yes first
(Stored, below). Calendar is its sister: calendar.md.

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

One store of Records (records.md) in the person's own space, with two tables. It
is sealed and synced like any store of Records: a box sees how many changes
there are, their padded size and when they came.

**`people`**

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

**`ways`**: one record for each address or number, with `person`, `kind` (email,
phone, postal, link), `label`, `value` and `place` in the order. A record each,
so that a number added on the phone and another on the laptop both stay.

- **Size** (estimates): about 600 bytes a person, and up to 8 KB with a picture.
  5,000 people are about 3 MB without pictures.
- **Two devices**: different fields both stay; the same field, the later write;
  the note is kept twice.
- **Deleting** hides the person with their `ways`; Undo brings both back.
- **Two made one**: the `ways` move to one, the other is deleted. Undo reverses it.
- **An older app** knows no such store and leaves it alone.
- **Limits**: 20,000 people, 100 `ways` each, 4 KB a value; more is refused with
  what was left out named.

## What it waits for

1. **Records**: Contacts would be the first app to stand on it. The boxes
   released so far (up to v0.48) keep no Records, and records.md says an app moves
   only when the oldest supported box can.
2. **A way in for apps**: `app/device` opens a store of Records for an app, syncs
   it behind the window and closes it at a lock. Not there yet. It belongs to core,
   and Calendar needs the same one.

## Order of work

1. `core/contacts`: vCard 2.1, 3.0 and 4.0 read and written, names sorted,
   likely doubles found. No storage and no window, so it waits for nothing.
2. The way in for apps, with whoever looks after Records.
3. The app: the tables, the page, files in and out.
4. Mail: To, Cc and Bcc, and "Add to contacts".

Mail and Contacts never call each other (layers.md): the window asks both, as it
does for the shared picker of people.

## Threats

| Threat | Met by | Test to write |
| --- | --- | --- |
| A vCard made to crash or fill the app | our own reader, with bounds on lines, fields, nesting and pictures; a bad card is skipped and counted | `core/contacts/tests/hostile.rs` |
| A card names a picture or link to be fetched | nothing is ever fetched; only a picture inside the file is read, and made anew | the same |
| A card's text is taken for the app's own (a name with line breaks, or that turns the writing direction) | control and direction characters are taken out where it is shown | the same |
| A contact's name makes an unchecked sender look known | the checked address decides, and stands beside the name | Mail's page states |
| Two devices change one person apart | the table above | a test with two devices |
| Words left behind after a lock or a removed device | the store closes with the lock and goes with the device, as Mail's texts do | a device test |
| Contacts leave through Monty | not offered to a model, and in no index, until ai.md's switch for Contacts is built | Monty's contract test |
