# Git for the public

The mock-up is [mockups/git-public.html](mockups/git-public.html).

`git.commonty.org` for people who may have no account: what they find, how
they take part, and what protects them and the owners. The rest of Git is
[git.md](git.md).

## The front page

The page at `/` is a door, not a list. From top to bottom:

1. What this is, in one sentence, and the search.
2. Three ways on: clone a repository, take part, get the app. Each says how
   in one or two lines, on the page.
3. A small choice: six repositories changed lately, the topics in use, and
   members with public repositories. One member has at most two of the six, and
   a repository whose time lies in the future comes last, so nobody can hold
   the first places.
4. One link to every public repository, which is the search with no words
   (`/search`), sorted and paged.

With no public repository yet, part 3 says so and the rest stands. With
thousands, the page asks for one small answer (`/api/v1/home`), whose size
does not grow with their number.

## A repository's page

Clone stands on the page: the HTTPS address, a copy button, the whole
command, and zip and tar.gz downloads. Tabs: Code, Issues, Pull requests,
Commits, Branches, Tags, Releases, Packages, Runs, Contributors.

Every action a visitor sees works there, or says in one line what it needs
and has a button for the next step. Writing needs the app, so "New issue",
"Comment", "New pull request" and "Fork" open a panel: this needs the app
with a Commonty account, how to find this repository in it, and where to get
it.

## What a visitor finds

| For | At |
| --- | --- |
| Clone, fetch, LFS, with stock git | `/<owner>/<repo>.git`; in a browser that is the repository's page |
| Code, search, commits, branches, tags, blame, contributors, runs | pages of their own |
| Issues and pull requests, with comments, reviews, checks and the diff | read there, written in the app |
| zip and tar.gz of any branch, tag or served commit | `/<owner>/<repo>/archive/<ref>.zip` |
| Atom feeds | `commits.atom` and `releases.atom` under the repository |
| Titles and link previews | each address its own, written by the box |
| robots.txt, sitemap.xml | made from the same list as the front page |
| An address with nothing behind it | 404, and the page says so |
| A push over HTTPS | refused in git's own output, which says where to push |

A README's pictures are shown when they are files of the repository. A
picture from elsewhere is a link, so opening a page tells no other site of
the visitor. The page follows the device's light or dark setting.

The shared screens are the app's (`app/web/screens/git`); what only the site
has is `app/site/public.js`.

## How the list is made, and what a hostile box can do

Boxes are not trusted. Each box makes its list from what others signed:

- whose a username is: the names log, checked whole;
- that a repository exists, its name, description, topics and that it is
  public: the repository's record, signed by a device of its owner;
- when it changed: its newest signed tip record.

So against a reader that checks (the app):

- **Invent or impersonate**: not possible. The app takes the owner's key from
  the names log, never from the box, and checks the record under it.
- **Hide**: possible for one box, and seen by comparing. A box can always
  answer less. The controller sends a visitor to one ready box of several;
  an owner's app that finds its own public repository missing can say so.
  Not built: a signed count of an owner's public repositories, which would
  let any reader notice one missing.
- **Show an older state**: possible for a box that withholds; git.md, Decided
  (Rollback) says what the app does.

Against a **browser** none of this holds: the page itself comes from the box
(through Cloudflare), so a hostile box can show a visitor anything, in any
web page anywhere. We do not claim otherwise. What it cannot do is make a
clone's signed tips check out in the app.

The list never holds a private repository: the box holds no private name it
could read. An address of a private, deleted or never-made repository gets
the same 404, word for word.

## Threats, each with its test

`core/git/box/tests/public.rs` unless said.

- A private repository's name shows in the front page, sitemap, feeds, a
  profile or a title after it goes private.
- A description, topic, branch or username breaks out of the page's title or
  preview tags and becomes markup.
- An SVG or HTML file of a repository runs script on this origin.
- An archive, blame or picture is asked for a commit no branch or tag
  reaches (a leaked secret after a force-push).
- A visitor makes a box work without end: archives, blames and counts of
  contributors are few at once, per visitor too, and blame has a time limit
  and a size limit.
- What the owner hid, a comment or an issue, is sent to a visitor.
- An issue is opened with a number the counter never gave: not shown
  (`a_number_nobody_gave_is_not_shown`).

## Speed

- Nothing that names a repository is kept by a cache in front. A purge at the
  edge cannot be proved to have reached every place, and a private repository
  still shown for a minute is worse than 100 ms. Those answers carry
  `no-cache` or `no-store`.
- The page's own files are kept: they are served under an address holding
  their hash (`/_/v-<hash>/`), for a year, by browser and edge. The modules
  are named in the page's head, so they load side by side.
- The box answers `/api/v1/home` from memory.
- A clone is nearly all wire. Of a made-up repository like the slowest one
  (8,662 files, one pack of 555 MB), the newest commit alone is 229 MB: git
  makes that answer in 1.5 s on a 4-core machine, and it takes about 45 s at
  the 5 MB/s measured from outside. Keeping such an answer ready would save
  the 1.5 s and hold a second copy for every branch, so none is kept. The box
  keeps each repository as one pack with a bitmap (41 packs, one for each
  push, take 4.9 s and 16 s of processor), and looks for no new differences
  while answering (2.4 s of processor become 1.1 s, the same bytes).
- What would shorten the wire is a copy at the edge, which the first rule
  here excludes. A visitor who wants the history without its old files asks
  for that: `git clone --filter=blob:none`.
