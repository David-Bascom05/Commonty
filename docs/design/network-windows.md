# The private networks for every program on Windows

Status: built, not released. Nothing merges before the second reader has read
what runs with administrator rights (`core/network/adapter`). Not yet run on a
real Windows with the driver: the step "The networks' service on a real
Windows" in app.yml does that.

On Windows a program reaches a private network through a network adapter, and
only an administrator's program can make one. The app has no such rights and
gets none. A small program of its own has them:
`commonty-network-adapter.exe`, a Windows service. The app asks it over a pipe
and goes on carrying the packets itself, with its own key.

## What the person sees

Settings, Network, Join through the system, as on Linux. The first time,
Windows asks for an administrator. After that it does not ask again, unless a
new version of the app brings another version of the service. Said no to, the
networks stay in the app, and it is asked again only when the switch is turned
on again.

## What the service can be asked for

One connection to its pipe is one network. It opens with 22 bytes: a version,
and this device's own addresses there. That is all that can be asked. From the
addresses the service works out the rest:

- an adapter with those two addresses;
- the routes to that network's own ranges, fdxx:xxxx:xxxx::/48 and
  100.x.0.0/16, x from 64 to 127. Never a default route, never another range;
- names under `.internal`, and no others, asked of the network's own address;
- packets of at most 1280 bytes. One from this computer leaves only from its
  own address to another in the network; one to this computer arrives only
  from another address in the network to its own. Anything else is dropped.

It never sees a key, an account or a name, reads no file but its driver, and
makes no connection. It uses none of Commonty's other code.

**It ends with the connection.** Turned off, locked, closed, crashed or
killed: Windows closes the pipe, and the adapter, its addresses and routes,
and the rule for names go. A minute after the last one the service ends too;
the next ask starts it. If the service itself is killed, Windows drops the
adapter; the rule for names stays until its next start, and until then
`.internal` names are not found.

## Who may ask

The Windows account of the one person it was set up for, by the pipe's
permissions, which Windows enforces: no other account on the computer, no
other computer, no program Windows runs in a sandbox or at a low integrity level.
Only the account of a person is taken at the set-up, never a group. The app
itself runs without an administrator's rights.

**One person of a computer.** The adapters and the rule for names are the whole
computer's. A second person who could ask as well could take the first one's
range, or answer their `.internal` names. So the service is one person's: the
first who sets it up. For anybody else the app says so, without asking for an
administrator, and their networks stay in the app; the set-up itself refuses
too. It is free again when that person removes the app, or their account is taken
off the computer.

The app checks the other end too: the pipe must belong to Windows' own system
account, which the service names as its owner and nobody else can. A program that took the name first gets nothing, and nobody who may
use the pipe can make another end of it and answer in the service's place.

**What this does not stop, plainly.** Windows tells the service whose program
asks, not which. So another program of the same person can ask for an adapter
as the app does. It gets one with a private range and its own packets on it,
and nothing of the real network: that needs the app's key. The worst it does
is to take the range or the `.internal` names of a network from this computer.

## The set-up

`commonty-network-setup.exe install <account>`, run by the app with Windows'
own question. It puts `commonty-network-adapter.exe` and `wintun.dll` in
`C:\Program Files\Commonty Network`, which only administrators change, and
registers the service, which the named account may start and nothing more.

**Nothing is taken from the person's folder on trust after the yes.** The
service and the licence are inside the set-up program (`build.rs`), so they
are what was said yes to, whatever lies in the folder by then. The driver is
not packed into ours; it is read once, checked against its pinned fingerprint,
and what was checked is what is written. It is checked again before each use.

The app itself lies in the person's own folder. So a program that already runs
as them can put another file in place of ours **before** the question, and
Windows would then ask for that one. Our programs are not signed for Windows,
so its question names no publisher. That is so for every installer a person
starts from their own folder; signing would mend it (David's to decide).

**Taken away**: removing the app removes the service, the folder, the rule and
the driver, if no other program uses it. Windows asks for an administrator
again; without a yes the service stays, not running and with no adapter. An
update keeps it. Turning the switch off takes the adapter away and leaves the
service.

## The driver

Wintun 0.14.1, by WireGuard LLC, x86_64. The build fetches the official zip
from wintun.net and checks its SHA-256 and the file's (`wintun.sh`); this
repository never holds it. Its licence allows passing it on unchanged, beside
a program that uses it by `wintun.h` alone. So it is not packed into ours,
stripped or signed again, and its licence lies beside it. It is not free
software: the service loads it, and the app is neither linked with it nor
needs it. No GPL or AGPL part by others is in the Windows app (checked over
all 914 packages, 2026-12-28).

## Everybody on the computer

An adapter belongs to the whole computer: other people logged in to it, and
their programs, reach the network while it is on, as
[network-locked.md](network-locked.md) says. Windows takes the adapter for a
public network, so its firewall keeps others on the private network from this
computer's own programs unless a program was allowed there.

A computer whose employer sets rules for names by group policy ignores ours:
the network works there by address, not by name.

## Threats, each with its test

| Threat | Test |
|---|---|
| another range, a default route or another DNS server is asked for | `only_a_nodes_own_addresses_can_be_asked_for`; `tests/real.rs` reads Windows' own routes |
| a hello of another version, or a malformed one | `a_hello_says_the_plan_and_any_other_is_refused` |
| packets put in as from the internet or this computer, or taken for elsewhere | `packets_are_between_this_computer_and_its_network_alone`; `tests/real.rs` |
| a second person of the computer takes the first one's range or names | `it_is_set_up_for_one_person_and_taken_away_whole`; the pipe's permissions below |
| other files put in the place of ours after the administrator's yes; another driver file | `replaced_after_the_yes`, in the same test: the program stopped at its first step, its files swapped |
| another account, or a program at low integrity, uses the pipe or makes an end of it | `who_gets_in` (`tests/real.rs`): the running service asked with a token of each kind |
| the app has no administrator's rights, and it must work | `the_persons_program_without_an_administrators_rights`: the whole network, by a program without them |
| a program poses as the service | `nobody_but_the_system_opens_the_services_door` |
| a group, or a text that adds permissions, given as the account | `only_people_are_let_in_and_nothing_else_gets_into_the_rights` |
| something stays when the app ends, or after removal | `every_program_reaches_the_network_and_nothing_stays_after`, `it_is_set_up_for_one_person_and_taken_away_whole` |

Tried on Linux with Wine: the set-up, the service's start and stop, its
removal, and packets both ways at once. Wine keeps no permissions of a pipe
and loads no driver, so those tests count only on a real Windows.
