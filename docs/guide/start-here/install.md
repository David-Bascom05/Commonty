---
title: Install the app
description: Install Commonty on Windows, macOS, Linux or Android, and check the download.
---

Commonty runs on Windows, macOS, Linux and Android. Installing takes a couple of minutes; your keys are made on the device the first time you open it.

## Linux

Download the AppImage from the [download page](https://commonty.org/download/), make it runnable and open it:

```
chmod +x {{appimage_name}}
./{{appimage_name}}
```

On Ubuntu or Debian you can install the `.deb` instead, which adds Commonty to your app menu:

```
sudo apt install ./{{deb_name}}
```

## Windows

Run the installer (`.exe` or `.msi`) and follow its steps. The installer isn't signed with a Microsoft certificate yet, so Windows may say it protected your PC: choose **More info**, then **Run anyway**.

## macOS

Pick the Apple silicon download for a Mac with an M-series chip, and the Intel one otherwise. Open the download (`{{macArm_name}}` for Apple silicon), then move Commonty into Applications.

The app isn't notarized by Apple yet, so the first time you open it macOS says it can't check it. Open **System Settings → Privacy & Security**, and choose **Open Anyway** next to Commonty.

## Android

Install the APK on a phone with Android 9 or later, and allow installs from your browser when asked. Once you've signed in on a computer, open **Settings → Account → Add a device** there, then open Commonty on the phone and tap **Scan a code from your computer**. [Sign in on another device](add-a-device.md) has the rest.

> **Keep your recovery key.** When the app shows it, print it or store it somewhere safe. It's the only way back in if you lose every device, and nobody, including us, can reset it.

## Updates

The app updates itself. When it says a new version is ready, click **Lock to update**. Every update is signed, and the app refuses one that isn't, or one older than what it runs.

## Check the download

For the first download, compare its fingerprint with the one on the [download page](https://commonty.org/download/):

```
sha256sum {{appimage_name}}
```

On a Mac use `shasum -a 256` with the file's name; on Windows, `Get-FileHash` in PowerShell.
