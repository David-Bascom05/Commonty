# Internet through home

Design, 2026-12-29. David decided the points at the end. The box's side and
the device's on Linux are built. It is off on every box
(`commonty.storage.wayOut`), and no device shows it until a box offers it.
It builds on [compute.md](compute.md), Networking, and on
[network-locked.md](network-locked.md).

A person on a café's or hotel's Wi-Fi, or abroad, sends their device's internet
traffic through a box of their own at home. **It moves trust from that Wi-Fi to
their home. It does not hide who they are.** The app never calls it private or
anonymous browsing.

## What the person presses

1. Once per box, in Settings, Network: "Let my devices use this box's
   internet". Off until then. The page says whose connection it is: "Sites you
   visit see this home's address. So does whoever has the internet contract
   here, if somebody complains." Only an unlocked device can say this: it is
   asked over a connection of the device's own key, which is there only while
   Commonty is unlocked. It stands until a device switches it off or the box
   changes hands, also when the device that said it is removed.
2. On the device: "Internet through home", and which box if there are several.
   The first time, the system asks its own question (Android's VPN, an
   administrator on a computer).

While it is on, the notice and the page say "Internet through <box>", with Turn
off. It is all of the device's traffic or none. There is no choice by app or
site: a list with a mistake in it leaks without a word.

## What carries it

A box the person owns: it is always on, and we hold its firewall. Not another
device, which sleeps, and not a NAS, whose container has none of the box's
firewall.

- The device sends everything into the private network's interface. The box
  opens the connections itself, as a program with a user of its own that holds
  no key and sees no file, as Devices at home does. So TCP and UDP work; ping
  and other protocols do not.
- **Names (DNS)** go the same way and are asked by the box. Any other name
  server the Wi-Fi offers is not used.
- **IPv6** goes the same way. Where the home has none it is refused on the
  device, and programs take IPv4. It never leaves beside the tunnel.
- **The Wi-Fi's own network** is closed too, or a hostile one could name routes
  that lead traffic past the tunnel (CVE-2024-3661). "Reach devices on this
  Wi-Fi" opens it, until the device changes network.
- **A Wi-Fi's sign-in page** cannot load through home. "Sign in to this Wi-Fi"
  opens that page alone, in a window of its own, and everything else stays
  stopped.
- Commonty's own connections go directly. They are encrypted end to end.

## Who sees what

| Who | Sees |
|---|---|
| the café's Wi-Fi, a phone company | an encrypted connection to the home's address, when and how much. No site, no name |
| the home's internet provider | what it would see if the person sat at home: the address of each site, names asked without encryption, when and how much |
| the visited site | the home's address, so roughly where it is, and that it is the same home each time. Also everything it knew anyway: a login, cookies, the phone's location if allowed |
| the box | as a router: addresses, names, amounts, and whatever is not encrypted. It writes none of it down; it shows its owner one total a day |
| other people in the house | nothing new, unless they run the router, which sees what the provider sees |
| a relay of ours, if one were used | two keys and an amount |
| Cloudflare, our Workers, the controller | nothing: none is told that it is on |

**What the household carries.** To the outside, the traffic is the home's. A
complaint, a site's block or a data cap meets everybody there. The internet
contract may forbid some of it.

## When the box is off or out of reach

**The device's internet stops. It never goes out another way by itself.** The
notice says "<box> does not answer. Internet is stopped", with one button: "Use
this connection instead". That turns it off until the person turns it on again.
It keeps trying, and goes on when the box answers.

The same holds when the app is closed, crashes or is updated, and while the
device changes from Wi-Fi to mobile. On Android the system's own "Block
connections without VPN" is what holds this when our service is killed; the page
leads there. Android itself lets a few checks of its own past even that.

At a lock it stays on, or a phone would be offline in a pocket. So a stolen,
locked device can use the home's internet until it is removed. It could not have
switched the box on: that needs an unlocked device.

### On a Linux computer

- **What holds everything else shut** (`core/network/src/out/closed.rs`) is one
  interface, `cmtyout`, with routing rules and a firewall table that refuses
  whatever would leave another way: programs that choose the Wi-Fi's interface
  themselves, names asked of the Wi-Fi's server, printers and all that is said
  to everybody on the Wi-Fi. Each packet is looked at where it leaves. What
  needs an administrator is made once, by the helper that makes the private
  networks' interfaces.
