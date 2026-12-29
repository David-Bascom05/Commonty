# Projects

Status: designed 2026-12-20 from David's decisions of that day, and his
answers to its questions the same day. Being built (Build plan). It stands
on the Pages design (pages.md, branch `pages-design`, not merged yet): the
same merge engine, the same update objects, snapshots and `live` frames,
and the same permission boundaries. Where Pages changes, this page follows
it. David approved Loro as the engine, shared with Pages, on 2026-12-20,
after the first pieces here were built behind an engine-neutral store; they
move onto Pages' crates as those land (Build plan).

Projects is planning and tracking work for any team: a software team's
issues and cycles, a family's house move, a club's event, a small firm's
client jobs. Linear's speed and shape by default; OpenProject's heavier
planning (Gantt, time, costs, workload) switched on per project.

It sits on storage (storage.md) for bytes and keys, shared content
(shared-content.md) and accounts (accounts.md, Access and Organisations)
for who may do what, the live change feed (feed.md) for changes and
wakes, Pages (pages.md) for the engine and boundaries, Git (git.md) for
links to branches and pull requests, and the app (app.md) for the screens.

## Decided (David, 2026-12-20)

- A separate app, for any team, software or not, with good integration
  with Git, Pages, Files and Photos. Not Mail.
- A Linear-fast core by default: issues with assignee, status, priority,
  labels, estimates and sub-issues; boards and lists; cycles; projects with
  target dates; a roadmap; a triage inbox; keyboard-first and instant.
- Per-project extras from OpenProject, each switched on or off: a Gantt
  chart with dependencies that reschedule, time tracking, costs and
  budgets, a workload view.
- People: teams drawn from family and organisation spaces, plus guests
  added to single projects with limited rights. Roles are configurable by
  admins.
- Git: link issues to branches and pull requests; a merged pull request
  closes its issue; mention issues in commits.
- Pages: link spec pages to issues and projects; Pages databases can show
  Projects issues.
- Files and Photos as attachments.
- Import from Linear, GitHub and GitLab issues, Jira, Trello, Asana and CSV.

His answers to the design's questions, the same day:

- Git's own issues stay. Projects and Git live side by side, joined by
  links people set up where they want them: a pull request or branch to an
  issue, a project to a repository, an issue to a repository, a Projects
  issue to a Git issue. A merged pull request closes the issues linked to
  close by it, and commits mention issues (Integrations, Git).
- Guests may create issues in the project they were added to. They land in
  triage, and their storage counts against the project owner's
  (accounts.md, Access, changed to say so).
- Issue numbers given offline from blocks each device reserves: unique but
  not necessarily in creation order is fine (Numbers).
- Hours are visible to the whole project; rates, costs and budgets need a
  separate Money grant (Time, costs and budgets).
- The word is "Issue", everywhere: screens, keys, commands and docs.
- Phones are woken only for what targets their person (assigned,
  mentioned), by tag; and each person chooses what notifies them and turns
  notifications off per project, per issue and per kind (Notifications).
- Dependencies reschedule by themselves only within one boundary in the
  first version; across boundaries a device shows "Blocked, now late" for a
  person to accept (Scheduling).

## Goals

- No box, relay or Worker reads an issue, a title, a label, a comment, an
  estimate, an hour logged, a rate or who is assigned. Every merge, every
  rescheduling and every report runs on members' devices.
- Instant (app.md; David's rule for every front end): opening the app,
  switching a view, opening an issue and changing a field draw from what the
  device holds, within one frame on a laptop. Nothing waits on the network.
- Keyboard-first: every action has a key, and the command menu reaches all
  of them.
- The same keys act wherever issues are: a list, a board, a calendar, the Gantt
  chart, the inbox and an issue's own page. Caps Lock changes none of them. Esc
  goes one step back: the menu, the popup, the picked issues, the page. Ctrl+K
  opens Find also over a menu and from a text, and closes it again; it never
  takes away a popup being filled in.
- A change on one device shows on a teammate's board within a second on one
  network and two across homes (feed.md, What it must show).
- Works offline for weeks, creating issues included, and merges without
  losing an edit or making conflicted copies.
- A team with 20,000 open issues and 100,000 closed ones scrolls, filters
  and groups without a stutter on a mid-range Android phone.
- Plain enough for a family: estimates, cycles and the extras are off until
  a team wants them.

## Prior art

Looked at on 2026-12-20 (licence, language and last push from each
project's repository).

```
               licence      stack            state            what to copy
Linear         proprietary  TS, own sync     the bar          local copy of everything, instant UI,
                            engine                            keyboard model, triage, cycles with
                                                              rollover, magic words for Git,
                                                              branch names, project updates
OpenProject    GPL-3.0      Ruby on Rails    active, daily    scheduling rules: automatic vs manual
                                                              mode, follows/precedes with lag in
                                                              working days, parents span children,
                                                              non-working days; time and cost
                                                              modules, hourly rates with valid-from
                                                              dates, budgets; team planner
Plane          AGPL-3.0     Django, Next.js  active, 64 k     intake (triage from outsiders),
                                                              modules beside cycles, its importers'
                                                              field mappings
Huly           EPL-2.0      TypeScript       active           tracker and documents in one place,
                                                              links between them
Focalboard     mixed        Go, TS           unmaintained     nothing beyond Notion-style boards
Taiga          MPL-2.0      Python, Angular  active, small    sprint burndown, points per role
Leantime       AGPL-3.0     PHP              active           plain words for non-project people
Vikunja        AGPL-3.0     Go               active           the same project as list, table,
                                                              board or Gantt; light personal use
Kanboard       MIT          PHP              maintenance      WIP limits, swimlanes
Jira           proprietary  Java             the incumbent    project roles mapped to permissions;
                                                              a filter language (JQL); what NOT
                                                              to copy: workflow schemes
```

- Linear is the model for the core. Its client keeps the whole workspace in
  the browser's local database and draws from it, which is why it is fast;
  but its changes are transactions a central server orders, last writer
  wins per field. We have no ordering server and boxes cannot read, so the
  order comes from a CRDT on the devices instead (Data model). Its keyboard
  shortcuts, triage, cycles that carry unfinished issues over, sub-issues,
  "copy git branch name" and the closing words (`fixes`, `closes`,
  `resolves`) and non-closing words (`part of`, `refs`) are copied as they
  are, so people moving from Linear keep their habits.
- OpenProject is the model for the extras. Its rules are copied: a work
  package is scheduled automatically from the ones it follows (finish to
  start, a lag in working days) or manually by its own dates; a parent spans
  its children; durations count working days only.
- Jira's configurable project roles are the shape for roles (named sets of
  permissions an admin edits), narrowed to what our access ladder allows
  (People, roles and guests). Its workflow schemes, screens and field
  configuration schemes are what makes Jira slow to set up; not copied.
- Kanboard's WIP limits per column and Vikunja's "one project, many views"
  are copied. Taiga's burndown is the one Reports draws.
- Reusable code: none. Every open one is a web server with a trusted
  database that reads everything, the opposite of our rule, and in Ruby,
  Python, PHP, Go or TypeScript server code. The permissive ones (Kanboard,
  Taiga) are the furthest from our shape. Their import code is useful as a
  reference for what fields the other trackers export, read, not copied.
- Huly and Plane edit their documents with Yjs on a server that holds the
  plain text; Linear does similar for issue descriptions. That confirms the
  editing model (a text CRDT per description), not the trust model.

## What Linear gives a small group, and what is here

Projects' screens and actions gone through on 2026-12-26, beside what Linear is
known to offer (its public documentation read through a search's summaries,
not its app). "Missing" is in the order people meet it, and is the order it is
built in; a line goes when it is.

```
                    here                                  missing
List and board      grouped, lanes, order, shown symbols, -
                    parts (All, Active, Backlog), drag,
                    groups that fold
An issue            title, text, symbols, comments with   -
                    answers and reactions, activity,
                    its key copied, a copy made; what
                    is begun and not sent stays; moved
                    to another team; a reminder; a
                    thread resolved
Sub-issues          under their parent, progress, typed   -
                    one after another, pasted one a line,
                    an issue made one
Quick filters       by symbols, typed, find in the list   -
Saved views         own or the team's, favourites,        -
                    renamed, saved or put back when
                    shown otherwise
Cycles              made by themselves, carried over,     -
                    dates, how each goes and who has
                    what of it
Triage              accept, decline, duplicate, snooze,   -
                    each by its digit key too
Labels, statuses    named, limits, a label's colour,      -
                    a team's own statuses
Relations           blocks, blocked by, related,          -
                    duplicates, follows, sub-issue of
Templates           issues, recurring issues, projects    -
Projects            page as a document, symbols, "/",     -
                    links, milestones, members, health,
                    listed by how far they are
Project updates     health and text, notified, changed,   -
                    deleted, answered, reactions
Keyboard            every action, Find, an issue looked   -
                    at from the list with Space
```

Linear is the specification: where Projects differs it is Projects that is
wrong, unless encryption forces it. What comes next, in this order:

1. Teams with other people: made in a space, built (Teams with other people,
   below); a team moved into one, and guests on one project, next.
2. Notifications of the device's own on phone and desktop: built
   (Notifications, below) while Commonty is unlocked; a phone that is locked
   or closed waits for the preview notes there.
3. An issue linked to pages, files, photos and Git: built (Integrations).
4. On a phone, the list and an issue as screens of their own: built. The
   side column is a page too, behind the first button of every list; the
   header's arrow and the phone's own back go one page back.

Open, not planned: chores that take turns, and a plain list for a household.

## How it fits together

```
 member's device                                          boxes
 +------------------------------------------------+
 | window: lists, boards, Gantt, issue view       |
 |   | `projects` commands, `projects-changed`    |
 | core/projects  (Rust)                          |
 |   fields, views, scheduling, reports, search,  |
 |   notifications, Git links, importers          |
 |   | documents                                  |
 | Pages' engine and storage layout (Loro),       |   sealed update objects,
 | boundaries, live frames      ----------------->|   snapshots, live frames
 +------------------------------------------------+   users Worker: access
                                                      records, issue numbers
```

- A new crate `core/projects`, with the screens in `app/web`. It holds no
  engine code: documents, update objects, snapshots, compaction, `live`
  frames and permission boundaries are Pages' (pages.md, How Pages uses the
  engine; Storage and sync; Permissions and keys), used as they are. If both
  designs land, the shared part is best moved out of `core/pages` into one
  crate both use; that is the Pages build's call.
