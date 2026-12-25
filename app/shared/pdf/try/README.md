WIP, to be decided on: how the PDF viewer's window code was tried in Chromium. Copy this folder to `/tmp/pdf-try`, run
`bash /tmp/pdf-try/hb.sh` from anywhere (it expects the checkout at `/home/user/Commonty`; it serves on port 8123), then
`node /tmp/pdf-try/f.js` and so on. Run `hb.sh` again between two files: at most eight PDFs can be open. m, n, d, x, g: marks and
drawing; f, f9: forms; k: signing. `walk.sh walk` runs the app's own walk (Files) under Xvfb, after a build of commonty-app.
