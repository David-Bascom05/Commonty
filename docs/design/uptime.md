# Uptime

Is Commonty working? A page at `commonty.org/status`, and the same in the app
under Status, in the menu under the person's picture. Neither shows anything
about boxes: no names, counts, owners or places.

## Status is a service

The controller places it like any other ([control-plane.md](control-plane.md)):
three instances on three different boxes (contract 5, `Status`, mode `Fixed`),
fewer where there are fewer boxes. Different homes are not promised: the
controller is never told which home a box is in. A box it loses is replaced
like any lost box, and what an instance said counts only while it is placed, so
one that comes back after being replaced is simply not counted.

An instance (`os/services/control/status.sh`) looks every five minutes, from
outside and signed in to nothing: the website's page, and each Worker up to
TLS, so no request is made of one. Without an address that is not ours it says
nothing: it cannot check, and does not count.

Every box, instance or not, also says how the services it runs are, by checks
it already has: Files, Photos and Movies from its own storage and disk checks,
Git from git's readiness, Computers and games from its compute service. What a
box saw goes to the controller inside its ordinary report, so it costs no
request more.

Sign-in, mail and the app network are also asked a question of their own, so
one that answers a connection and does not work inside is seen. Every five
minutes the controller asks each service's Durable Object directly (a binding
to the object, which is no Worker request and nothing the public can reach),
with ten seconds to answer: sign-in reads its store, mail a queue, the network
the list of boxes. Asking writes nothing. A Worker from before the question is
taken to have said nothing.

## The rule

**A service is as bad as the worse of what it says of itself and what more
than half of the boxes that could check say** (of two, both). For the website,
sign-in, mail and the network those boxes are the instances; for what boxes
run, the boxes that run it and were heard in the last six minutes. With no
word at all, the time is "not checked": not uptime, and not an incident.

Each service has its own typed errors (`core/status`): `own` (of its kind),
`unreachable`, `unknown`. An error no enum names is refused, never read as
working.

## History

The controller keeps every stretch in which a service was not working or
nobody checked it: the service, the state, the operations affected, from and
to. All other time since it was first checked, it worked. Rows are written only
when something changes, and none is deleted. `GET /v2/status` answers the last
90 days of it, kept a minute by the Worker.

## Threats

| Threat | Held by |
|---|---|
| One lying or broken instance | more than half of those that could check must agree (with one instance there is nothing to check it against) |
| A box that is no instance, or was replaced, speaks of a Worker or the website | only placed instances are counted for those |
| A box with no internet calls everything down | it says nothing |
| The public answer leaks a box | it is built from services, states and times only |
| A flood of readers | the answer is kept a minute an isolate |

## While the controller cannot be reached

The app asks each box it knows what it sees (`Op::Seen`, told only to devices
the box serves and only while fresh), judges by the same rule, and adds that
to the history it kept, saying so. The time in between shows as not checked.

What a box saw while it could not reach the controller its agent keeps (the
last 24 changes) and hands in with its next report. The controller knows it was
away when it has not run for twenty minutes (it writes that it runs every ten):
that time is shown as not checked, and ten minutes after the first box tells of
it, what they saw takes its place, by the same rule, marked as told late. The
page also says from when to when status itself was away.

## Admins

The list of boxes in Settings says which box is not heard and which of its own
checks fail. Only admins get it, with the list they already ask for.