- Everything runs in Rust in the app, never in the window: the window has
  no keys and no WebAssembly (app.md). The window sends small commands
  ("set status of ENG-42 to Done", "move ENG-42 above ENG-40") and gets back
  what changed, as Pages' editor does.
- Projects never runs on a box. There is no Projects service: no
  automation server, no webhooks, no email. What a server would do on a
  timer is either computed when read or done by the first device that
  notices, written so two devices doing it at once write the same thing
  (Rules on a timer).

## Words

- A team: the people who share a workflow, its statuses, labels, cycles and
  issue prefix (`ENG`, `HOME`). A team belongs to one space: a person's own,
  a family's or an organisation's (app.md, Spaces).
- An issue: one piece of work. "Issue" is the word everywhere (David): the
  screens, the keys, the command menu and these pages. No team setting
  renames it.
- A project: a set of issues with a goal, a lead, a start and a target date,
  milestones and status updates. A project belongs to one team (Linear also
  lets one span teams; later).
- A cycle: a team's time box (one or two weeks, set by the team).
- A view: a saved filter, grouping and layout, personal or the team's.

## Data model

Every piece is a document of Pages' engine (Loro): a map for each record,
registers inside it, a movable tree for sub-issues, fractional keys for
manual order. Concurrent edits to different fields of one issue both stay;
two edits of one field keep the later by the engine's order (Lamport time,
then peer), the same on every device.

Documents, per permission boundary (People, roles and guests):

```
team settings     one per team      name, prefix, statuses and their order and kind,
                                    labels, estimate scale, cycle settings, custom fields,
                                    working days and holidays, people's capacity, roles,
                                    templates, linked repositories, which extras are on
issues            one per boundary  a map from issue id to its fields; the sub-issue tree;
                                    relations; projects, milestones and cycles; views
                                    shared with the team; time entries
description       one per issue     rich text (Pages' blocks), made when first written
thread            one per issue     comments (Pages' comment threads) and the activity log
archive           one per quarter   closed issues moved out of `issues` (Rules on a timer)
money             one per team      hourly rates, cost entries, budgets; its own boundary
```

An issue's fields:

```
id            made on the device from the creator's account and 16 random bytes
              (keyed BLAKE3), so no other account's create can claim it; a
              recurring issue's from its template and day; the first create
              stands and a later one never changes the creator
number        ENG-123 (Numbers)
title         short text register
status        a status id of the team; each status has a kind: triage, backlog,
              unstarted, started, completed, cancelled (Linear's kinds)
assignee      one account or none
priority      none, urgent, high, medium, low
labels        a map from label id to true; adding and removing merge per label
estimate      a value of the team's scale (points, t-shirt or hours), or none
parent        the sub-issue tree (a Loro movable tree: two devices moving issues
              under each other leave no cycle and lose nothing)
project       project id, milestone id, or none
cycle         cycle id or none
due           a date, or none
schedule      the Gantt fields, used only where the extra is on (Scheduling)
order         a fractional key: one manual order for the team, which boards and
              lists use within each group
subscribers   none: who follows an issue is each person's own (Notifications)
custom        a map from custom field id to its value
created       by whom and when; closed, when it reached a completed or cancelled kind
links         Git links, page links, attachments (Integrations)
```

- Relations: `blocks` (and its other side, blocked by), `relates`,
  `duplicates`, and `follows` for scheduling with a lag in working days.
  Each is one record keyed by its own id, so two people adding relations
  never clash; removing one is a tombstone.
- Projects: name, icon, lead, members (for its views; access is the
  boundary's), status (planned, started, paused, completed, cancelled),
  start and target dates, milestones (name and date), which extras are on,
  and status updates (a short post with health: on track, at risk, off
  track), kept in the project's thread.
- Cycles: number, start, end. A team sets the length and the start day; the
  device makes the next three cycles' records when it sees fewer, with ids
  made from the team and the cycle's start date, so two devices making them
  make the same records.
- Custom fields reuse Pages' property types (text, number, select,
  multi-select, date, person, checkbox, URL); formulas and rollups are later.
- Time entries: person, issue, date, hours, a note. Visible to everyone who
  reads the boundary (Time, costs and budgets, for money).
- The activity log: each change a device makes also appends to the issue's
  thread who changed what from what to what and when. It is what the issue
  view shows, what Reports read, and what survives the engine trimming its
  own history to 30 days (pages.md, Storage and sync).
- Why one `issues` document for a whole boundary and not one per issue:
  every list, board and filter needs every issue's fields, and one document
  opens in one read; Linear's own client loads a team the same way. A
  description is apart because it is large and edited character by
  character; a thread is apart because comment access writes it without
  writing the issue (pages.md, Documents). The Pages design measured one
  document holding a database of 50,000 rows; closed issues move to the
  archive, so the `issues` document holds what is open plus the last
  quarter's closed.

## Numbers

- Linear-style numbers (ENG-123) are what people say and type in commits,
  so they must be short, unique in a team and given offline.
- A team's counter is in the users Worker, as Git's is (git.md, Where the
  records are kept): it knows a team by an opaque id and sees nothing else.
  A device asks for a block of numbers (10 at a time) while online and keeps
  one block ahead; creating an issue takes the next number of its block at
  once, online or not.
- Each block is signed by the Worker (team id, first, last, the device's
  key). Every device takes a number only when the device that wrote it
  holds a block naming it. Numbers are unique but not in creation order across devices: ENG-130 can be older than
  ENG-124. Linear's are in order; ours cannot be without asking online, and
  David accepted that (2026-12-20).
- A device that runs out offline creates issues with no number yet
  (`ENG-?`), numbered from its next block when it comes back online; the
  issue's id, not its number, is what everything links to.
- Until that counter, a device gives itself the block after every one it
  knows of, so two that make issues before either hears of the other give one
  number twice. Both issues stay, and one of them gets a new number:
  - The one that keeps it is the same on every device: the first its device
    said had reached the account's storage, else the one numbered first. A
    device says so once its changes are sent and what others wrote is read
    (`sent:` and the device in the team's fields, up to which of its
    changes), so one that comes back after days takes no number from an issue
    others have seen under it.
  - The device that made the other gives it its next number when it hears of
    the first. If it has not within ten minutes, another device of the same
    person does. The rest of the block is left to the device that kept its.
  - An issue keeps every number it had: search, a filter and Git's words find
    it by them, after the one that is called so now. In Git a branch or pull
    request already linked stays with its issue, and a branch named with an
    issue's title goes to that one.
  - Until then the issue says "Gets a new number"; after, its page says what
    it was, and the activity when. Links in the app hold the issue's id and
    never notice.
- Moving an issue to another team (Ctrl Shift M) writes it again there, with a
  number of that team; the old number and links lead to it.
  - It takes the right to write in both teams, and no guest does it.
  - The new one is stored first, then the old one is marked: field `moved`,
    `{team, issue}`. Cut off between the two, the old one is whole, and a
    second try goes on with the one that was begun. An app that does not know
    the mark shows the old one as cancelled.
  - The new one's `created` has `from`: the team, issue and key it was, who
    wrote it and when. `from.words` is the team it was in when somebody else
    wrote its text.
  - What a team has of its own is matched: a status by name, then by kind,
    labels by name, an estimate on the scale, an assignee who is in the team.
    Its project, milestone, cycle, parent, sub-issues, relations, own fields,
    hours and reactions stay behind.
  - A comment counts only from the account that signed it, so others' cannot
    go along as theirs. They are copies by whoever moved it: `copied`,
    `{by, name, team}`, and the text itself begins with who wrote it. The page
    shows them under the writer, "copied by" the mover, and nobody edits them.
  - Pictures in others' words go to the new team only when the team they were
    written in already shows them.
  - What a person follows, has starred or began to write on it goes after it,
    and so does what they still said where it was.

## Screens

