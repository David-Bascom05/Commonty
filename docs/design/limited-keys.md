# Limited keys

One system for what a program may do, for every service of Commonty. Asked
for by David with buckets (buckets.md) and Git (git.md), 2026-12-22.

## How this fits the access we have

The access record (accounts.md, Access) stays the only authority: who has
which rung where. A limited key never adds to it. It acts for its maker and
only narrows: every check asks `access::allows` for the maker as they stand
now, then the key's own limits.

| Where they meet | What happens |
| --- | --- |
| Rungs (Read, Comment, Write, Manage, Owner) | Each action names the rung its maker must hold. No rung is added. |
| Places (everything, a service, a thing) | A key names things. Parts of a thing (part of a folder, some branches) are the key's limit, never a place in the record. |
| Grants and teams | A key is not a grant. A grant gives a person; a key lends part of what that person already has to a program. |
| Removed, left, rung lowered, record closed | Checked at every request, so the key stops with the maker, with nothing done to the key. |
| Account closed or banned | The checker takes no maker who is not a member now. |
| Key sets (decryption) | A key never carries one to a program or a box. Whoever decrypts for it is named below. |
| Organisation settings | A space says whether members may use keys on its things (off to start), sees the keys that reach them and switches them off. Keys are the member's, not the space's. |
| "Computers and sites are limited devices with granted access" (compute.md) | The same thing: a computer or site's access **is** a limited key, used by proof with the computer's own key pair. There are two ideas, grants (people) and limited keys (programs, computers, sites), not three. |
| Developer settings (agent.md, cli.md Levels) | The same system, with a second way to know a program. |
| Guests (accounts.md) | Unchanged: a guest is a person with an account and grants. |

| Action | Rung the maker needs |
| --- | --- |
| list, read, fetch | Read |
| comment or review, edit or close a pull request or issue, approve, open a pull request | Comment |
| add, overwrite, delete; create, push, force-push or delete a branch; merge (queueing is merging); set a check on a commit | Write |

No action needs Manage or Owner, so no key shares, changes settings, or
deletes a bucket or repository. Setting a check and approving count as risky:
either can unblock a merge.

## Two ways to know a program

- **On this computer:** by its file and bytes, through the unlocked app, with
  no secret (agent.md, Who is asking). This stays and stays preferred. Never
  tell someone to make a key for a local program that can use the app.
- **Anywhere else, or while the app is closed:** by a limited key.

After that it is one thing: services and their parts, the four levels, what
counts as a risky step, last use, Stop, and one list.

A program allowed on this computer that also holds a key gets, by each way
in, what that way allows. The two decisions never read each other, so neither
raises the other. No request of either way can make or change a key: making
keys is an account action, and those are never asked for from outside the app
(agent.md, 6).

## The record

A key is `limited::rules::Grant`. The one edit is taking a thing that is gone
out of it (below):

- its name, when made, when it ends (30 days unless chosen; 366 at most;
  never "never");
- what it reaches: `service`, thing, and patterns of parts (a whole name, or
  a start followed by `*`);
- its actions, by id (`bucket.read`, `repo.push`);
- its level (cli.md, Levels): Ask every time; Allow reads only; Allow, ask
  before risky steps (the start); Allow everything; and whether "ask" means
  refuse instead. A thing it reaches may have a level of its own
  (`Reach::level`), as one key may reach a bucket, which asks before it
  deletes, and a repository, where nobody could be asked. It is left out when
  the key's own holds, so a key without one is stored as before. It is never
  less careful than the key's, which is the most careful of all its things: a
  record that says otherwise is refused. Of several entries that match, the
  most careful counts;
- optionally the client addresses it works from, and how much its writes may
  hold at once (0 stores nothing).

An action or service a build does not know is refused, never ignored.

The member's list (`limited::list::KeyList`) is the only place keys are made,
cancelled and replaced, each change one higher in number. Replace is one
press: the old key stops, a new id and secret have the same powers for as
long again.

A thing that is gone (a bucket removed) is taken out of every key
(`Change::Unreach`): a key for nothing else goes, any other keeps the rest as
it was. Things are named by random ids, so one made later under the same name
is never in an old key. A build that does not know a field of the list refuses
the whole list, and every key in it, until it is updated: it never reads a key
as wider than it is.

