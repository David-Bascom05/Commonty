---
title: Commonty privacy policy
description: What Commonty can't see, what it does handle and why, the services it relies on, and your rights.
---

Applies to commonty.org, the Commonty apps and the box OS.

**Who we are.** Commonty is run by David Bascom, an individual, in Massachusetts, USA. Questions or requests: privacy@commonty.org.

**The short version.** Your files, photos, films, mail, passwords and private code are encrypted on your own devices before they go anywhere, with keys only your devices hold. Nobody else can read them: not the people whose boxes store them, not the services we run, not us.

## What we can't see

- The contents and names of your files, photos and videos.
- Which films you watch, your mail once it has arrived, your passwords, your private repositories and their builds.

## What we do handle, and why

- Your account: your username, which is public so people can find and share with you; your display name and profile photo, if you add one; and your email address, which is private unless you choose to show it. Also the list of devices on your account, and the last day you signed in. Your password never reaches us: sign-in uses OPAQUE, so we only hold a record that can't reveal it.
- Boxes, the computers that store your data, see that encrypted pieces of certain sizes belong to an account, never what's in them.
- Boxes report their health (disk space, updates, which checks pass) to our alert service, which emails their owner when something goes wrong. These reports hold nothing of what the box stores.
- Incoming email from outside Commonty passes through our mail relay unencrypted for the moment it takes to lock it. That's how email works; nothing unlocked is ever stored.
- Phone notifications go through Google's push service (Firebase Cloud Messaging) on Android. Google sees that a notification was sent to your phone; the notification's contents are encrypted so Google can't read them. If you use UnifiedPush instead, notifications go through ntfy.sh or the push server you pick, which also sees only that one was sent.
- Film details: to show posters and descriptions, your device asks TMDB (The Movie Database) about a film's title and year. TMDB sees that request come from your device's internet address, as any website would, but never your account or the rest of your library.
- Anything you make public, like a public repository, is public.

## What we never do

- No ads, no analytics and no usage tracking, ever.
- We don't sell or share data, because we don't have it.
- We never store the IP addresses of your phones and computers. Our services see them for the moment it takes to answer a request and to block abuse, then forget them. Box addresses are being removed from our services: for now they still keep a box's own internet address, because other devices need it to reach the box.

## Crash reports

Off unless you turn them on in Settings. You see each report before it's sent, and choose Send, Don't send or Always send. A report holds technical details only: the app's version, your platform, the error message with anything personal removed, and where in our code it happened. Never your files, anything you've written, or anything that identifies your device or account. Our crash service never stores or logs the sender's IP address, deletes every report within 90 days, and only our admins can read them.

## Services we rely on

- Cloudflare runs commonty.org, sign-in, the mail relay and the service that coordinates boxes. Like any network provider it keeps its own short-lived logs, under Cloudflare's privacy policy.
- GitHub hosts our source code and the app downloads.
- Google delivers Android notifications.
- ntfy.sh delivers notifications if you choose UnifiedPush on Android.
- TMDB answers film lookups.

## Deleting your account

Closing your account is coming soon; until then, write to privacy@commonty.org. When you close it, you have 90 days to change your mind or download everything. After that every piece on every box is erased for good, and nobody can bring it back. Your username stays reserved so nobody can pretend to be you later, and the signed record that it existed stays in the account log. Deleted files are kept in your history so you can undo, until you delete them for good.

## Your rights

You can see, download, correct or delete your data at any time from the app. Most of it only you can reach. Wherever you live, you get the rights the EU and UK give (GDPR). For anything the app can't do, write to privacy@commonty.org.

## Age

You need to be old enough to agree to this where you live: 13 in the US and UK, and 13 to 16 in the EU depending on the country.

## Changes

If this policy changes in a way that matters, the app tells you before the change applies. Past versions stay public.
