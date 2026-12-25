# The terminal

One terminal for every app that shows what a machine prints:
`app/web/shared/terminal`. No library: what it needs is small, and what it
reads is hostile.

Built: the reader (`reader.js`, `width.js`), which makes a machine's bytes
into a screen of cells as xterm-256color does. Not yet: drawing it, and
Computers and Games using it.

## Threats

What the machine prints is not trusted: its owner may have been broken into,
and `cat` of a file prints whatever the file holds. Each has a test in
`tests/web/terminal.test.mjs`.

| It could | So |
|---|---|
| put markup or script in the page | the reader gives code points and numbers, and never touches the page |
| type at the prompt, by having the terminal send back what it printed | answers are fixed words and numbers; the title, colours, settings and the clipboard are never read back |
| read or fill the clipboard, open or disguise a link, move the window | those sequences are read past |
| show a line as another, with marks that turn the text around or that nobody sees | they are not kept |
| fill the memory | limits on lines, cells, marks, a sequence's numbers and text, and answers (`LIMITS`) |
| hold the page up | no few bytes ask for much work: a repeat stays within a line, a scroll within the screen. Who feeds the reader gives it small pieces and stops for the page |
| leave the screen in a state that breaks what reads it | random bytes, cut at random: the screen is always sound, and the same however the bytes were cut |

## Proof

What bash, vim, less, htop and tmux print is kept in `tests/web/terminal`
(`record.py` makes it), with the screen tmux makes of the same bytes. Ours
must be the same.