- No program of ours stays with those rights. systemd runs a short script of
  the system's own tools, which puts back a rule that went missing and takes
  everything away once the interface is gone. If the script is killed, all
  stays shut and systemd starts it again; if the person turned it off in
  between, it then takes everything away first. The tools come from the
  system's own folders alone, whatever an AppImage names.
- **The networks' service carries it** ([network-locked.md](network-locked.md)),
  so it goes on while Commonty is locked or closed. A computer that cannot run
  that service does not offer it, and the private network is not turned off
  beside it. The interface is the person's, so turning it off asks for no
  administrator.
- **Commonty's own connections go directly** from that service alone, known by
  where the kernel started it. The app itself goes through home like every
  other program, or a browser it opens would go directly with it.
- Turning it off needs an unlocked app: whoever holds a locked computer cannot
  lead its traffic onto the Wi-Fi.
- **When it has stopped for 10 seconds the desktop says so once**, also with
  Commonty locked or closed: "Internet is stopped", why, and that a press opens
  Commonty, where the button is. The notice goes when the internet does again,
  and comes at most every 5 minutes. A small program of its own shows it
  (`app/network/src/notice.rs`), as the service may reach no other program and
  may be what died.
- **It ends when the person signs out**, also where their programs run on after
  that or Commonty's service is dead, or others who use the computer would
  have no internet, and when the computer restarts or the device is removed. It
  is then off until it is turned on again.

What it does not do yet:

- While it is on, the app reaches the person's own boxes at that home through a
  relay, as the box refuses its own home.
- Where the computer asks its names through a program of its own
  (systemd-resolved), relays known by name alone are not found while the box is
  away. Those of our boxes are known by address.
- Containers and virtual machines whose traffic this computer passes on have no
  internet meanwhile. **One that stands on the Wi-Fi by itself** (bridged onto
  the network card) goes beside it: its packets never pass this computer's own
  network. The page says so beside the switch.
- "Reach devices on this Wi-Fi" is not built: turn it off for that.
- **It holds against the Wi-Fi and against mistakes, not against a hostile
  program that runs as the person.** Such a one can have the person's own
  systemd start it where Commonty's service runs, and goes directly then (tried),
  or turn the whole off. One with an administrator's rights can too.

### Signing in to a Wi-Fi, on a Linux computer

A hotel's or a train's Wi-Fi lets nothing through until its page is filled in,
so the box is out of reach and the internet is stopped. Beside "Use this
connection instead" there is then "Sign in to this Wi-Fi", in the unlocked app
only.