## Using a key

- **A plain secret**, for programs that know a password or an S3 key pair.
  The id is `CMTY` and 16 characters; the secret `cmty_sk_` and 46, the last
  six a checksum, so scanners find it (`.gitleaks.toml`). Shown once. S3's
  signature version 4 needs the verifier to hold the secret, so the list
  keeps it sealed to each checker and to nobody else; no one can read it
  back to show it.
- **A proof by a key pair** (`limited::proof`), for our own programs: the
  list holds the public half; each request is signed for one checker, once,
  within a minute. No secret is sent or kept.

## Who checks, and what each learns

Boxes are untrusted; Cloudflare is untrusted and stores no address.

| Checker | Takes | Learns | Address limit |
| --- | --- | --- | --- |
| The member's computer (the app) | secret or proof | everything, as now | refused: it sees no remote client |
| A box the member owns and switched on for the thing | secret or proof | the key's record, its secret, what it asks, the client's address, and the plaintext of that thing | yes |
| Any box | proof only | the key id, its public half, what it asks, the address; no plaintext | yes |
| A Cloudflare Worker | proof only | the key id, what it asks; stores no address | refused |

A box the member does not own never gets a secret or a decryption key.

A checker acts on the list only while a head (number and digest) it asked the
users Worker for in the last 10 seconds names it. So a cancel reaches every
checker within 10 seconds, and a checker that cannot ask refuses every key.
The Worker learns that an account has a key list, its number and a digest.
As with access records, it is trusted to order: one that lies can hold a
cancel back from a box by replaying the last head it signed.

## Asking

A local program asks in the app's window. A key's holder may be where nobody
is: the question goes to the member's own devices and waits
(`limited::asks::Queue`, up to 24 hours, silence means no), with the same
limits on how often one asker may ask. The AI design's queued asks
(ai.md, branch ai-design) use this one queue. A key may be set to refuse
instead.

## What a cancelled key's holder may still have seen

Everything it read while it worked: the objects and names it fetched or
listed, and the clones it made. Cancelling stops the next request. It takes
nothing back, and the key never held a key set that would open anything else.

## A shared space

`limited::space::SpaceKeys`: a manager turns keys on for the space (off to
start); a member registers a key there only with the rungs its actions need;
managers see whose it is, what it may do and when it ends, and switch it off
for good. They never see its secret or what else it reaches.

## Threats, and what meets them

| Threat | Met by | Test (core/accounts/limited/tests unless named) |
| --- | --- | --- |
| A stolen key | narrow, short, cancel within 10 s, replace in one press, recognisable | `a_checker_acts_only_on_the_list_a_fresh_head_names`, `secrets_and_ids_are_recognisable...` |
| A key that does more than its maker | the access rules asked first | `a_key_is_never_more_than_its_maker_is_now`; Lean `key_within_maker`, `maker_cannot_widen` |
| A removed member's key still working | same check at every request | same test; `maker_gone` |
| A key widened or making others | no change edits a key; no such action exists | `no_change_widens_a_key`, `nothing_of_the_account_can_be_named_by_a_key` |
| A service that forgets to check | its functions take a `Permit`; unserved until it passes the kit | `tests/conformance.rs`, `.github/tests/test_limited_keys.py` |
| A replayed proof, or one taken to another box | signed for one checker, one request, once | `a_proof_works_once_at_one_checker_for_one_request` |
| Filling someone's storage | the key's byte limit | `a_key_stores_no_more_than_its_limit` |
| A program flooding the person with questions | the agent's asking limits | `app/agent` `asking_is_limited` |
| Keys made in a space behind its managers | off to start, registered, switchable | `a_space_sees_its_members_keys_and_switches_them_off` |

Lean: `proofs/model/Accounts/Limited.lean`, on `Accounts.Access`.

## Adding a service

One block in `core/accounts/limited/src/services.rs`, for example Music:

```rust
service! {
    Music = "music", thing "library", access None,
    places [Device, OwnBox], served true,
    {
        Play = "play", "Play", Read, Part, writes false, stores false, risky false;
        Playlists = "playlists", "Change playlists", Write, Part, writes true, stores true, risky false;
    }
}
```