- The sidebar: Inbox, My issues, then the space's teams, each with Triage,
  Issues, Active cycle, Projects and its views; Roadmap at the top of the
  space. Guests see Shared with me: the projects they were added to.
- Views: list (grouped, sorted, with sub-issues folded under their parent),
  board (columns by status, assignee, priority, label, project, cycle or a
  select field; swimlanes by another; WIP limits per column, shown when
  crossed, never enforced), calendar (by due date), and with the extras on,
  Gantt and workload. Each view keeps its filter, grouping, ordering and
  shown fields; a view is personal until shared with the team.
- The issue view: title, description, sub-issues, relations, links, the
  thread (comments and activity together), and its properties in a narrow
  column on the right, as Linear has them (David, 2026-12-20). `J` and `K` or
  two arrows go on to the next and previous issue of the list it was opened
  from; those two are read ahead, so they are there at once.
- A property is a symbol: an icon, an avatar or a coloured dot, with a word
  only where the symbol does not say it all (a project's name, a day). It has
  its name and value as tooltip and accessible name, and opens its own list
  beside itself, typed into to narrow it or picked from by digit (0 for none).
  One table (`symbols.js`) makes them for a row, a card, New issue and the
  issue's page. In a row and on a card, what is not set is left out, but for
  priority, status and assignee; what the group or the page says already is
  not said again.
- Picked issues have the panel an opened issue has: each property once, with
  the value they agree on, or the different ones' marks and "Mixed"; a label
  only some have is dashed. A change there goes to all of them, and one Undo
  takes it back. Picked ones that a filter or a folded group hides stay picked,
  and it says how many are out of view. Of issues of several teams, only what teams have in common is
  there. It covers no issue: at 860 px of width and less it stands under the
  list, and on a phone over the page's end, with the issue the keyboard is at
  scrolled clear of it. There the list's end goes up by the sheet's height, so
  every issue can be scrolled above it; one pressed to pick it stays where it is.
- New issue is a title, a text and one row of these symbols. What was typed
  and not made is kept until it is made, discarded or the app is locked, one
  for new issues and one under each parent.
- An issue made is opened from its notice, where the list may not show it. An
  empty list offers its first issue; one a filter emptied, to clear the filter.
- Space shows the issue at hand over the list, with its symbols and its text;
  the arrows go to the ones beside it, Space or Esc closes it.
- A team's issues are shown all, those planned or under way (Active) or those
  in the backlog, a press apart in the list's bar; a part never shown before is
  shown as the one it was pressed on. The layouts are symbols beside it.
- A right click on an issue, and the last symbol of its page, hold what else can
  be done to it: a copy of it opens New issue filled in as it is, its text too,
  with a closed one's status left to choose.
- Settings: whoever manages a team changes a label's name and colour, and adds,
  renames, moves and removes its statuses. A status counts as what it was made
  as; the last of a kind stays; the issues of one removed are shown under the
  first of its kind, and are back under it when that is undone.
- In triage `1` to `4` accept, decline, mark a duplicate and snooze.
- A cycle's page has a line on how it goes: the cycles beside it, its days, what
  is done, under way and carried over, and each person's part, a press from
  only theirs.
- A saved view shown otherwise than it is saved says so in its bar, with a
  symbol to save it so and one to put it back; its last symbol renames, shares
  or deletes it.
- Sub-issues are typed under their parent: Enter makes one and begins the next,
  pasted lines make one each, and a symbol beside it opens New issue for one
  that needs more than a title.
- A list's group folds to its head by a press on it, or `T` at one of its
  issues, and is as it was left until the app is locked.
- Projects: the list of a team's projects with progress, lead and target;
  a project page read from the top like a document: its icon and name, a
  summary of a line or two, its properties as symbols, its resources (web
  pages by their titles, and what is linked in the other apps), its text,
  milestones with progress, updates and issues. Each is changed where it
  stands. A web page is a register of the project's (`resource:<id>`: an
  http or https address, its title, a symbol and when it was added), so two added at
  once both stay; nothing is fetched from it.
- What has a symbol is shown by it: a line of activity wears the property it
  changed, a cycle whether it has ended, is under way or is to come, a
  project on the roadmap its icon and health. New project and New initiative
  ask as New issue does. A rate or a cost is asked for in a popup, so the
  money page holds only what is known. One of a few (how a list is grouped, a
  setting, what reaches you, the issue time is logged on) is a symbol that
  opens the kit's list beside it (`choice` in `parts.js`), never the browser's;
  so does the filter. A recurring issue, a field and a holiday are added in a
  popup. Every line of Find has a symbol, and a related issue its
  status.
- In a text a web link has a symbol and stands without its `https://`, and an
  issue's key stands with its status and title and opens it. That is only how it
  looks: the Markdown is kept as written, the line being written in shows just
  that, and nothing is asked of the web. What can be done to a resource is
  behind one symbol. A project's head also says how it goes, as its last
  update does; a press there begins the next one.
- In Settings a label, a template, a field and a recurring issue take one line
  each: its mark, its name, and a symbol for what can be done to it. What is
  taken from every issue is asked about first.
- Roadmap: the space's projects on a time line, grouped by team, dragged to
  move their dates.
- Triage: issues with the triage kind (created by guests, imports, or anyone
  who leaves the status at Triage). Accept (to a status, with assignee),
  Decline (cancelled, with a reason), Duplicate of, Snooze. Anyone with
  Write triages.
- One list to find anything (Ctrl+K, Cmd+K on a Mac, and the header's
  search): every action on the selection by name with its key, what was opened
  last, projects, views, where to go, and issues. Words match in any order.
  The rest is there at once; issues come in after it from this device's own
  index and never move the row the keyboard is at. An issue's number typed
  whole comes first. What was opened last is forgotten at a lock.
- Keys, Linear's: `C` new issue, `A` assign, `I` assign to me, `S` status,
  `P` priority, `L` labels, `E` estimate, `Shift+D` due date, `Ctrl+.` copy
  its key (of several, a list of them), `Ctrl+B` copy branch name, `J`/`K` or the arrows move (left and right between a board's columns, and
  from project to project where projects are listed), `X` select, `Shift+X` select range,
  `Shift` and an arrow select on, `Ctrl+A` select all,
  `Enter` open, `Esc` back (to the issue's row, the list where it was), `G` then `I` inbox, `G` then `M` my issues,
  `G` then `T` triage, `/` filter, `?` the list of keys. Every one works on
  a selection of many issues.
- On Android the same views; a board scrolls sideways one column per swipe,
  and a long press drags a card (app.md, Home's dragging).
- Instant, held by the app's walk: the app's first Projects screen within
  100 ms of the tap, from the device's copy; a board of 1,000 cards drawn in
  one frame on a laptop and four on a phone; a field change painted in the
  same frame, saved behind.
- A project's page has its icon (one of the kit's, by name), its lead, its
  members and a description. Each member is a field of their own, so two
  people added at once both stay. Being a member gives no access: that is the
  team's.
- A project deleted leaves its issues where they are, in no project; undone,
  they are in it again with their milestones.
- A project's milestones are made, renamed, dated and deleted on its page,
  and its issues grouped by them. An issue has a milestone of its own project
  only: moved to another project or the milestone deleted, it has none.
- A team's templates are what a new issue can start from: named and saved in
  Settings, chosen in New issue, where all they hold can still be changed.
  What a template leaves open stays as it was. A recurring issue is another
  thing: it makes issues by itself.
- A project saved as a template keeps its icon, summary, text, members,
  milestones and issues, sub-issues under theirs, with every day counted from
  its start. Left out are what was cancelled or waits in triage, comments,
  updates, links, relations between issues and custom fields. New project
  offers the team's: the days are counted from the start chosen there, or from
  today, and every issue begins anew. It is kept beside the views, in the field
  `project`; a version that does not know it keeps it and shows nothing.
- An initiative is a goal with the projects that lead to it, from any team,
  one initiative a project. It belongs to the team it was made in, whose
  people see it; its progress is its projects'.
- Favourites are each person's own: issues, projects and views with their
  star on, listed in the sidebar by name. One deleted is left out while it is.
- Issues are picked with X or the box beside each. A bar then holds what can
  be done to all of them; a right click offers the same, for the picked ones
  or for the one pressed.

## People, roles and guests

The access ladder (accounts.md, Access) decides keys and what a box takes;
roles only narrow it. This is the Pages model with two additions: roles and
the money boundary.

- A team is a thing in its space's access record, its people the space's
  members by their role's default rung, plus grants (a contractor given
  Write on one team only sees that team). A personal team is the person's
  own.
