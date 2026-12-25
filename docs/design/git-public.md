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
   the first places. Below them, the most starred, once anything has a star.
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
- A visitor makes a box work without end: archives and blames are few at
  once, per visitor too, and blame has a time limit and a size limit.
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

## Who may take part

Decided by David 2026-12-24: the owner sets it per repository, for each way
in on its own.

| Way in | Levels | Default (public) |
| --- | --- | --- |
| Open issues | Off · People of this repository · Commonty members · Anyone | Commonty members |
| Comment on issues | the same | Commonty members |
| Open pull requests | the same | Commonty members |
| Comment on and review pull requests | the same | Commonty members |
| React | the same, without Anyone | Commonty members |

A private repository keeps its own rule: those with Comment on it.

The setting is a record signed by someone with Manage. It is enforced twice:
a box takes nothing in that it does not allow, and every reader leaves out
what it does not allow. It also names the last number given when it was
written, so an issue or pull request opened after it is refused by every
reader by its number, which the counter signs. A comment has no such number:
a reader goes by the time in it, which its writer picks. So a writer who
backdates a comment, **together with** a box that takes it, can still get it
shown; the owner can delete it.

A rule stops what comes later and takes away nothing that was here. Off holds
for the owner too; closing or correcting one's own issue is always allowed.
What a box turned away stays in its writer's space, so it comes in when the
owner opens that way again. A clock ten minutes ahead loses nothing.

An app or box from before this knows only "everyone" or "no one". When any
way is narrower than Commonty members, the app also writes that old setting
as "no one", so an older one is stricter, never looser.

## Anyone, without an account (proposed, not built)

The ways it could be done:

1. **A key made in the browser, and a queue the owner approves**
   (recommended). The page makes a signing key on the first thing sent and
   keeps it in that browser. What is written is signed with it and goes to a
   queue only the owner's app reads. Approving wraps the visitor's signed
   words in a record of the owner's; only then does anyone else see them.
   Cost: the queue and its limits on the box, one record kind, a page in the
   app. Abuse stays in the queue.
2. **A guest account** (accounts.md's guest kind). Better for someone who
   returns; but it is a sign-up, which is what "without an account" avoids,
   and usernames would be taken by the thousand.
3. **By mail**, as a mailing list does. No page needed; but spam, forged
   senders and a visitor's address in our hands.

How the first works:

- **Name.** A visitor may type a name. It is shown as `"Ann" · no account`,
  grey, with no avatar and no link, never as a member. A typed name that is a
  member's username is refused. The same browser shows the same short key, so
  a conversation can be followed.
- **Words in someone's mouth.** The owner's app and every reader check the
  visitor's signature, so a box cannot change what was sent, and nobody else
  can write as that key. A box can make up a visitor of its own; it gets as
  far as the queue. And the page comes from the box: a hostile one could sign
  other words than those typed. No web page can prevent that, so it is said
  here and the visitor sees the sent text again at its own address.
- **A pull request** is a patch, uploaded or pasted (`git format-patch`), at
  most 1 MB. The owner's app applies it on their device to a branch
  `refs/pull/<n>/head`; the box runs nothing of it. A public clone address
  comes later: the owner's device would fetch from a stranger's server, which
  learns its address, so it needs the owner's yes each time.
- **Limits.** Per visitor 3 an hour and 10 a day, counted in memory by
  network address and never written down; per repository 20 a day and 100
  waiting, then the form says it is full. About a second of the visitor's
  processor per item. No captcha service.
- **The queue.** Approve, decline, or block. A block names the key, which a
  new browser gets around; the real stops are the queue, the limits and
  turning Anyone off. What is not answered in 30 days is deleted.
- **CI** never runs for it until the owner allows that very run, of that very
  commit. A new version asks again.
- **Law and abuse.** Nothing a stranger wrote is public before the owner
  approves it. Every item shown has a Report link, and the operator can take
  it down. The form says before sending that it becomes public and that
  copies cannot be called back. Whether the terms need a paragraph for this
  (notice and takedown, illegal content, minors) needs a lawyer, not us.
- **What the owner is told** when choosing Anyone: "People without an account
  can write here. You approve each one before others see it."


## Stars

- A star is one more register, per member and repository, signed by the
  member's device, as a reaction is: on or off. Two devices or ten boxes make
  it one star. Taking it back is the same register written again. A member
  changes one repository's star at most 100 times; the last is kept for
  taking it back.
- Star records travel in batches of their own, which a box serves together
  and apart from issues. Reading an issue never fetches them, and an app from
  before stars does not see them. The app counts those it checked itself.
- The count is what the box folded. A box cannot invent a star: a reader sees
  no signed record for it. It can leave some out, and a reader notices only
  by comparing boxes, or when the missing star is their own: the app reads
  that from the member's own space and knows the site lacks it. A box can also
  go on showing a star taken back if it hides the newer record.
- The number of accounts is the real limit on made-up stars: someone with
  many accounts has many stars. That cannot be promised away.
- Where it is given it says "Stars are public". A private repository's stars
  are kept under its keys, for its readers.
- A member can hide the list on their profile. That hides the list, not the
  stars: each repository still counts them and its records name who gave
  them, so the setting says so. The star itself says whether it is listed.
- The owner may be told of a star; off by default. Watch stays apart.
- A star needs the repository's id, which its owner's app gives it when it
  goes public or is next refreshed.
