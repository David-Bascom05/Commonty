# Internet through home

Design, 2026-12-29. No code. David decides the points at the end first.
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
   here, if somebody complains." An unlocked device signs this.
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

## So that it does not crowd out the box

- Storage, repair and what the person opens from the box go first. While they
  need the line, the way out gets at most half of the upload; else all of it.
- At most 4 devices at once a box, 1024 connections each, and a fixed share of
  memory. Past that a new connection is refused, and none that runs is cut.
- It can be no faster than the home's upload. The page says so.

Nothing on a box measures its upload yet, and the network stack in the app and
box has not been measured with a whole device's traffic. Both come first.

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
  it does not start, and says so.
- Any promise to get round a country's or a service's rules.

## Threats, each with its test (none written)

| Threat | Test |
|---|---|
| a packet or a name leaves beside the tunnel: at the start, at the end, when the box or the app dies, at a change of network | a machine test records everything on the device's outer link: only the tunnel |
| IPv6 leaks where the home has none | the same, with IPv6 on the Wi-Fi alone |
| the Wi-Fi hands out routes or a name server of its own | the same, with a hostile DHCP server |
| somebody else's device, a removed one, a network key that asks to switch it on | each refused by the box |
| the way out reaches the home, the router, the box or the fleet's addresses | the `compute-egress` test's lists, for this program's user |
| a name that resolves to an address at home | refused by the address, after it is resolved |
| the box keeps a history | after a day of use no file and no log line on it names a site |
| the box's own work starves | a repair and an open film keep their speed beside a full download |

## Order

Measure first. Then Linux, where a machine can test every leak, then the phone,
where it is needed most. Windows needs more than its service may do today: it
[never sets a default route](network-windows.md). A Mac needs its first
interface at all. The box's side needs a box release.

## For David

1. **Stop, or carry on without it, when the box is off?** Proposed: stop.
   Carrying on would leak just when somebody relies on it.
2. **Stay on while locked?** Proposed: yes, as the network does, with the risk
   above.
3. **Only with a direct connection?** Proposed: yes. On some mobile networks it
   will then not work at all; how many, we do not know until we measure.
4. **Say on the page whose contract carries it?** Proposed: yes, once per box,
   before it is switched on.