**What the person sees** (`app/tauri/src/wifi_window.rs`). A window of its own
with the Wi-Fi's page, the page's address, and above it: "This page is the
Wi-Fi's, not Commonty's. Commonty never asks for your password here." and "Only
this window is on the Wi-Fi. It closes in 9:59." The app says the same while it
is open. It closes when the box answers ("Signed in. Internet goes through home
again."), after 10 minutes, at Close, at a lock and at a change of network. Ten,
as a payment or a code by text message takes that long and a new window would
lose the form. The computer's sleep counts.

**What is let through: one program of ours, never a rule taken away**
(`core/network/src/out/signin.rs`). The firewall stays as it is. A small program
is started where Commonty's service runs, which already goes directly. The window
sends all it asks for to that program, which passes it on. When it ends, the hole
is gone. Both programs end when what they read from the app does, so also when
the app is killed, and each has its own clock.

- It takes connections on this computer alone, with a password made for this
  one window, so no other program gets out by it.
- **Each connection is opened by the Wi-Fi's own interface, to an address judged
  after its name was looked up**, by the addresses this computer has at that
  moment, as it may be given another while the window is open. Each request has
  a connection of its own, so a redirect is judged too. It reaches what lies on this Wi-Fi and the public
  internet: never this computer by any of its addresses, nor a private network
  that is not the one the Wi-Fi's interface is on.
- **One address beyond that: the Wi-Fi's own page.** Many hotels and trains have
  it in another private range (10.0.0.1 for a computer on 10.5.0.0/24), or at
  192.0.2.1. The address the Wi-Fi's first answer for `http://example.com` leads
  to, looked up by its own name server, is let through for this window's time.
  That one alone, settled by the first answer: a later one changes nothing. Never
  this computer, a network it is on besides, one of ours, or a range a box of the
  person's stands in.
- TCP to port 80, 443 and those from 1024 up. No UDP, no mail.
- It asks the Wi-Fi's own name server for that window's names. Every other
  program's names still go home or nowhere.
- It can open no file of the person's and no other program: it is held as the
  networks' service is ([network-locked.md](network-locked.md)).
- It begins at `http://example.com`, which every such Wi-Fi answers with its own
  page. No server of ours is asked, so none learns who is at which hotel.

**The window is a program without the app.** It is told a port and that one
password, and nothing of the account. The page finds none of the app's commands.
The kernel keeps it, and the web view's own programs, from the person's files
and from every other disk, share or phone the computer shows, which is also how
it keeps nothing: no cookies, history or passwords. It refuses
bad certificates, every address that is not a web page's, downloads, choosing a
file, the camera, and links that open other programs.

**What stays open on purpose.** The Wi-Fi sees what is done in that window, as it
does without Commonty. We cannot tell a sign-in page from another, so the person
could read any site there. A hostile Wi-Fi can show a false page. A page that
breaks the web view itself runs as the person's program, without their files, and
could still speak to other programs of theirs, as any browser's could.

A hostile Wi-Fi can choose that one address, and gains nothing by it: the
connection goes out by the Wi-Fi's interface, where it could answer for any
address anyway.

**What will not work.** A Wi-Fi whose page needs a second private address beyond
the computer's range, or whose page lies in the same range as a box of the
person's. One that leads to such an address by a script or a refresh of the page
and not by a redirect, or whose name server has one. A box's home is taken for the /24 around the address this device knows
it by. There the person takes "Use this connection instead", signs in, and turns
it on again.

| Threat | Test |
|---|---|
| another program gets out while it is open | `tests/network/way-out-device.py`: every way refused with it open, only its own packets beside the tunnel; without the password it refuses |
| a name or a redirect leads to this computer, also by an address it was given meanwhile, or to a private network | the same, by name, by redirect and through it; `only_what_is_on_the_wifi_or_public`, `one_address_of_the_wifis_own_is_let_through_and_the_first_answer_says_which`, `core/network/tests/out_signin.rs` |
| it stays open, or opens after a lock that fell while it was asked for: the app killed, a lock, another network, the clock changed, the computer asleep | the same two; `tests/network/locked.py`; `it_ends_when_its_time_is_up_also_when_the_computer_slept_meanwhile` |
| the page reaches the app or the person's files, opens another program, saves something, or is kept | `commonty-app --signin-test` (`app/tauri/src/signintest.rs`): a page that tries each, a site with a false certificate, and a second window after it |
| it opens while locked | the locked app's door test |

### On a phone (decided 2026-12-29, not built)

**What holds it: the networks' own service**, `NetworkVpn` (`Vpn.kt`), in a
process of its own, which is there already while Commonty is locked or closed.
Internet through home needs that service, so "Keep the private network on while
locked" stays on beside it. No second service: a phone has one VPN.

**The one VPN when the own networks are on already.** The same VPN carries both.
Turning it on makes a new interface with the networks' addresses and a route for
everything, IPv4 and IPv6. Android passes over from the old one almost without a
gap: in the trial 2 of 2,966 packets went out beside it. It keeps the old one if
the new one fails; the page then says it is not on. Turning it off is the same
the other way round. The service tells the packets
apart: to the networks' addresses as today, all else to the box.

- **An organisation's networks** work inside Commonty only, as already decided.
- **Another app's VPN** ends when this is turned on; Android asks first. If the
  person starts another VPN later, or ends ours in Android's settings, that is
  their word: this is off, and one notice says so.
- **Names.** Android asks one VPN's name server for every name. Ours answers
  `.internal` and passes every other name to the box. While this is off it has
  them asked as the phone would have without us (built, `Names.java`): on the
  Wi-Fi or by the carrier it is on, at the name servers it got there, with the
  person's "Private DNS". Never at a server we chose, and with no network there is
  no answer. `.internal` never leaves the phone.
  - Which network that is, Android says: the one it would use itself, so a Wi-Fi
    before the carrier's, also one that costs (a hotspot).
  - What a private address is called (`1.1.168.192.in-addr.arpa`) is answered here:
    by the networks' own names, else that there is none. Through home, the home's
    own ranges are the box's to answer (when that is built); ours never.
  - An answer that leads to an address of the networks is refused, also beside
    others and in the records browsers ask for services (`HTTPS`): else a stranger's
    page could talk to what runs there under a name of its own. Addresses of the
    Wi-Fi's own network pass, as they do without us. No exceptions, as none is known.
  - Android 9 gives an app no way to pass a question on whole. Where it asks
    encrypted ("Private DNS"), the system is asked for addresses, and questions of
    any other kind fail; nothing goes out in the open.
- **Apps cannot go round it**: we never allow Android's bypass. Our service's own
  connections go directly, and only those of that process. The app itself goes
  through home, as on a computer.

**When the box is off**, the interface stays and nothing goes out. What the
person sees:

1. Apps say they have no connection. Calls and texts by the phone's own network
   go on. Messages and mail wait.
2. After 10 seconds one notice: "Internet is stopped. attic does not answer.
   Open Commonty to use this connection instead." On the lock screen it names no
   box. It goes by itself when the internet does again.
3. In Commonty, unlocked, the banner with "Use this connection instead". The
   lasting notice of the service says "Internet through attic" while it goes.

**A hotel's Wi-Fi.** Android opens its sign-in page itself, outside every VPN, so
we build none and open no hole. To be tried, also with the setting below.

**When our service is killed or updated**, its interface goes with it and the
phone's internet goes out by the Wi-Fi until Android has started it again. Only
Android's "Always-on VPN" with "Block connections without VPN" prevents that, and
only the person can set it. The page says whether it is set, and opens it.
Without it the service starts itself after an update and after the phone's
restart, and makes the interface before anything else.

With that setting Android may block whatever our VPN does not carry. Then "Use
this connection instead" cannot give the internet back alone: the button says so
and opens Android's setting.

**What goes beside it**: phones and tablets that use this one's hotspot, a work
profile and other users of the phone, which have a VPN each, and a few checks of
Android's own. The page says the first two.

**Tried on an emulator** (`tests/android/vpn.sh`, `android-vpn-vm`, run by hand),
with a small app that makes its VPN as ours does, and a made-up name server,
site, relay and box:

| Asked | Seen |
|---|---|
| names while the own networks are on | none of the others is found while our name server refuses them. With `Names.java` passing them on all are, asked at the Wi-Fi's own server, also after the Wi-Fi went and came back; with no network none. `.internal` was never asked elsewhere |
| the service's own connections | beside its VPN once its process is tied to the phone's network (`bindProcessToNetwork`), names included; else they run back into it. It must be tied anew at each change of network |
| everything through home | apps, programs and names went through home, IPv4 and IPv6, and nothing else left by the Wi-Fi |
| the Wi-Fi away and back, everything through home | through home again, after the service is tied to the new network |
| the service killed, the app updated | out by the Wi-Fi meanwhile: 163 and 40 of 200 packets. Back by itself at once after an update. **After a kill Android did not start it again** in the test, with "Always-on VPN" neither |
| the same with "Block connections without VPN" | none |
| that setting with only the own networks on | every other app is without internet. The page has to say so |
| the box off | nothing beside |
| the phone restarted | the VPN is there within 30 seconds, with nothing opened, with the setting and without |

Not known yet: whether the hotel's page opens while a VPN is on (Android finds
that there is one, and shows its notice), and whether the way through home works
at once after a restart. As Android does not start a killed service again, ours
has to see to that itself.

