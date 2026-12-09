# home3's watchdog did not bring it back

On 2026-12-09 at 03:03 UTC home3 (Gigabyte Z890 EAGLE WIFI7 PLUS, BIOS F4,
Intel Core Ultra 7 270K Plus) was made to hang on purpose: `kernel.panic=0`,
then a sysrq crash. It never came back by itself; David power-cycled it about
20 minutes later.

What the journal of that boot shows: `iTCO_wdt` found an Intel PCH TCO device
(version 6), started with a 30 s heartbeat and `nowayout=0`, armed in the early
boot at 2.9 s, taken over by systemd at 6.5 s and again after the switch to the
system, both times "hardware timeout of 30s". The journal ends at the crash. So
the timer was running and stopped being fed; it should have reset the machine
within about a minute (the TCO resets on its second timeout).

It is one of two things, and the journal cannot tell which:

- The TCO timeout never resets the machine. The firmware may keep the
  chipset's no-reboot bit set or route the timeout to its own SMI handler.
  `iTCO_wdt` only refuses to load when it cannot clear that bit, so it can look
  well and still never reset anything.
- The reset happened and the board stopped in its own start-up. David's notes
  say this board halts at the VGA LED with no display attached when headless,
  which points here. home2 (an Acer laptop) also once needed a power-cycle
  after a restart of its own.

Either way, home3 has not had a working hardware watchdog on any release; 0.26
used `iTCO_wdt` too. A kernel panic or lockup still restarts it (`panic=30`,
`oops=panic`, `softlockup_panic=1`, `nmi_watchdog=panic`); a frozen machine does
not.

To tell them apart: with David watching home3's screen, free the device from
systemd, arm the iTCO for 10 s and stop feeding it while the kernel stays well.
No reset at all means the firmware (look for a TCO or watchdog setting, or a
newer BIOS); a reset that stops at the VGA LED means the board's start-up
(a dummy display plug, or a BIOS setting for headless start). Held until David
has time for it.
