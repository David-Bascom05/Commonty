# Casting

Playing something on a TV or speaker of the home network that speaks Google
Cast or AirPlay, for every app that plays: `app/shared/cast`
(`commonty-shared-cast`), below the apps as the PDF viewer is
([layers.md](layers.md)). Movies uses it ([movies.md](movies.md), Casting).

What is whose:

- Here: finding receivers, the proof of what one is, pairing an AirPlay TV
  step by step, playing, and the orders (play, pause, seek, subtitles, stop).
- The app's: what is played and the address it is served at (`Plays`), which
  TVs are paired, kept sealed, and ending the cast at a lock. An app does it
  from a sitting; this part knows no app and no device.

An app finds receivers with `discover`, gets a `Tv` that proved itself
(`Tv::chromecast`, or `airplay::pair_verify` with the key kept), and calls
`Tv::play`. A `Tv` cannot be had any other way. `Plays` is asked for
something else to load when the TV refuses what it was given or it is served
no more, and is told when the cast ends.

- Finding them (`lib.rs`): one mDNS question
  for `_googlecast._tcp` and `_airplay._tcp`, its answers read by hand
  (names compressed, any bytes taken without a panic); the app's TV
  button lists what answered. No receiver is sent an address until it
  has proved what it is, on the connection the address then goes over (the
  code's `Proven` type is the only way to it); a receiver that cannot is
  told nothing but the question.
- Chromecast (`auth.rs`): TLS to port 8009, then Cast device
  authentication before anything else: a fresh 16-byte nonce, and the
  answer must carry a device certificate chain reaching one of Google's two
  Cast root CAs, pinned byte for byte as Chromium ships them
  (`cast_roots/`, BSD licence), every certificate in date, the device
  certificate allowed to sign, our nonce echoed, and the device key's
  RSA SHA-256 signature over the nonce and the TLS certificate of this very
  connection. As in Chromium, the chain may be signed with SHA-1, and a
  chain of long-term certificates (over five years) that has run out is
  checked as of a week before it did (Chromecasts shipped with chains that
  have since run out, and Google's senders still take them); unlike
  Chromium, a missing nonce or a SHA-1 answer is refused, and no revocation
  list is read. Then CastMessages written by hand, launching the Default
  Media Receiver, loading the URL at the point asked for, then play,
  pause, seek and stop, the receiver's pings answered and its status read
  for the time shown.
- AirPlay (`airplay.rs`): paired once with the PIN the TV shows
  (`/pair-pin-start`, then HomeKit pair-setup: SRP-6a over the 3072-bit
  group with SHA-512, user `Pair-Setup`, then Ed25519 long-term keys
  swapped and each one's signature checked). Never on its own, and each
  step the person's: the window names the TV and its device id and says
  the PIN must be on that TV's own screen, with "No PIN appeared" to stop;
  a PIN is tried once; the TV's key is kept only after the person approves
  its fingerprint (eight bytes of its SHA-256). A failed or abandoned
  pairing makes the next one with that TV wait, 15 seconds doubling to 15
  minutes. (A receiver posing as the TV learns at most whether one guess
  at the PIN was right: SRP gives it no way to test PINs offline.) The TV's key and this
  device's key for it are the app's to keep, sealed to the device key (Movies:
  `movies/tvs.sealed`), by the TV's own id (`deviceid`). Before every cast,
  pair-verify (X25519, HKDF-SHA-512, ChaCha20-Poly1305): the TV must sign
  the exchange with the key paired here under the same pairing id. A TV
  whose key changed is refused and the window says so; it is paired again
  only after the person chooses to forget it. Then, on that connection,
  `/play` with the URL and start position, `/rate`, `/scrub`, `/stop`.
  Receivers that play only over AirPlay 2's encrypted control channel take
  the pairing but refuse `/play`; the window says so.
- Not built: AirPlay 2's encrypted control channel; Cast revocation lists.
  It has not been tried on a real Chromecast or AirPlay TV: the tests use
  made-up receivers on local sockets, with keys made in the test.
