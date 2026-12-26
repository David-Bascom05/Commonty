# Secrets for what runs while you are away

Status: decided by David in conversation, 2026-12-26. Not built. For builds
([ci.md](ci.md), Runs on the box) first, later for hosted sites. What a person
uses inside the app (Passwords, files, mail) has no part in this and stays
encrypted until their device.

**The rule.** At rest, no one place can read a secret: not the box alone, not
Cloudflare alone. A secret is only whole for one call of one run.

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
- **how it is used**: in a header or the body, to sign, to log in by SSH, to
  get a short-lived pass, or **as text**;
- **who may have it**: repository, environment, branches, workflows, as now;
- **as text in scheduled runs**: off, until the owner allows it for that
  secret.

## One run

1. **Warrant.** The run's warrant ([ci.md](ci.md)), signed by a device, names
   each job's secrets by random numbers. A job gets the ones its text names and
   no others. A pull request from someone else gets none, whoever approved it.
2. **Pass.** When a job that names a secret starts, the box shows the Worker
   the warrant. The Worker opens a pass: this box, this job, this attempt, these
   secrets, until the job's time limit. One pass for each attempt.
3. **Call.** The build calls the site with the placeholder. The door (below)
   hands the call to the Worker with the key. The Worker checks the pass and the
   rule, joins the two halves in memory, puts the value where the placeholder
   was, calls the site and hands back the answer. It then forgets key and value;
   neither is ever written or logged. It follows no redirect. It takes the value
   out of the answer's headers and of the first 64 KB of a text answer.
4. **End.** The box ends the pass with the job. A Worker instance may keep a
   pass it checked for 60 seconds, so an ended one is dead within a minute.

**The door** is a small program on the box, outside the job's VM, one for each
job under a user of its own. Only the sites of the job's secrets lead to it;
every other call goes out as now. It answers with a certificate made for that
job, which only that VM trusts. Steps are root in their VM, so nothing of the
door or the key is inside it.

| Use | What the Worker does | What the box gets |
| --- | --- | --- |
| Header or body | puts the value in (plain, Bearer or Basic; a body up to 1 MB) | the answer |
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
  logins from a few named services only, so those need a secret.

## Schedules

The Worker keeps the schedule. The device leaves it there, signed, when the
default branch's cron lines or their secrets change; a higher number replaces
a lower one. The box looks at its own clock and asks for the turn of a minute
that came due. The Worker gives each turn once, to one box, and only for a
minute on the list. A run that names no secret takes its turn the same way.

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
| A hostile box of the owner's | use of the job's secrets at their own sites while a pass is open; secrets given as text; keys it can use again in a later pass | the other values, a pass at another time, another site |
| A step or package in the build | the same use while the job runs; secrets given as text | the other values, any use after the job |
| Someone who may push to an allowed branch | what a build there gets | a secret held to other branches |
| Someone else's pull request, or a stranger's box | nothing | |
| A hostile box and Cloudflare together | every value whose key that box has | |

The line in bold is the price of the Worker joining the halves. A site that
sends a value back in another form also gives it to the build.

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
now. Rows written: about 1.5% more, 48% in all. These are estimates.

Caps: 500 calls for an account and 4,000 for everyone a day. Past them, jobs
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
  secret in the warrant and a host in its rule;
- no pass for a pull request from someone else, and none after its end;
- a turn is given once, and only for a minute on the newest list;
- text in a scheduled run only with the owner's leave.

Not proved: the encryption, Cloudflare's keeping of it, and that memory is
forgotten.

| Threat | Test (to be written with each part) |
| --- | --- |
| A value at rest at one place | `neither_half_holds_a_value`: every byte stored by box and Worker searched |
| A key or value in a log | `a_call_leaves_nothing_behind` |
| A call to another site, by name, port, redirect or address | `a_secret_goes_to_its_own_site_only` |
| A rule changed on the way | `a_changed_rule_opens_nothing` |
| A pass used by another box, job or attempt, or after the end | `a_pass_is_one_jobs` |
| An old schedule shown again | `an_older_schedule_is_refused` |
| Two boxes at the same minute | `a_turn_is_given_once` |
| The door reached from another job, or the key from inside the VM | `ci-reach`, from inside |
| A signature used at another server | `a_login_is_signed_for_its_server` |
| The site sends the value back | `an_answer_does_not_hold_the_value` |
| Someone else's pull request names a secret | `outsider_no_secrets` (Lean, there now) |
| Too many calls | the budget test; `past_its_calls_a_job_waits` |
