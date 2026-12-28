# Secrets for what runs while you are away

Status: decided by David in conversation, 2026-12-26. Not built. For builds
([ci.md](ci.md), Runs on the box) first, later for hosted sites. What a person
uses inside the app (Passwords, files, mail) has no part in this and stays
encrypted until their device.

**The rule.** At rest, no one place can read a secret: not the box alone, not
Cloudflare alone. A secret is only whole for one call of one run. Logins to a
cloud by OIDC are the one exception (What an attacker gets).

## Two halves

The device encrypts the value with a new random key, together with its rule
(below), so neither can be exchanged without the other.

| Who | Holds | Can do with it alone |
| --- | --- | --- |
| The member's devices | the value, in their private storage, as now | everything |
| The controller Worker | the encrypted value and its rule, signed by a device; the schedule | nothing: it has no key |
| The box | the key, sealed in the run's pack | nothing: it has no encrypted value |
| The build | a placeholder, a new random word for each job | nothing |

A changed secret gets a new key. The device then replaces the encrypted value
at the Worker and leaves its standing packs again.

## The rule of a secret

Set in the form where the secret is saved, with the common sites filled in by
name (npm, Docker Hub, PyPI, crates.io, GitHub, AWS):

- **where it belongs**: host names, whole, HTTPS only;
- **the exact place it goes**, one of:
  - one header by its name, with what stands before the value (`Bearer`), or
    the password of a Basic login;
  - one field by its name, of a form or of JSON, together with the one method
    and address (host and path) that takes it;
- **or another use**: to sign, to log in by SSH, to get a short-lived pass, or
  **as text**;
- **who may have it**: repository, environment, branches, workflows, as now;
- **as text in scheduled runs**: off, until the owner allows it for that
  secret.

## One run

1. **Job list.** The device whose push or tap starts the run signs, with it, the
   list of its jobs that use secrets (The job list, below). It is part of the
   run's warrant ([ci.md](ci.md)). A job gets the secrets its text names and no
   others. An outsider's run has no list ("Someone else's pull request", below).
2. **Pass.** When a job on the list starts, the box shows the Worker the list and
   what allows this attempt (Attempts, below). The Worker checks both, and who
   signed them (Who still counts, below), and opens a pass: this box, this job,
   this attempt, these secrets, until the job's time limit. One pass for each
   listed job and run, and nothing else: what is not on a signed list gets none.
3. **Call.** The build calls the site with the placeholder. The door (below)
   hands the call to the Worker with the key. The Worker checks the pass and the
   rule, joins the two halves in memory, puts the value in its one place, calls
   the site and hands back the answer. It then forgets key and value; neither is
   ever written or logged. It follows no redirect.
4. **End.** The box ends the pass with the job. A Worker instance may keep a
   pass it checked for 60 seconds, so an ended one is dead within a minute.

**A placeholder anywhere else ends the call.** A build could otherwise post it to
an allowed site under a login of its own, say as the text of a note, and read
the value there. The Worker reads the whole request (its address, every header,
a body up to 1 MB) and refuses it when the placeholder, in any form listed next,
stands anywhere but in the rule's place, or there more than once.

**The value is taken out of the whole answer**, headers and body, before the box
gets any of it: as it is, and in Base64, hex, URL and JSON form. The Worker asks
the site for an answer that is not compressed or in parts, and refuses one it
cannot read. An answer over 1 MB is refused too, and the job says why: larger
ones need a short-lived pass, a signed request or the secret as text.

## The job list

One entry for each job of the run that names a secret: **repository, commit,
workflow, job, environment**, and the numbers of its secrets. The whole list has
the run's number and an end, 7 days on, and is signed by the device that makes
the push, whoever's it is: the owner's or another member's. The box makes no
entry and changes none.

- **The run's number** is 128 random bits, drawn by the device as it makes the
  list, so two devices never pick the same one and neither asks the other. It is
  not the `github.run_id` a workflow reads, which is made from the time.
- **A matrix** has an entry for each of its legs. Legs, or an environment, that
  only an earlier job's output decides are not known at the push, so they are
  not listed: such a job gets no secret, and fails at once and says so.
- **A job with an `if:`** is listed whatever the condition will say. An entry
  that is not used ends with the list.
- **A `workflow_run`** that may follow has entries of its own, with its own
  commit and workflow, for one run after this one.
- **What the Worker sees** is no name: repository, commit, workflow, job and
  environment are each a keyed hash, with a key the devices and the box have.
  Secrets are the random numbers they have there already.
- **The box checks the list too.** It works out the plan by itself, and a job
  starts with secrets only when plan and list agree on all five. So a member's
  false list is stopped by the box, and a box's invented job by the list.
