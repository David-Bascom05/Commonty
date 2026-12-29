# The logo

`logo.svg` is Commonty's logo and the only drawing of it: a tile, an arc and a
dot, the one the app shows in its own header. Every icon is made from it by
`generate.py`. Change the logo there, then:

    app/logo/make.sh

and commit what it writes.

## Committed, and checked

The outputs are committed: Windows and the Macs are built on runners without
these tools, and the website, the Gradle build and Tauri read the files as they
are, so no build gets slower. `nix build .#checks.x86_64-linux.logo` makes them
all again and fails on any difference. `scan.py` needs only Python: it fails on
an icon file the script did not make and on Tauri's default icon, in the
repository (every run of the app's CI) and in the built APK and Linux package.

A picture that is not the logo and is new to the repository (an interface glyph,
a map, a test's photo) goes in `scan.py`'s `NOT_THE_LOGO`.

## Small sizes

At 32 px and below the same three shapes are drawn with no margin around the
tile, the arc's stroke a third wider (3 to 4) and the dot's radius 3 instead
of 2.5. Android's notification icon and the macOS menu bar's use the same
heavier arc and dot, without the tile.

## What is made

| Where | Files |
|---|---|
| Android launcher, round, splash, themed, the Files drive's root | `res/mipmap-anydpi-v26/`, `res/drawable/ic_logo_*.xml`, `res/values/ic_logo_tile.xml` |
| Android notifications | `res/drawable/ic_stat_logo.xml` |
| A TV's home screen: the banner, with the name | `res/drawable-xhdpi/tv_banner.png` |
| Windows: exe, taskbar, tray, Explorer's drive, installers | `app/tauri/icons/icon.ico`, `nsis-*.bmp`, `wix-*.bmp` |
| macOS: app, menu bar | `app/tauri/icons/icon.icns`, `tray-template.png` |
| Linux: launcher, tray, deb, rpm, AppImage | `app/tauri/icons/linux/hicolor/`, `app/tauri/icons/*.png` |
| The app's own header, git.commonty.org | `app/web/kit/logo-light.svg`, `logo.svg`, `favicon.svg` |
| commonty.org and its docs | `workers/site/partials/mark.html`, `static/icon.svg`, `apple-touch-icon.png`, `social.png` |
| The status page | `workers/status/static/assets/icon.svg` |
| The installer stick's boot menus | `os/installer/splash-*.png` |

## Updates

- Linux: the icon's name is the app's id, `org.commonty.app`. An older package's
  `commonty` icons would hide ours if it were named so. A new name has nothing
  cached.
- Windows: the NSIS installer tells the shell its icons changed
  (`app/tauri/nsis-hooks.nsh`).
- Android: the launcher reads an updated package's icon again by itself.