- Boundaries are Pages' (pages.md, Permissions and keys): each team is a
  boundary, one shared-content namespace with its own keys. A project
  becomes a boundary of its own when its access differs from its team's: a
  guest is added, or it is restricted to some of the team. Its issues then
  live in its namespace, and moving an issue across is Pages' copy and
  delete with a forward pointer. A private team (Linear's) is a team that
  does not inherit the space's members.
- The rungs in Projects:

  ```
  Read     see the team or project: issues, comments, reports
  Comment  comment, react, subscribe; with the guest setting, create issues into triage
  Write    create and edit issues, triage, log time, plan cycles, move dates
  Manage   team settings, statuses, labels, roles, people, extras, linked repositories
  Owner    delete the team, hand it over
  ```

- Roles (Jira's project roles, narrowed): a role is a name, a rung and a
  list of things it may not do at that rung, edited by anyone with Manage on
  the team, kept in the team settings document. Each team starts with
  Viewer (Read), Commenter (Comment), Member (Write) and Admin (Manage);
  admins add their own, such as "Contributor: Write, but may not delete
  issues, change cycles or edit others' time". Each person's role in a team
  is a register in team settings, written only by Manage.
- A role never widens its rung: the rung is what the access record grants
  and what the keys follow; a role's limits are checked by every device as
  Git's registers are (git.md, How the records are built): a change counts
  only when its signer's rung and role at the change's access position
  allow it, judged at a position the signer does not pick. A modified client
  can write a forbidden change; nobody else's device shows it.
- What a role can limit (each a switch): delete issues; edit others'
  issues; change status to completed or cancelled; edit cycles; edit
  projects and their dates; edit the schedule; log time; edit others' time;
  triage; manage views shared with the team. Reading cannot be limited by a
  role (what a person can read is what their keys open): to hide something,
  it goes in another boundary.
- Guests: the guest account kind (games.md, Guests; accounts.md, Access)
  added by a member to one project, with Read or Comment, at most. Adding a
  guest makes the project a boundary, so the guest's keys open that project
  and nothing else of the team: no other project's titles, no team
  settings beyond the statuses and labels the project needs (copied into
  its boundary's own settings), no money. A guest sees members by name only
  as they appear in the project.
- Guests create issues in their project (David, 2026-12-20), and nothing
  else: no project, cycle, label, view or relation. A guest's new issue
  goes to triage whatever status it names: every device shows an issue
  whose creator is a guest at the boundary's triage status, unassigned,
  until someone with Write accepts it, so a modified client cannot skip
  triage. The guest may edit its own issue's title and description and
  comment; any other field it writes counts for nothing. Its objects count
  against the project owner's storage (the owner of the space the team is
  in), as Git plans for its guests (git.md, Who may post), and a team may
  turn guests' issues off in its settings.
- Removing someone: Pages' rule, a new epoch they never get; what they
  synced before stays on their devices.

## Scheduling

On only for projects with the Gantt extra. OpenProject's rules, run on the
device.

- Each issue in such a project has a mode. Manual: its own start and finish
  dates. Automatic (the default): a duration in working days and an
  optional "not before" date; its start is the latest of "not before" and
  each issue it follows' finish plus that relation's lag, moved to the next
  working day; its finish is its start plus its duration in working days.
- A parent with children spans them: its start is their earliest start, its
  finish their latest finish; its own dates are not stored.
- Working days and holidays are the team's (team settings). Dates are
  calendar dates with no time, so nobody's time zone moves them.
- Computed, never stored. Each device works out every automatic date from
  the merged document, a pure function of the stored fields: two devices
  holding the same updates show the same dates, and there is no write for
  two devices to race over. A change to one issue moves its followers on
  every device as soon as the change arrives, with no device "doing the
  reschedule". The function is a topological pass over the follows graph,
  linear in issues and relations; 5,000 issues take well under a
  millisecond, so dragging a bar moves its followers every frame.
- Cycles. The engine merges any relations, so two people offline can add
  A follows B and B follows A. A device refuses to add a relation that
  closes a cycle in what it holds; for cycles that arrive by merging, the
  relation with the highest id in each cycle is set aside (ignored for
  scheduling, marked on both issues: "This dependency makes a loop"), the
  same choice on every device. Built (core/projects schedule.rs): a loop
  is a strongly connected part of the follows graph, a parent's span
  counted; each round sets aside the highest id in each part, until none
  is left. A child that follows its own parent is such a loop.
- Only within one boundary (David, 2026-12-20, for the first version). A
  relation to an issue in another boundary never moves dates by itself:
  devices that cannot open the other side would compute other dates.
  Projects are inside one boundary, so a project's Gantt is whole.
- Across boundaries a device that opens both sides works out where the
  follower would start; when that is later than its dates, the follower
  shows "Blocked, now late" with the issue that pushed it and by how many
  working days. Someone with Write on the follower accepts (an ordinary
  write of its "not before", or of its dates when manual) or dismisses it
  for that finish date; a later move of the other side warns again.
  Devices that cannot open the other side see "Depends on an issue you
  cannot see" and no warning.
- Dragging. Moving an automatic bar sets its "not before"; resizing sets
  its duration; moving it before what it follows snaps back to the earliest
  allowed start with the reason shown. A manual issue that starts before
  what it follows finishes is drawn with a warning, as OpenProject does.
- Only `follows` (finish to start) schedules in the first version, as in
  OpenProject. Start to start and finish to finish are later.
- Who hears: the assignee of an issue whose dates moved because of
  another's change is told by their own device (Notifications), with what
  moved it.
- Tests: the function against OpenProject's own examples, read from its
  documentation and specs, worked by hand; random graphs merged in shuffled
  orders give the same dates on every replica; the loop rule leaves no loop
  and picks the same relation everywhere. A Lean model of the pass: it ends,
  every follower starts after what it follows plus lag, and the loop rule
  sets aside at least one relation in every loop.

## Time, costs and budgets

On per project, each its own switch.

- Time tracking: a person logs hours against an issue for a day, or starts
  a timer (kept on their device, logged when stopped or when one starts on
  another issue; hours that cannot be logged stay with it). Hours are in the
  boundary's `issues` document: everyone who reads the project sees them.
- Costs need more secrecy than hours: a person's hourly rate is not every
  teammate's business. So rates, cost entries (materials, travel, fixed
  costs) and budgets are in the team's money document, a boundary of its
  own (a thing in the access record, "Money" under the team) granted to
  whom the team chooses. Without that grant a device holds no key to it and
  shows no money anywhere.
- Rates: per person, per team, with a valid-from date (OpenProject's), so a
  raise does not change last year's costs. A cost is hours times the rate on
  that day, computed on devices that hold both.
- Budgets: per project, planned labour (hours and rate) and planned other
  costs; the project page shows spent against planned to those with Money.
- Reports of time (by person, issue, project, week) for everyone who reads
  the project; reports of cost for those with Money. CSV export.

## Workload

On per team. Per person, per week: the estimates (or hours, where the team
estimates in hours) of issues assigned to them with dates in that week,
spread over their working days, against their capacity (hours a week, kept
per person in team settings, with their days off). Over capacity shows red;
dragging an issue to another person or week changes its assignee or "not
before". Computed on the device from what it can read; issues in boundaries
it cannot open are left out and the view says so.

## Rules on a timer

No server runs anything, so every rule that a central tracker runs on a
clock is either computed when read or done by any device, idempotently.

- Cycle rollover: an unfinished issue in a cycle that has ended shows in
  the team's next cycle, computed, not written; the issue keeps the cycle it
  was planned in, so Reports can count carry-over. Moving it on by hand is
  an ordinary write.
- Archiving: an issue closed longer ago than the team keeps them out (one to
  twelve months, three unless it says, in its settings) is moved to the
  archive document of the quarter it closed in by the first device with
  Write that notices. The copy is keyed by the issue's id, so two devices
  moving it at once make one archived issue; it leaves `issues` only once
  the archive holds it. A team that then keeps them longer gets back those
  it would still have out, and one opened again is in the lists at once.
- Recurring issues (a template with a rule, "every first Monday"): the
  device that notices a due occurrence creates it with an id made from the
  template and the date, so two devices create the same issue once.
- Due date reminders: each device sets its own local alarm for the issues
  its person is assigned or subscribed to; nothing is sent.
- Auto-close of stale triage and auto-archive of done projects: the same
  as archiving, a setting of the team; not built.

## Notifications

Made on the recipient's device, from what it merges, as Git's are (git.md,
Notifications). Nobody's device decides what someone else hears, and
nothing about it is stored where others read.

- Signals: every flush of a Projects document is a storage write and a feed
  signal (feed.md); every edit also goes as a `live` frame (pages.md,
  Storage and sync), so boards update while people work. Teams in shared
  namespaces use the namespace's signals; a personal team adds the topic
  `projects` to feed.md's list.
- What a device tells its person, from the changes it merged: assigned to
  them or taken off; mentioned (`@name` in a description or comment is a
  mention atom with the account in it, pages.md, Documents); a comment, a
  status change or a new sub-issue on an issue they subscribe to; their
  issue's dates moved by scheduling; a blocking issue closed; a project
  they lead or subscribe to has an update; a guest's issue in triage (for
  those who triage); their due dates (local alarms).
- What a device last saw is in its memory only. So what it already holds of the
  shared teams is looked at before anything new is fetched, also when no
  window of Projects is open: what others did while the app was shut comes
  after that look, and is told. The first look at a team tells nothing (a new
  device repeats no old news), but in a team just shared with the person it
  tells the open issues they were given in it and where they are mentioned.
- Subscriptions are the person's own: a sealed file in their personal
  storage, synced between their devices, never in the team's documents. A
  person is subscribed to issues they created, are assigned, commented on
  or were mentioned in, unless they unsubscribe, and to whatever they choose.
  So teammates do not learn who watches what.
- The inbox: the list of those notifications, newest first; read, snoozed
  and archived states in the same personal file. Inbox and My issues are
  the person's view across every team and space they are in.
- Mentioning someone who cannot read the issue asks the writer whether to
  add them (a guest invite, for a non-member); nothing is sent until they
  say.
- Outside the app (notifications.md): what a kind's choice sends as a pop-up
  is said by the device's own notifications too, once, by each device that
  hears of it while it is unlocked; what waited in the inbox at an unlock is
  not. Pressed, it opens the issue or the project. An open issue of the
  person's is said on the day it is due, by the clock of the device, once a
  day: the device keeps, sealed and for itself, which it said. One switch
  turns the pop-ups off on one device; a kind's choice is for all of them.
- A team shared with a person, or one of a family or organisation they come
  into, is said once: "ann shared House with you", and a press opens the team.
  A guest is told of the one project in the same way, and a press opens it.
  Each of their devices says it when it first finds the team (`tell::shared`).
  What a new device finds the first time it looks is no news, nor is a team of
  one's own from another device. It has a switch of its own on each device and
  no entry in the inbox: an older app could not read the inbox with a new kind
  in it.
- Phones, designed and not built. A phone parked on a box is woken by changes
  as feed.md says. A busy team changes all day, and a phone does not need waking for each
  change, so a phone follows Projects spaces quietly: a change makes no
  wake for it. What wakes it is a preview note: the writer's device, when
  its change assigns or mentions someone, seals `{who, what, issue}` ("Ann
  assigned you ENG-42: Fix the gate") to the space's preview key (feed.md,
  Notify-only key) with a short tag made from the preview key and the
  recipient's account, so the box wakes only phones that registered that
  tag; the phone shows the note only if it names its own person. Comments
  on subscribed issues reach a phone at its next sync, not by a wake.
  Settings, This device, Lock screen gains Projects previews, on or off.
  Two feed changes come with this: a quiet follow, and wakes by tag. David
  accepted (2026-12-20) that boxes see how often a phone is told something
  in a space, in exchange for not waking every phone for every note.
- Settings, each person's own (David, 2026-12-20), in the same sealed
  personal file as subscriptions: for each kind (assigned, mentioned,
  comments, status changes, new sub-issues, dates moved, blocker closed,
  project updates, triage, due dates) whether it reaches the inbox, the
  inbox and a pop-up, or nothing; and off for a whole team, a project or a
  single issue (muting), or for a kind within one of them. The device
  applies them to what it makes: nobody else learns them, and a writer's
  device still seals its preview note for an assignment or a mention, the
  recipient's phone dropping it when its person turned that off. Unless they
  chose otherwise, an assignment, a mention, a due date, and a comment or a
  status on an issue they made, have or wrote on pop up; the rest stays in the
  inbox. Of one issue one pop-up is said: comments and statuses that follow
  within five minutes of it wait, and are said as one ("2 more"); what was
  read meanwhile is not. An assignment or a mention never waits.
- Whoever made an issue is told when the one who has it hands it back or on to
  another (a note of the kind `status`, `what: "passed"`). An issue opened from
  the inbox is opened at the first unread comment, and the new ones are marked.
- Not Mail (David): no email notifications and no email to issue.

## Integrations

### Git

Projects and Git live side by side (David, 2026-12-20): Git keeps its own
issues, and people join the two with links where they want them.

- Links, each a record keyed by its two ends and its kind, added and
  removed like relations:

  ```
  team -> repository        the team's issues may be named by the repository
  project -> repository     the project's issues may be named, and the project
                            page shows the repository's pull requests
  issue -> repository       this issue may be named; its page lists the repository
  issue -> branch           "working on it"
  issue -> pull request     links, or closes when merged ("closes" kind)
  issue -> Git issue        the two shown on each other's pages
  ```

  Repositories, branches, pull requests and Git issues are named by the
  repository's opaque id (git.md, Where the records are kept) and their
  number or ref. Linking a team or a project to a repository takes Manage
  there and Read on the repository; linking an issue takes Write on the
  team and Read on the repository.
- Only linked repositories act: a repository's branches, commits and pull
  requests act on an issue only when the repository is linked to that
  issue, its project or its team, so `ENG-12` in a stranger's public
  repository does nothing.
- Branch names: `Ctrl+B` copies `eng-42-fix-the-gate` (Linear's form,
  the prefix and title set per team). A branch, commit or pull request
  whose name, title or text names `ENG-42` links to it.
- Words, Linear's: `fixes`, `fix`, `closes`, `close`, `resolves`, `resolve`,
  `completes` before an issue number close it when the pull request merges
  into the default branch; `part of`, `refs`, `related to` only link it.
- Status follows the pull request, per team setting, Linear's defaults: a
  branch pushed or a draft opened moves the issue to the team's first
  started status; review requested to "In review" if the team has one;
  merged to the first completed status. Each step can be turned off.
- Who writes it. No box reads a private repository and none writes to
  Projects, so a member's device does: whichever device of someone who can
  read both the repository and the team sees the Git record first (when it
  syncs the repository's records, as Git's notifications are made, git.md,
  Notifications) writes the link or the status change, signed as theirs.
  Merging happens on a device in the app (git.md, Pull requests), so the
  merger's device writes it at once when the merger has Write on the team.
  Two devices writing the same link write the same record (keyed by
  repository, pull request and issue), so it appears once.
- Checked like any write: the status change counts only with Write on the
  team (and a role that may complete issues), and every device checks that
  the pull request it names is merged in the repository's signed records
  when it can read them. People who cannot read the repository see "Linked
  pull request" with no title.
- The issue shows each linked branch and pull request with its state
  (open, draft, in review, merged, closed) and its checks (ci.md), read
  live from the Git records on the device.
- Git's own issues stay as they are (git.md, Collaboration). A Git issue
  linked to a Projects issue shows it, and the other way round, each title
  only to those who can read it; neither closes the other.
- Linking by hand: from an issue, "Link pull request" picks one of a linked
  repository's pull requests (links or closes); from a pull request's page
  in Git, "Link issue" does the same. A hand link of the closing kind closes
  the issue when that pull request merges, as the words do.

- Built: linking the member's own repositories, and their branches, pull
  requests and issues, from Projects; the words, and the status following.
  The app reads the linked repositories' records behind the window (Git's
  `Records`, core/git/remote/src/records.rs): at an unlock, when a sync
  brought something of Git's, when something was changed in Git here, and at
  a look at an issue, at most twice a minute. A public repository's records
  count only when the site gave them whole; until then what was read before
  stands, and one never read is judged as by someone who cannot read it. The
  commits' words are read from the repository's copy, so a device without one
  goes by the title, the text and the branch.