- **It costs no call.** The box shows it with each pass it asks for; the Worker
  keeps which entries were used.

**The second fence** is a cap: 50 passes for each push, whatever its list says,
counted by the Worker with the run and the ones that follow from it. The device
knows at the push when there are more. The push goes through, and the jobs past
the fiftieth fail at once and say why. An order to run again counts on its own,
50 as well.

## Attempts

An attempt that uses secrets is never the box's own idea. It needs one of:

- its entry in the run's job list, for the first attempt;
- a device's signed order to run again, or to move the run to another box. The
  order names the run, the box and the attempt's number, and has a job list of
  its own: the entries that may have a pass again;
- a turn of the schedule, which is one attempt, with the schedule's job list
  (Schedules, below).

The Worker writes down each attempt of a job when it opens its pass, and keeps
it until the warrant ends: 7 days for an event, and for a schedule the newest
turn given. The same attempt never gets a second pass, and a lower number than
the last none at all. A box that restarted in the middle of such a job fails it;
running it again is a new order. Jobs without secrets the box may try again by
itself.

## Who still counts

At every pass the Worker checks, in the names log it already replays, that the
device that signed the warrant, the order or the schedule is a device of that
account now, and that the box is one of that owner's now. A call goes only to a
pass so checked at most 60 seconds before.

| Removed | What happens |
| --- | --- |
| A device | its warrants, orders and schedules open nothing more. A number it signed counts for nothing, however high, so it cannot keep a newer schedule out: the newest is the highest number among those of current devices. The device that removes it leaves the schedule and the standing packs again |
| A box | its passes end. The device that removes it gives every secret whose key that box ever had a new key, replaces the encrypted values, and leaves the packs of the other boxes again. Secrets it was given as text are listed to be changed at their site |
| A member with Write | their runs open nothing more, and packs of theirs not yet started are dropped. Keys stay: they never had one. Secrets their runs were given as text are listed to be changed at their site |

**When another member pushes**, the pack is made in two parts, so that neither
their device nor their word reaches a secret:

- **The owner's grant**, in the standing pack on the box and by its number at the
  Worker: who may push, to which branches, what their runs may write, which
  secrets those may use, with the keys.
- **The member's part**, sealed to the owner's box and signed by their device:
  the source, the workflows, the signed record of the branch's move, and the job
  list of this push.

The box takes the branch from that record, checks it by the branch protection in
the grant, and works out the plan itself by the proved rules (Who may trigger).
The grant and the member's part together are the warrant. The Worker checks that
the grant is the newest, that the member is in it, that the device that signed the
list is the member's now, and that the grant gives the member each secret an
entry names. The grant alone opens no pass: without a list signed for that push
the box gets nothing. Removing the member leaves a new grant without them.

## Someone else's pull request

A run is an **outsider's** when its pull request is (Who may trigger), and so is
every run that follows from one: a `workflow_run` after it, and one after that,
however many. The warrant says so, and it is never taken back on the way. Such a
run gets no secret, no turn, no cloud login, and writes nothing but its result,
also where its workflow is the default branch's own and an owner approved it.
On GitHub a `workflow_run` there does have the secrets.

Files do not carry it round either: an artifact or cache an outsider's run made
is marked with it, and a job with secrets, a cloud login or more to write than
its result cannot load one, by whatever run or number it asks.

**The door** is a small program on the box, outside the job's VM, one for each
job under a user of its own. Only the sites of the job's secrets lead to it;
every other call goes out as now. It answers with a certificate made for that
job, which only that VM trusts. Steps are root in their VM, so nothing of the
door or the key is inside it.

**Only a call that holds a placeholder goes through the Worker.** Any other call
to the same site the door makes itself, straight from the box, and checks the
site's own certificate. So Cloudflare has no hand in what a build downloads
without a secret.

| Use | What the Worker does | What the box gets |
| --- | --- | --- |
| One header or one field | puts the value in its one place | the answer, without the value |
| Short-lived pass (image registries) | logs in for the job | the site's own pass; the large files then go straight from the box |
| Signed requests (AWS and S3) | signs this one request | the signature; the file goes straight from the box |
| Signing | signs the digest it is given | the signature |
| SSH | signs the login only for the server keys in the rule | the signature; the connection is the box's own |
| As text | hands out the encrypted value for the pass | the value, opened in the job's VM. Cloudflare never sees it |

SSH: a login that names the server's key in what is signed (OpenSSH since 8.9)
can be held to that server. One that does not is refused, unless the owner
allows it for that key.

**As text** is for scripts that must read the value. A run a person started may
have it. A scheduled run that names one without the owner's leave fails at once
and says which secret and where to allow it. Secrets saved before this have no
site yet, so they count as text until the owner names one.