**Decided (David)**

1. Android's blocking setting is asked for when this is first turned on, with
   "Not now". The page says what is missing without it.
2. After the phone's restart it goes on.

## So that it does not crowd out the box

- Storage, repair and what the person opens from the box go first. While they
  need the line, the way out gets at most half of the upload; else all of it.
- At most 4 devices at once a box, 1024 connections each, and a fixed share of
  memory. Past that a new connection is refused, and none that runs is cut.
- It can be no faster than the home's upload. The page says so.

**How it knows** (`core/network/src/out/share.rs`). Nobody is asked how fast the
line is, and nothing else in the home has to say that it uses it. When the line
is full, what is sent waits or is lost, and the device's answers come later;
the way out then sends less, down to 45% of the most it has carried in the last
12 to 24 hours, and no further. A full line on which less than usual gets
through carries somebody else's traffic too, so it gives way then as well, and
grows slowly for ten seconds after. It never goes under 1 Mbit/s. All devices
share the one limit, both what goes to them and what they send to a site. A
line first used while others fill it is learned too low, and corrected once it
is free.

**On the box** two programs share the work, so that neither has both a key and
the internet:

- The storage service (`core/storage/net/src/way_out`) holds the connections. It
  lets in the owner's own devices only, by their own key or, while locked, by
  their network key, and looks each second whether they still may. One through a
  relay for more than ten seconds is ended. It counts bytes a day in memory and
  writes nothing down.