- Built: on a pull request's and an issue's page in Git, the member's own
  repositories, the issues linked to it: each opens in Projects, a link is
  removed, and "Link issue" makes one (app/web/screens/git/issues.js).
- Not built: repositories of a shared space, which have no pull requests
  or issues in the app, and other members' public ones.

### Pages

- Linking: an issue or project holds page links (page id). The issue shows
  the page's title and opens it in Pages, for those who can open it; others
  see "A page" and no title. A project's Documents section lists them.
- Built: links to the person's own pages, files and photos, from an issue
  and a project. "Page, file or photo" in the Link menu finds them by their
  titles; a press on one opens it in its app. The link keeps an id, never a
  title: a page's and a photo's own, and of a file its first version,
  which stays its own and leads to the file wherever it is moved and whatever
  it is called (`lasting`, `Client::now_of`). Not the version linked: one not on
  a box yet can lose its number to another file. Each device reads the title from its own apps,
  behind the window, so nothing waits for them; a hidden photo has none.
  Projects knows none of those apps: the app hands it a `Beside`
  (app/projects/src/beside.rs, app/tauri/src/projects.rs).
- Not built: a file of a shared space cannot be linked, because shared
  content names its files and gives them no lasting id (`Content::entries`).
  In a shared team, a link to a page, file or photo of one's own says "A
  page", "A file" or "A photo" to the others.
- Mentions both ways: typing `ENG-42` in a page makes a live chip (title and
  status) for readers who can open the issue; the issue lists "Mentioned in"
  the pages that mention it, made by each device from the pages it holds.
- A Pages database can show Projects issues: a database view whose source
  is a team, a project or a saved filter. Its rows are the issues the device
  can open, its columns Projects' fields (and the database's own columns,
  kept in the database, keyed by issue id). Editing a Projects field there
  writes to the Projects document under Projects' rules; a reader without
  Write there sees it read only.
- One engine, one boundary model, one comment model and one editor: a
  description is a Pages document with Pages' blocks, so an issue
  description can hold everything a page can (tables, checklists, embeds).

### Files and Photos

- Attachments are Pages' embeds (pages.md, Embeds and files): a file of
  Files or Photos is referenced where it is, its key wrapped under the
  boundary's epoch key and named in `content/refs`, so the issue's readers
  read that file and nothing else. A file dropped on an issue is stored in
  the boundary's namespace, not in Files.

## Reports

