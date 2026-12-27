# Movies: where this branch stands (remove this file before landing)

It holds captions that come on by themselves, the player's new look and the choice of soundtrack, on top of #1763 (2f2e4dd7e).

- `ef0cec06c`: captions and look. At its parent `9e15e20c5` the full Movies walk was green (92 and 97 screens) and Clippy for Linux, Windows and Android too; played by hand in an old library, one MP4 and three mkv. `ef0cec06c` only brings the store's API list up to date.
- `1d9e953a3`: the soundtrack. Core tests with real ffmpeg, 245 page tests and Clippy for Linux pass.

Missing for the soundtrack: the full walk (its new step `PlayerSoundtrack` has never been seen green), Clippy for Windows and Android, `.github/tests`, an MP4 with two languages played by hand, 30 busy runs of the new steps, a security review.

Known: a box from before this plays the first soundtrack; a TV plays the first, and the button is hidden while casting. When #1694 is in: "Start over" must send `order("seek", { at: 0 })`, and subtitles just read (`vtt`, no `n`) do not reach a TV.