- `commonty-storage-box way-out` opens the connections, as a user of its own
  that can read none of the box's files, and in a group of its own, so it
  cannot reach the storage authority's socket. It refuses private addresses, port 25
  and the home's address as seen from outside, where many routers show their
  settings page. A firewall for that user, which must be loaded first, refuses
  the same and the home's networks as they are now, also on public addresses.
  IPv6 is refused for the whole /56 around the box, as a home's other networks
  lie there. Names go to the name servers the box itself asks: port 53 of the
  home's router is the one thing in the home it reaches.

If the box does not know its home's address from outside yet, that address is
not refused.

**The box's end of a connection** (`core/network/src/out/way.rs`). Each connection is opened to the site first and only then answered to the
device, so a refusal is the site's own. The
first 32 connections of a device may hold much, to be fast, the next 128 less
and the others little; all devices together have 2048 at most. So the program
stays within its 768 MiB, also when every site sends without end and nobody
reads. That memory is beside storage's own limits and never taken from them:
storage keeps its 2 GiB (`MemoryMin`).

| Threat | Test |
|---|---|
| it takes the line from the box, or never gives it back | `alone_it_takes_the_line_and_beside_others_half`, `an_upload_that_grows_slowly_gets_its_half_too` |
| what may not be reached is reached, or a packet of another's address carried | `what_may_not_be_reached_is_refused_at_once_and_so_is_a_site_that_refuses`, `datagrams_go_and_come_back_whole_and_only_the_devices_own` (`core/network/tests/out.rs`) |
| one device opens connections without end, or several do | `one_more_than_the_most_is_refused_and_those_that_run_go_on`, `all_devices_together_have_only_so_many` |
| connections nobody reads fill the program's memory, which ends it for every device | `tests/network/way-out-full.py`, on the box's own unit |
| a malformed packet stops it | `what_is_no_packet_is_passed_over` |

## Measured (2026-12-29)

`tests/network/way-out-speed.py`: a device, a home with its box and a site in
network namespaces on one machine, a server core of 2.1 GHz. The box's program
got 1 core, or half of one to stand for a small box. No real box, home or phone
was measured. Mbit/s to the device, one connection and eight:

| The box's side | 1 core, next to it | half a core, next to it | 1 core, 20 ms round trip | half a core, 20 ms |
|---|---|---|---|---|
| the tunnel alone, the box's system behind it | 878, 821 | 400, 361 | 486, 771 | 362, 93 |
| our own stack, which opens the connections | 367, 297 | 326, 265 | **12, 53** | **7, 66** |
| the same with the queues mended | not run | not run | 99, 200 to 510 | 99, 99 to 237 |

- **The tunnel is fast enough** for a home's upload, on half a core too.
- **Our own stack was not, at a distance.** Two short queues between it and the
  network dropped its packets: 64 packets in the router, 64 KiB of datagrams in
  the transport. Making only one longer did not help. Both now hold one
  connection's whole window, 256 KiB. Eight at once vary much from run to run,
  probably as they can still overfill them. Forwards and Devices at home use
  the same stack.
- One connection then stops at about 100 Mbit/s with 20 ms, as its window is
  256 KiB; about 40 with 50 ms.

**A home's upload of 20 Mbit/s.** The box's own upload alone got 19.0. Beside
the way out it got:

| The way out | It took | Left for the box |
|---|---|---|
| the tunnel, one download on the device | 16.4 | 1.7 |
| the tunnel, eight | 17.5 | 0.3 |
| the tunnel, held to 10 | 10.0 | 7.5 |