Computed on the device from the issues and their activity logs. Charts are
our own (no chart library). Built in core/projects reports.rs as data:
each report is its series and a table, and the table is its CSV. How the
page draws them waits for David's input on the screens (the page's script
audit bans setting SVG attributes, so not SVG built by script).

- Cycle: scope, started, completed (in issues and in estimate) per day of
  the cycle, as a burndown (Taiga's) and a burnup; added after the start
  and carried over from the cycle before; completion against the average of
  the team's last three cycles.
- Project: progress by milestone, scope and completed over time, issues by
  status, assignee and label; the target date against a projection from
  the last four weeks' pace.
- Team: issues created and closed per week, time from created to started
  and started to completed, open issues by age.
- Time and money: Time, costs and budgets.
- Activity times are each writer's device clock, held to at most five
  minutes past the receiving device's clock and never before the change it
  follows (as the apps setting does, app.md, Apps), so a member cannot put a
  change in the future; one could backdate their own work, which Reports
  cannot tell. Accepted: a team's members are trusted with their own team's
  numbers.
- Export: any view or report as CSV.

## Undo

- Ctrl+Z takes back the last change, of any kind, and Ctrl+Shift+Z does it
  again: up to 100 actions, on the device that made them, until a lock
  (`core/projects/src/undo.rs`). Making a team, timers and what Git moved are
  not among them.
- Undoing writes the values that stood before, as changes like any other:
  they sync, they are judged, and nothing leaves the log. A field another
  device changed since is left as it is there. What the action made is marked
  deleted; an issue's number stays its own.
- A deleted issue is only marked so. The team's Deleted issues (Settings, or
  Ctrl+K) lists them, each with Restore: it comes back whole, comments,
  relations and number with it.

## Search

- On the device, over every team it holds: numbers, titles, labels,
  descriptions and comments on computers and for what a phone keeps.
  Results name their team and space (app.md, Spaces). An index of our own:
  words and prefixes in memory, rebuilt from the documents at unlock and
  kept up as changes merge. Pages needs the same; one shared crate for both.
- Filters as typed, in the filter bar and the command menu, Linear's and a
  little of JQL: `assignee:me status:started label:bug priority:>=high
  due:<2w project:"House move" -label:blocked`. The parser takes only what
  the person types, and is fuzzed anyway.
- The same by menu: Filter (F) lists what to filter by, then its values, each
  picked or not. The menu writes the same text, shown as chips: is or is not,
  the values, and a cross. A name with a space, comma or quote is quoted.

## Offline

- Everything is on the device it needs, so everything works offline:
  creating (from the number block), editing, moving, logging time, reports.
- What Projects reads stays on a device with other apps' small files, 32 MB in
  all, the least lately read thrown out first, and a team whose changes are not
  here shuts all of Projects. So "Download" in Settings, For me, keeps all of
  it: every team's changes and pictures, and the person's own file, never thrown
  out, and what comes later follows (storage.md, Kept on this device;
  `app/projects/src/projects_here.rs`). No team alone, as one missing shuts the
  rest too.

  | Threat | Met by | Tested |
  | --- | --- | --- |
  | Thrown out for room while no box answers | kept apart from both limits | `kept_projects_open_with_no_box_and_nothing_else_left_here`, and what happens without: `projects_not_kept_are_shut_by_the_same` |
  | A file of the person's or another app's is taken for one of it | only names Projects keeps (`names.rs`) | `only_what_projects_keeps_is_kept` |
- What needs the network: new number blocks (one block is kept ahead),
  adding people and guests (the users Worker), and seeing others' changes.
- Edits made offline merge when the device is back: different fields both
  stay; one field keeps the later; text merges character by character. The
  activity log shows both changes, so "Ann set Done while Bob set In
  progress" is visible, not silent.
- Computers keep every team of the spaces they follow, archives included.
  Phones keep `issues` and team settings of every team, and descriptions and
  threads of the issues they opened recently, are assigned, or marked
  "available offline"; archives on demand.

## Import

On the device: each importer reads an export file, or the other service's
API with a token the person pastes, which stays on the device and is
forgotten when the import ends. Nothing goes through a box or a Worker.
Each import first shows what it found (teams, people, statuses, labels)
and a mapping: their statuses to ours, their people to members or to names
kept as text, their custom fields to ours. A large import writes one
snapshot per document, not an update per field.