add `Music::SERVICE` to `ALL`, make the service's own functions take
`check::Permit<Music>`, and run its real handler through
`testing::conformance::<Music>`. Making, showing, checking, ending,
cancelling, asking, last use and the proofs need nothing more. A service is
refused at every check until `served` is true, and `.github/tests/test_limited_keys.py` fails
if it is true with no conformance test. Do not make another kind of key.

## Places that have or plan their own key

Surveyed 2026-12-22 across the branches.

| Place | Today | Moves over | When, and what stops it |
| --- | --- | --- | --- |
| CLI and agents on this computer (main) | known by file; per-service levels | Shares levels and asking limits now; the list next | Stays known by file. |
| Commonty AI endpoint, per-app `ck-` keys (ai-design) | hash kept, app checks | yes, service `ai` | After ai-design lands: its keys keep working until replaced. Its daily cap needs a per-key counter here. |
| AI cloud agent VM, allowance tokens (ai-design, planned) | planned device key with grants | yes | Build on this; queued asks are this queue. |
| Music Subsonic password and API key (music-subsonic) | per device, plain file | API key yes; password partly | Subsonic's token login is MD5 of password and salt, so the server must hold the password itself: a sealed secret a checker opens, as for S3. After music merges. |
| Passwords' loopback server (passwords-7) | URL secret, then PIN | no | Bitwarden clients have nowhere to put a key; it opens the whole vault and must keep needing the PIN. |
| Computers and sites (compute.md, planned) | "limited devices" | yes, by proof | Build on this. |
| TVs (tv.md) | none | yes, by proof | The box's side is built; letting one in is not. |
| Buckets (buckets.md) | none | yes | With buckets. |
| Git push by agents (git-host-gaps) | device keys only | yes, service `repo` | With that work. |
| CI job token, OIDC grants (ci.md) | one job, signed by the owner's device, checked by the Worker | no | Already narrower than a key and ends with its job; OIDC's form is the clouds'. |
| CI secrets, provider keys, game tokens, RCON | other services' secrets | no | Not keys to Commonty. |
| CI brokers (compute.md, ci.md) | planned | no | They hold third parties' credentials, not ours. |
| Dictation, Monty | none of their own | nothing to do | Monty's actions are the agent's requests. |
| Guest links (games.md) | a person's way in | no | A guest is an account, not a program. |
| Share links, preview passwords (photos.md, pages, compute.md) | a key after `#` | no | For people reading, and the key decrypts: not a permission to ask a checker. |
| Webhooks, calendar and contacts clients | none yet | yes | Build on this; CalDAV passwords are plain secrets. |

## What changes for someone who uses Developer settings

Nothing now: remembered programs, their levels, Stop and the questions are as
before, and the agent's tests pass unchanged. Keys have their
own page, Settings, API keys: what each reaches, what it may do, when it was
last used and when it ends, New key, Replace and Stop.

## Built and not yet

Built (`core/accounts/limited`): the record and its checks, the levels and
asking limits (the agent uses them), the queue for asks, secrets and ids,
proofs, the space's switch, the conformance kit, the Lean model.

The users Worker orders each list's head and signs its answers to a fresh
nonce (`/v1/ordered`, `accounts/worker/src/ordered.rs`); the client reads and
verifies them. Public buckets are ordered the same way.

On this computer (`app/git/src/keys.rs`, `app/web/shared/keys/keys.js`): one
command and one form for every service's keys. A key is for buckets,
repositories or both, each with its own actions; the form opens from Settings,
API keys, and from a bucket or a repository with that thing chosen. Rights are
chosen once for all of a key's buckets and once for all its repositories. The
byte limit is the key's, the largest any of its parts asks for: a bucket's
10 GiB; Git holds each push, release and package to its own 2 GiB besides.

Not yet, each needed before any service is served elsewhere: queued asks; sealing secrets to checkers; making and cancelling
in the CLI; moving the agent's
Allow and Deny state itself into the shared crate. `Bucket` and
`Repository` are served, on this computer alone (buckets.md, git.md). `Tv` has
`served` true for the box's handler (tv.md), though no TV can be let in yet.

Open for David: compute.md allows a secret "on other hardware" for attested
boxes. A granted Files folder there would put its key set on a box the member
does not own, which no limited key does.