So without a limit one device takes nearly everything. With the limit built,
over seven runs of one download or eight, beside an upload by either of TCP's two
common ways (cubic and BBR), some with the device 20 ms away:

| | Mbit/s |
|---|---|
| the way out by itself, its first seconds included | 11.5, 14.5 |
| left for the box beside it | 9.6 to 12.3 in all but one |
| the one: right after its start at 20 ms | 5.9 |

At 20 ms and with half a core the way out carried 50 in one download, 81
in eight and 95 up. The box's round trip stayed at 20 to 71 ms while the
line was full.

The runs differ among themselves by up to a third. The few that ended without a
result met a test site still busy with the run before. The box's own upload went
to a nearer place than the device's, which favours it.

## What we refuse

- **Anybody but the owner's own devices**: other members, friends, guests,
  organisations, a removed device. Nobody becomes the way out for a stranger's
  traffic, and nobody can offer theirs.
- Hosted computers, sites, game servers and CI: they keep their own rules.
- The home's own network, the router's page and the box itself. Devices at home
  are switched on one by one, as now.
- Port 25, so that a device with malware does not send spam from the home.
- Connections from the internet to the device: no port is opened at home.
- A path through another member's box. Relays stand in members' homes, and a
  device's whole traffic would use up their upload. Without a direct connection
  it does not start, and the page says: "This network allows no direct
  connection to <box>. Internet through home does not work here."
- Any promise to get round a country's or a service's rules.

## Threats, each with its test

| Threat | Test |
|---|---|
| a packet or a name leaves beside the tunnel: at the start, at the end, when the box or the app dies, at a change of network | `tests/network/way-out-device.py` records everything on a computer's outer link: only the tunnel, also with the app, the box, the script or its rules gone |
| IPv6 leaks where the home has none | the same, with IPv6 on the Wi-Fi |
| the Wi-Fi hands out routes or a name server of its own | the same, with such routes and a name server of the Wi-Fi's |
| the person is told that it goes when it does not, or a relay carries it | `core/network/tests/out_device.rs` |
| it stops while Commonty is closed, and nobody knows why | `tests/network/locked.py`: the box away, the service killed; the notice's words and a press |
| turned off, or the person signed out, while nothing of ours runs: others stay without internet, or the rules stay for good | the same: killed and turned off at once, and a sign-out that lingers |
| the step that needs an administrator runs a tool the person's folder holds | the same, and `tests/network/locked.py`, with such folders named first |
| locked, closed or killed it goes another way; signed out it leaves others without internet | `tests/network/locked.py` |
| somebody else's device, a removed one, a network key that asks to switch it on | `only_the_owners_own_devices_use_it_and_a_locked_one_changes_nothing` (`core/storage/net/tests/way_out.rs`) |
| the way out reaches the home, the router, the box or the fleet's addresses | `tests/network/way-out-box.py`: program and firewall together, and the firewall alone |
| data from outside takes over the program, which then asks the storage authority to read, write or delete | `tests/network/way-out.py`: from inside this unit and the one that looks at the home, the authority's socket refuses, also after the authority restarts |
| a name that resolves to an address at home | the same: every address is judged when it is connected to |
| on a phone: a stranger's name leads to a node of the networks | `an_answer_from_elsewhere_leads_to_none_of_our_own_addresses` (`core/network/src/dns.rs`) |
| on a phone: the Wi-Fi or the carrier hears which private addresses are asked for | `whose_a_private_address_is_is_never_asked_elsewhere`, there too |
| on a phone: a name goes to another network than the phone's own, in the open where the phone encrypts, or round in a circle | `tests/android/vpn.sh`, on Android 9 and 13, by hand |
| the box keeps a history | after a day of use no file and no log line on it names a site |
| the box's own work starves | a repair and an open film keep their speed beside a full download |

## Order

Measured, the two queues mended, the limit, the box's side and the device on
Linux built. Next the phone, where it is needed most. Windows needs more than its service may do today: it
[never sets a default route](network-windows.md). A Mac needs its first
interface at all. The box's side needs a box release.

## Decided (David, 2026-12-29)

1. With the box out of reach the device's internet stops, with the button "Use
   this connection instead".
2. It stays on while the device is locked.
3. Direct connections only. Where this network allows none, the page says so.
4. Before a box is switched on, the page says in one sentence whose contract
   carries it.

It is built switched off.