- Built in the second pull request: every format's export file, and the
  API (with a pasted token, through the app's own HTTP client) for GitHub
  and GitLab only. Linear's, Jira's and Asana's APIs are later; their
  export files cover the same fields.
- Linear: its API (GraphQL), teams, issues, comments, cycles, projects,
  labels, relations, attachments; or its CSV export.
- GitHub and GitLab issues: their REST APIs, issues, comments, labels,
  milestones (as projects or cycles, chosen), assignees; pull request links
  kept as text. Commonty Git's own issues from the repository's records.
- Jira: its CSV export (all fields) or the Jira Cloud REST API; issue types
  become labels, epics projects, sprints cycles, story points estimates.
- Trello: its board JSON export; lists become statuses, cards issues,
  checklists sub-issues, members and labels mapped.
- Asana: its JSON export or API; sections become statuses or projects.
- CSV: any file, columns mapped by hand, with saved mappings. Our own
  reader (quoted fields, embedded line breaks, the common encodings).
- Every importer parses untrusted input: size and count limits, fuzzed.
  HTTP goes through the client already in the tree, from Rust, never from
  the window.
- Export: the team as a zip of CSV and Markdown (descriptions and threads),
  attachments beside, so leaving Commonty is easy.

## What a box sees

- What Pages' boxes see (pages.md, What a box sees): that namespaces
  exist, how many update objects each document has (by a keyed name), their
  padded sizes and times, and the size and timing of `live` frames while
  people work.
- From Projects in particular: the users Worker sees a team's opaque id
  ask for number blocks (so roughly how many issues a team makes); boxes
  see preview-note tags, so how often a phone is told something in a space,
  never what or by whom.
- Never a title, a number, a status, an assignee, a comment, an hour, a
  rate, a link to a repository or page, or who subscribes to what.

## Threats and tests

Each with the test that holds it; `core/projects` unless named. Pages'
threats T1 to T20 (pages.md) hold for every Projects document and are not
repeated; their tests run over Projects documents too.

```
P1  A box reads issues               sealed objects and frames only (Pages T1)
    test: projects_box_sees_no_plaintext: every object, frame, number request
    and preview tag a box or Worker handles is scanned for a planted marker
    in a title, label, comment and hour note; none holds it
P2  A guest reads beyond its project the project is its own boundary
    test: guest_reads_one_project: a guest's device holds no key, title,
    number or count of any other project, team setting or money entry
P2b A guest's issue skips triage or  devices show a guest-created issue at
    edits fields                      triage until Write accepts it; a guest's
                                      other field writes count for nothing
    test: guest_issue_lands_in_triage: a guest's crafted issue naming Done
    and an assignee shows at triage, unassigned, on every other device
P3  A role is bypassed by a modified  every device judges role limits at the
    client                            change's access position
    test: role_limits_hold_on_every_device: a Contributor's crafted delete,
    a Commenter's status change and a guest's field edit are written and
    shown by no other device
P4  Rates and costs leak to the team  money is its own boundary
    test: money_needs_its_grant: a member without Money holds no money key,
    and no report, export or Pages view on their device names a cost
P5  Two devices reschedule            dates computed, never stored
    differently
    test: schedule_converges: 500 random relations and date changes, merged
    in shuffled orders on three replicas, give equal dates everywhere
P6  A dependency loop hangs or        refused when added; on merge the highest
    diverges                          id in each loop set aside
    test: loops_set_aside_alike: concurrent A follows B and B follows A
    end with one relation set aside, the same on every replica, and the pass
    ends
P7  A number is claimed twice         signed blocks per device
    test: numbers_unique_or_shown: an issue numbered outside its device's
    block is refused; a Worker's double block gives one of the issues a new number
P8  A stranger's commit closes an     only linked repositories act
    issue
    test: unlinked_repo_does_nothing: "fixes ENG-1" merged in a repository
    not linked to the team changes nothing
P9  A forged "merged" closes an issue the status change needs Write on the
                                      team; devices check the merge in Git's
                                      signed records where they can read them
    test: forged_merge_refused: a status change citing an unmerged pull
    request, or written by someone without Write, is not shown
P10 A link leaks a private repository  pull request titles shown only to
    or page title                     readers of the repository or page
    test: links_show_no_title_without_access: a team member without the
    repository sees "Linked pull request" and nothing of its title or branch
P11 A Pages database shows issues     rows only from documents the device
    beyond its viewer's access        opens; writes under Projects' rules
    test: pages_view_respects_projects: a viewer with Read sees rows read
    only and no rows of a boundary they lack
P12 Notifications leak who watches    subscriptions in personal storage
    test: subscriptions_private: no team document or box object holds
    another person's subscription or read state
P13 A preview leaks to Google or the   notes sealed to the preview key; tags
    box                                keyed with it
    test: projects_preview_is_ciphertext: the FCM payload is ciphertext;
    the tag does not match across spaces or epochs
P14 Two devices create the same       ids made from the template and date,
    recurring issue or archive one    archive copies keyed by issue id
    twice
    test: timer_rules_idempotent: two replicas running every timer rule at
    once end with one issue per occurrence and one archived copy
P15 A member backdates or postdates   times held to five minutes ahead and
    activity                          after their predecessor
    test: activity_times_clamped: a change claiming next week counts at the
    receiver's clock plus five minutes
P16 An import exploits a parser or    limits, fuzzed parsers, tokens never
    leaks the token                   leave the device
    test: import_fuzz (built as proptest over every format, raw bytes and
    shaped JSON and CSV, since cargo-fuzz would be a new library; the
    first plan was one cargo-fuzz target per format, in CI for a fixed
    time); import_token_stays: no request but to the named service carries
    the token, and it is gone after the import
P17 A filter or search input hangs    our parser, bounded
    test: the fuzzed filter parser finishes within its bound on every input
P18 A removed member keeps getting    a new epoch (Pages T3)
    changes
    test: removed_member_projects: after removal their device opens nothing
    written later in the team, its projects or money
P20 A muted kind or issue still      settings applied by the recipient's
    notifies                          device; previews dropped there too
    test: muted_notifies_nothing: an issue muted, a project turned off and
    a kind turned off make no inbox entry, pop-up or shown preview
P21 A cross-boundary dependency       never moves dates; a warning only on
    moves dates                       devices that open both sides
    test: cross_boundary_warns_only: a follower in another boundary keeps
    its dates and shows "Blocked, now late" with the days, on devices
    holding both
P22 A later create re-claims an      ids made from their creator; the first
    issue or comment                  create stands
    test: creator_never_changes: no sequence of creates, early stamps
    included, by anyone, changes an issue's or a comment's creator
P23 A device running a timer rule    an occurrence holds only its template
    lends its authority (recurring    and day; its fields are the template's,
    issues)                           judged as the template author's
    test: recurring_issues_carry_their_author_not_the_device: a template
    naming what its author may not set is refused, and one whose author
    lost Write makes no issue, whichever device notices
P19 Concurrent edits lose work        per-field registers, text CRDT, activity
                                      log keeps both
    test: offline_week_merges: two devices editing the same issues offline
    for a simulated week merge with every change in the activity log
```

## Build plan

The whole service is the feature (David, 2026-12-20): Projects lands in
three pull requests, each with its tests, in this order. The steps inside
each are the order of work, not separate pull requests.

The first pieces were built before David approved Pages' engine (Loro,
2026-12-20), behind an engine-neutral store in `core/projects` (`store.rs`): the
records, their merge rule (per-field registers ordered by Lamport time and
peer, label sets, relations and links keyed by id with tombstones, a
fractional order) and the changes a device makes are ours. An in-memory
store holds them for the tests, and the app's saves hold them for people
(On the app's saves, below). Next, the store
is backed by Pages' documents (`core/pages/engine`) and uses Pages' access
and update types (`commonty_pages_core::access`: levels, boundaries,
epochs; `commonty_pages_core::update`: peer ids, sealing, checking) instead
of its own copies, once those crates land; nothing above the store changes.

David saw a clickable mockup first (2026-12-20: every front end is shown
to him before it is built) and asked for Linear's feel: calm, dense, fast,
keyboard-first, quiet greys, little chrome, the left sidebar. Each pull
request carries the screens of what it builds.

1. The core. This page; `core/projects`: records and
   fields, the store and its merge, the activity log, role judging (P3,
   P19), guests' issues into triage (P2b), numbers from signed blocks (the
   device's side, P7), cycles and rollover, archiving and recurring issues
   (P14), projects, milestones, updates; search and the filter language
   (P17); the app's `projects` command; the screens: lists, boards, the
   issue, triage, cycles and a cycle's page, projects, the roadmap, saved
   views, keys and the command menu, and the app's own settings.
2. The extras. Scheduling (P5, P6, P21), with the Lean
   model; time tracking; money (rates with valid-from dates, costs,
   budgets; P4 where it does not need the boundary's keys); workload;
   reports (cycle, project, team, time and cost) as data, and CSV export
   (P15); custom fields; importers for CSV, Linear, GitHub,
   GitLab, Jira, Trello and Asana, fuzzed (P16), and export as CSV and
   Markdown.
3. Integrations and notifications. Git links (team, project, issue to
   repository; branches, pull requests, Git issues), branch names, the
   words, status following (P8, P9, P10); Pages and Files and Photos links
   as records; notifications made on the device, the inbox, subscriptions
   and each person's settings (P12, P20).

On Pages' crates, once they land: the store on Pages' documents and boundaries
(P1, P2, P11, P18), the number counter in the users Worker and its budget
rows, teams as access record things, project boundaries for guests, the
feed's quiet follows and wakes by tag with Projects previews (P13),
attachments as Pages' embeds, the Pages database source, and Android's
views.

## On the app's saves, until Records

Records (the shared database) will hold a team's changes and share them.
Until it is there, `app/projects` keeps them in the account's own saves
(layers.md), behind the two interfaces Records will take over: `Log`, a
team's changes, and `PersonalFile`, a person's own file.

- A team's log is files named `projects/teams/<team>/<peer>/<n>`, its money
  the same under `projects/money/`. A device writes only its own files, so
  two devices never write one name; every device reads them all. A file is
  written again until it holds 64 KiB, then the next begins.
- The personal file is `projects/you`: subscriptions, the inbox, settings,
  the running timer and views not shared. Two devices' texts of it are
  merged. It is at most 1 MiB, past which the oldest subscriptions made by
  themselves are left out; they are made again while their reason stands.
  Then the oldest drafts go.
- Only names of exactly these shapes are Projects' (`own_file` in
  app/core/src/apps.rs; a team's id is 32 hex digits, a peer 16), and the
  copies two devices leave of them. Files leaves those out, programs can
  neither list, read, write nor delete them, and a change to one is
  Projects'. Everything else under `projects/` is the person's own folder.
- Nothing is said to be saved before core has it: a change that could not
  be kept answers "not saved" with why. A file that cannot be read stops
  Projects and is never written over.
- Number blocks are given by the device itself, past every block it knows,
  not signed by a Worker. Two devices that both number issues before either
  hears of the other can give one number twice, settled as Numbers says.

Not built: teams shared with other people, the app's Git records, Pages,
Files and Photos as Projects' view of them, previews and wakes by tag, and
Android's own views (a phone shows the same pages at its width). Until the app
gives them, linking and following Git and the rest are not offered, and guests,
private teams and roles only in a team that has other people.

## Teams with other people, on the app's saves

It uses the shared content, access records and saves that exist: no service
of its own at the users Worker, and no second store of records
(`app/projects/src/together.rs`).

- A team made in a family's or organisation's space is one shared-content
  namespace of the service `files` there, found by the team's id, never by a
  name. The namespace's id holds the team's, so a listing says which are
  teams and none is opened to find out.
- Each device writes only files of its own, first in its account's own saves,
  at once and offline as in any team. Behind the window they are carried into
  the namespace and the others' brought: after a change, after a sync, and
  when the feed says the namespace changed. No two devices write one file, so
  two people changing one issue both keep their changes; the same field
  changed twice is settled by the change's stamp, as between one person's
  devices.
- A file counts only for the account that signed its entry, and only for
  changes that name that account as their author. A change is judged by the
  rung its author held at the place in the access record it names, and never
  by more than they held where the file was signed.
- People are their account's key, never their username, which may change; a
  text's `@name` is their username. A person's own teams go on naming them as
  they do.
- Whoever makes a team holds Manage in it for as long as they may write
  there: the team's id is made from their account and a nonce, as an issue's
  is. Anyone who may write adds labels.

```
Stored                                                where
.commonty/projects/<team>/s/<peer>/<n>, own saves     each account's changes to shared teams
the same names, in the team's namespace               everyone's, each entry signed
.commonty/projects/<team>/f/<random>, there too       the pictures its texts show
Team register `founder`                               the nonce the team's id is made from
the others' files and who may do what, sealed         this device only, made again from the
                                                      namespace and the access record
```

- No version of the app shows what is under `.commonty/` among a person's own
  files; an older app lists a shared team's files in its space's Files.
- Keys: the namespace's own (shared-content.md); no new kind of key. Whoever
  is taken out reads nothing written after.
- Everyone with Files in the space sees its teams: an access record gives a
  service to all or one thing to some, so a private team waits for a rule of
  its own. The team's money stays with whoever made the team.
- A picture in a text stays in its writer's own storage under its address, and
  the writer's device puts it under the same address in the namespace, before
  the text. Only those that the person's own standing words show go: no text of
  another makes a device hand one out. The others' devices bring one when it is
  first looked at, and keep it on that device alone.

### Teams not in your list

Built (`app/projects/src/together/aside.rs`). A team whose files are in its
maker's own storage, with no namespace made of them and no entry in the
device's list of shared teams, is offered in the menu under "Teams not in your
list" with Put back.

- Only its maker is offered it (the author of its `founder`), and only while
  its space is theirs and they write there. A team with a namespace is brought
  by the next round instead.
- Nothing is put back, shared or deleted by itself: Put back says who will see
  the team, and only then does it go to them.

### A team moved into a space

Built (`core/projects/src/workspace/moved.rs`): a team's settings say who sees
it, and a person's own team can go to a family or an organisation there.

- What the team holds is written again into a new shared team, each change at
  its own time, as shared teams name people by account key and make their ids
  from it. Issues keep their numbers; relations, answers, links, favourites and
  notes follow to the new ids.
- What was deleted stays behind, and so does what a text said before it was
  changed. What an issue went through (status, person, dates) comes along.
- The team's costs stay with the person. Pictures in its texts go along.
- The new team's id is made from the old one's, so two devices that both move
  it make one team. The old one stays in the person's saves, marked and not
  shown. What another device still writes there is brought over, unless it was
  changed later in the new one.
- An app that does not know the mark shows both teams.
- It cannot be moved back.

```
Stored                                                where
Team register `moved`: the new team, its space, and   the old team, the person's own saves
how far each device's changes were brought over
```

### A guest on one project

Built (`app/projects/src/together/given.rs`), for a project of a shared team:
someone with Manage there adds a guest from the project's page.

- The project gets a namespace of its own in the space, beside its team's,
  and the guest a grant on that one thing. The team's namespace is never
  opened to them, so their device holds nothing of the rest of the team: no
  other project, no money, cycle, template or custom field.
- The issues stay in the team (this differs from Pages' copy and delete). The
  namespace holds a copy: whoever may write in the team puts there each field
  as it stands now, of the project, its milestones, updates, issues and
  their comments, with the statuses, the labels in use and the team's name
  and prefix. What a field said before is not handed on, nor a comment taken
  back. An issue moved out says it left, and nothing after.
- A guest's own changes go into the project's namespace, and the team's
  devices take them from there: only the guest's own, only issues and
  comments, and only issues made in that project.
- The grant is Write, as a namespace takes files from nobody below it.
  Projects holds a guest to Comment whatever the grant says, and to their own
  issues' title and description; a guest's issue waits in triage, and has no
  number until someone of the team deals with it.
- A guest reads what the team's writers hand on, on their word: a writer
  could hand on another's change that was never made. The team itself takes
  nothing from there but guests' changes.
- Taken out, a guest reads nothing written after; what they had read stays
  theirs. The project's namespace stays, and is written again with the next
  guest.

```
Stored                                                    where
.commonty/projects/<team>/g/<project>/<peer>/<n>          the project's namespace, each entry signed
the project's namespace: service files, thing = the       the space's access record
project's id and a mark made of the record and it
```

## Where integrations and notifications differ

Built in the third pull request (2026-12-20); where it differs from the
sections above:

- A status change that Git moved carries what moved it in the same
  register (`{status, cite: {repo, pull or branch, event}}`), so every
  device judges the citation with the write (P9).
- A branch link keeps a keyed hash of the branch's name, not the name: a
  team's records never hold a branch name or a pull request's title.
- A pull request whose branch name names an issue links it to close, as
  Linear does; `part of`, `refs` and `related to` in its title, text or
  commits only link.
- Status follows Git forward only: an issue already further on (or done)
  is never moved back by a branch or a draft.
- How a list is shown (group, lanes, order, what its rows have, the view it is
  saved as) is behind one symbol in its bar, Display (Shift V), and what it is
  filtered by behind another (F): the bar itself has no words but the page's
  name and the layouts. A list that is filtered can be saved as a view from the
  line of its filters.
- Projects in a list have their state, target and lead as symbols that open
  their lists, as an issue's row has; the rest of the row opens the project.
  Triage's four answers are symbols, in the row and on the issue's page, where
  a phone has them. My issues shows only the groups that hold something.
- An issue that waits for an open one has a red bar sign in its row and on its
  card. M relates the issue at hand (blocks, blocked by, related, duplicates,
  follows, sub-issue of) and Shift P gives it a parent, in a list too.
- A board's columns reach the window's end, and each has a + for a new issue in
  it; a Triage column with nothing in it is left out, as in the list.
- My issues has three lists over every team: assigned to me, created by me and
  those I am subscribed to, each of open issues.
- A list's layout, grouping, lanes, order, filter and hidden symbols are
  remembered per person and place, on every device of theirs, and stored as
  they are chosen; nothing waits for it. Each is kept among
  the person's own views, under `shape:<place>`, as a view with no team, so an
  app that does not know of it keeps it: the later choice wins, 500 places at
  most. A saved view stays as it was saved.
  Fields of that file an app does not know are kept as they are.
- What is begun and not sent (a new issue with its properties, a comment, an
  answer, an update) is there again after a lock or a restart, and on the
  person's other devices. It is stored a second after the last key, and at
  once when the app is locked, closed or put away. In the person's own file,
  field `drafts`: what it is for -> `[when, the words]`, the words none once it
  is sent or discarded. The later of two stands, also where one text was
  written on two devices at once. At most 200 entries and 200,000 bytes; the
  oldest go first.
- A thread is resolved by whoever may comment, and folds to one line that says
  by whom; opened again by a press or by an answer. Field `resolved` of the
  comment that began it: true or false. An app that does not know it shows the
  thread as open.
- Remind me (Shift H) tells the person of an issue again at a time they choose,
  in the inbox and as a pop-up, whatever they chose for due dates. It is told
  while the app is unlocked, and else once it is opened. In the person's own
  file, field `reminders`: the issue -> `[when it was chosen, the time]`, no
  time once it is taken back; at most 200. Its note is of the kind `due`, which
  every app can read, and the same one on each of their devices.
- An issue has one row in the inbox, by the newest said of it, with how many
  there are and the symbol of its status; reading, snoozing and archiving the row
  is for all of them, and the counts are of rows.
- The inbox is filtered as a list is (F, the same menu and words), by what was
  said (`type`), status, project and team; the filter is kept as a list's is.
  What a press does to a row, or to all, is done to what the filter shows. Its
  Display puts the unread first (one read there keeps its place until the inbox
  is left) and shows what is snoozed, under its own head, with a way back.
- The inbox stands beside the issue opened from it (a window under 1000px and
  a phone show one at a time). J and K go on through its issues, each once; one
  that is opened is read. U, H and Backspace mark unread, snooze and archive
  all that is said of the open issue, and the next opens; archiving has Undo.
- Descriptions, comments, updates and a new issue's text are written in the
  editor every app shares (app.md, The editor): "/" commands, headings,
  checklists, tables, and an address is a link by itself. What is stored stays
  plain Markdown. A description is one text, written where it stands and saved
  when it is left, or before the page is drawn anew, locked or closed.
- Mentions are `@account` in plain text descriptions and comments until
  Pages' mention atoms replace them. "@" offers the team's people while
  an issue's text or a comment is written, and a comment shows who is named by
  their name.
- An answer names the comment that began its thread (`to` in the comment's
  `created` value) and stands under it; one to a comment that is not there
  stands by itself, as every answer does in a version that does not know `to`.
- A project update's id is made from who posted it and a nonce in it, so nobody
  else's write says it is theirs; one posted before that is whose it was first.
  A change of it is a field of its own, `edited` (`{health, text}`), and
  deleting it is `deleted`: who posted it writes the first, they and whoever
  manages the team the second. An answer is a comment whose `created` names
  `update` where others name `issue`. A version that knows none of these shows
  the update as it was posted, and keeps the rest.
- A reaction is the field `react:<account>` of the comment, an answer to a
  project update too, or of the update itself: a list of emoji, up to 20. It counts only where that account wrote it, by a device of its own. A
  version that does not know it keeps the change and shows nothing.
- A picture pasted into a text, or chosen after "/", is an ordinary Markdown
  picture whose address is its name in storage,
  `.commonty/projects/<team>/f/<random>`: PNG, JPEG, GIF or WebP, up to 20 MB.
  It is kept as a page's files are (`app/device/src/kept.rs`): sealed on the
  device's disk at once, in storage behind that. A version that does not draw
  it shows its name. A picture on the web is not fetched.
- A project's updates reach its lead unless they unfollow, and whoever
  follows it. An answer to one reaches them, who posted it, who answered it and
  whoever it names.
- The "dates moved" kind is in the settings; scheduling (the extras' pull
  request) makes those notifications.
- The personal file is a versioned JSON form (On the app's saves). Two devices make the same note with
  the same id, so merged files keep one.
- Not built: sealing preview notes to the preview key, their tags, quiet
  follows and wakes by tag (feed.md).
- Projects' settings are a page of the app, not a tab of Commonty's
  Settings: For me (notifications, also under You), and each team's, its
  Git steps among them.
  Links on an issue and a project are chips with one Link button that asks
  what to link (David's mockup, 2026-12-20).

## New libraries for approval

None beyond what Pages asks for (`loro`, pages.md, New libraries for
approval), which Projects shares.

- No Gantt, chart, search, CSV, date-arithmetic or filter-parser library:
  ours. Calendar dates are our own small civil-date arithmetic (days since
  1970-01-01), with no time zone.
- HTTP for imports uses the client already in the tree.

## Open questions

None open from the design. The engine is approved; the Build plan says what
moves onto Pages' crates when they land.