**No secret at all** is the first choice:

- the member's own repository, its releases and packages: the box writes them
  under the run's warrant;
- a cloud that takes short-lived logins (OIDC: AWS, Google Cloud, Azure, Vault):
  the pass lets the job ask for its token. npm, PyPI and crates.io take such
  logins from a few named services only, so those need a secret. Cloudflare
  alone can make such a login (What an attacker gets).

## Schedules

The Worker keeps the schedule. The owner's device leaves it there, signed, when
the default branch's scheduled workflows or their secrets change; among those
signed by devices of the account now, the highest number counts. The box looks at
its own clock and asks for the turn of a minute that came due. The Worker gives
each turn once, to one box, and only for a minute on the schedule. A run that
names no secret takes its turn the same way.

**Its job list** comes from the owner's signature on the workflow, at the commit
the owner's device last approved: the schedule names that commit, and for each
cron line the entries of its jobs. A turn opens one pass for each of them.

Another member's push to the default branch approves nothing. Until a device of
the owner has checked the new commit by the branch protection and signed the
schedule again, which it does by itself when it opens, a scheduled run that names
a secret runs the approved commit, its workflow and its source. One that names
none runs the newest.

## One place to save them

One page in Settings and one form, opened also from Git and Sites. It has two
lists: keys that let programs into Commonty (#1454) and secrets that builds use
elsewhere. Nothing shows a saved value again. The store is the one there is
(`core/git/remote/src/secrets.rs`): #1175 keeps a site's secrets in a folder of
its own, beside the environments' folder main has by now, and moves to that one.

## When something is away

| Away | What happens |
| --- | --- |
| The Worker, before a job | a job that names a secret waits, a day at most, and says so; other jobs run |
| The Worker, during a job | the door tries again for five minutes, then the call fails as if the site were down |
| The Worker, at a scheduled minute | the run comes once, late, however many were missed |
| The box | another of the owner's boxes that has the pack takes the turn |
| Every device | nothing stops |

## What an attacker gets

| Who | Gets | Does not get |
| --- | --- | --- |
| A thief with the box's disk, or an old copy of it | keys that open nothing | any value |
| Someone who reads all Cloudflare stores | encrypted values, host names, times | any value |
| **Cloudflare itself, hostile, while a run calls** | **the values that run uses at a site, from then on** | values used as text, and values no run uses |
| **The same, by changing an answer** | **what a call with a secret brings back. A private package fetched that way runs in the build, so false code could too, and take what the build has: its private source, secrets as text** | calls without a placeholder; a package whose hash is in the repository's lock file, which the package manager then refuses |
| **Cloudflare itself, hostile, at any time, by OIDC** | **a login at every cloud that trusts Commonty's issuer, as any repository, with no run and no box** | clouds the member never told to trust the issuer |
| A hostile box of the owner's | use of the job's secrets at their own sites while a pass is open; secrets given as text; for each push, order or turn a device signed, one pass for each job on its list, 50 at most, also to run something else in it | the other values, a pass for a job it invents or for a push nobody made, another site, anything once it is removed |
| A removed device or member | nothing | |
| A step or package in the build | the same use while the job runs; secrets given as text | the other values, any use after the job |
| Someone who may push to an allowed branch | what a build there gets | a secret held to other branches |
| Someone else's pull request, a run that follows it, or a stranger's box | nothing | |
| A hostile box and Cloudflare together | every value whose key that box has | |

The first two lines in bold are the price of the Worker joining the halves. A site
that sends a value back in a form not listed above, or shows it to someone at
another call, also gives it to the build.

**OIDC breaks the main rule, and a second half would not mend it.** The Worker
alone holds the key that signs those logins. But a cloud asks the issuer's own
address which keys are good, and Cloudflare answers there: with half a key, it
would name another key and sign with that. A member who does not want this trust
uses a stored secret for that cloud, and the settings of the repository say it
where cloud logins are turned on.

The Worker learns: the account, the box, host names, sizes and times. It gets
random numbers for repositories and secrets, never names. It stores no address.

## Cost

Cloudflare's free plan, 100 members, twice the room needed
([budget](../internal/cloudflare-budget.md)). Assumed for each member and day:
one scheduled run, two jobs that name secrets, eight calls each.

| A day at 100 members | Worker requests | Object requests |
| --- | --- | --- |
| Turns, passes opened and ended, calls | +2,100 | +2,100 at most |
| Schedules left | +20 | +20 |
| Public runs placed whole (8 calls), not job by job (12) | -400 | -400 |
| The app no longer looks every hour; it asks when it starts a run | -1,580 | -1,580 |
| **Together** | **+140** | **+140** |

From 49.6% to about 49.7% of the day's Worker requests, against the 50% we
allow. This counts on two fixes the budget still lists as open: the
controller's alarm and the boxes' job-take. Without them the day is at 82%
now. Rows written: about 1.7% more, 48% in all, with each attempt kept until its
warrant ends and then deleted. These are estimates.

Caps: 50 passes for a push (The job list), 500 calls for an account and 4,000 for everyone a day. Past them, jobs
that name a secret wait for the next day (00:00 UTC) and say so. A build that
needs more takes the secret as text.

## Before they are switched on

All of this, each checked by a test or a reading that can be shown:

1. The controller's alarm is armed only when there is work: at most 288 a day.
2. A box asks for jobs when told there is one: at most 48 times a day.
3. Both are off the budget test's `PENDING` list, so it counts them as they
   run, not at their targets.
4. The budget test has the lines above, with the rows measured on the
   controller's own code, and 100 members with 40 boxes stay under half of every
   limit.
5. The caps are in the Worker, with their test.
6. Cloudflare's own count of a week with 1 and 2 live agrees with the test.
7. Every box that is to use secrets has the release and the image with the door.
8. The proofs and tests below pass.

Until then a job gets its secrets as today, and a scheduled run on the box that
names one fails and says why.

## Proofs and tests

Proved in Lean on the code that decides (`commonty_ci_core`, as the trigger
rules are):

- a call is allowed only with an open pass of that box, job and attempt, for a
  secret in the warrant and the place in its rule;
- a pass is opened only for an entry of a job list signed by a device that counts
  now, for a box that counts now; an entry opens one pass at most for each run or
  order, and a push, with all that follows from it, 50 at most;
- a removed device's number never decides which schedule or grant is the newest;
- no pass for an outsider's run or any run that follows from one, and none after
  its end;
- a turn is given once, and only for a minute on the newest list;
- text in a scheduled run only with the owner's leave.

Not proved: the encryption, Cloudflare's keeping of it, and that memory is
forgotten.

| Threat | Test (to be written with each part) |
| --- | --- |
| A value at rest at one place | `neither_half_holds_a_value`: every byte stored by box and Worker searched |
| A key or value in a log | `a_call_leaves_nothing_behind` |
| A call to another site, by name, port, redirect or address | `a_secret_goes_to_its_own_site_only` |
| The placeholder posted as text to an allowed site, or in another header, field, address or form | `a_placeholder_out_of_place_ends_the_call` |
| A rule changed on the way | `a_changed_rule_opens_nothing` |
| A pass used by another box, job or attempt, or after the end | `a_pass_is_one_jobs` |
| A box runs an old job again, or numbers an attempt itself | `an_attempt_needs_an_order_or_a_turn`; `a_used_attempt_gets_no_pass`, also after the Worker restarts |
| A box invents a job, a run or a push, or changes an entry | `a_job_not_on_the_list_gets_no_pass`, also with a true grant and another member's true list |
| One entry used twice, or by two boxes at once | `an_entry_opens_one_pass` |
| Two devices start the same workflow at the same moment, and one's run takes the other's passes | `two_devices_number_two_runs` |
| A list with more jobs than the cap, or many follow-up runs | `a_push_opens_fifty_passes_at_most` |
| A member's list names a job or environment the plan does not have, or a secret the grant does not give | `plan_and_list_must_agree`; `a_list_never_widens_the_grant` |
| A scheduled run of a commit the owner's device never signed | `a_turn_runs_the_approved_commit` |
| The Worker learns a name from a list | `a_list_shows_no_name` |
| An old schedule shown again | `an_older_schedule_is_refused` |
| A removed device's warrant, order or schedule, also with the highest number | `a_removed_device_opens_nothing` |
| A removed box with the keys it kept | `a_removed_boxs_keys_open_nothing` |
| A member's pack names a branch it did not move, or comes after they are removed | `a_members_word_is_checked`; `a_removed_member_opens_nothing` |
| Cloudflare changes a download that needs no secret | `only_a_placeholder_goes_through_the_worker` |
| Two boxes at the same minute | `a_turn_is_given_once` |
| The door reached from another job, or the key from inside the VM | `ci-reach`, from inside |
| A signature used at another server | `a_login_is_signed_for_its_server` |
| The site sends the value back: at the start, past 64 KB, across two pieces, in each form listed | `an_answer_does_not_hold_the_value` |
| Someone else's pull request names a secret | `outsider_no_secrets` (Lean, there now) |
| A `workflow_run` after it, or after that, names one or loads its files | `what_follows_an_outsider_gets_no_secret`; `an_outsiders_files_reach_no_secret` |
| Too many calls | the budget test; `past_its_calls_a_job_waits` |
