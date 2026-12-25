# The terminal

One terminal for every app that shows what a machine prints:
`app/web/shared/terminal`. No library: what it needs is small, and what it
reads is hostile.

- `reader.js`, `width.js`: a machine's bytes made into a screen of cells, as
  xterm-256color does. No page needed.
- `look.js`, `keys.js`: how cells look, and what a key, a paste and the mouse
  send. No page needed.
- `view.js`: the terminal on the page. Only the rows in view are on it. It
  reads for 8 ms at a time, then the page has its turn; `write()` is done
  when its bytes are read, so who waits for it holds no more than one piece.

Not yet: Computers and Games using it.

## Threats

What the machine prints is not trusted: its owner may have been broken into,
and `cat` of a file prints whatever the file holds. Each has a test in
`tests/web/terminal.test.mjs` or `terminal_view.test.mjs`.

| It could | So |
|---|---|
| put markup or script in the page | the reader gives code points and numbers, and never touches the page |
| type at the prompt, by having the terminal send back what it printed | answers are fixed words and numbers; the title, settings and the clipboard are never read back. Asked if it is dark, it says its own two colours |
| read or fill the clipboard, open or disguise a link, move the window | those sequences are read past |
| show a line as another, with marks that turn the text around or that nobody sees | they are not kept |
| have a copy hold more than was seen | hidden text is drawn and copied as spaces |
| have a paste press keys, or end the paste early | a paste loses its control characters; its line ends are Enter |
| fill the memory | limits on lines, cells, marks, a sequence's numbers and text, and answers (`LIMITS`) |
| hold the page up | no few bytes ask for much work: a repeat stays within a line, a scroll within the screen. The reader is given small pieces, and the page has its turn between them; a program's wish to hold the drawing back ends after 150 ms |
| leave the screen in a state that breaks what reads it | random bytes, cut at random: the screen is always sound, and the same however the bytes were cut |

## Proof

What bash, vim, less, htop and tmux print is kept in `tests/web/terminal`
(`record.py` makes it), with the screen tmux makes of the same bytes. Ours
must be the same.

Keys: Ctrl+Shift+C and Ctrl+Shift+V copy and paste (Command on a Mac), as
Ctrl+C is the program's. Shift+PageUp goes back, Shift with the mouse marks
text in a program that takes the mouse, and Ctrl+Tab leaves by the keyboard.
A link is text: nothing opens it.
