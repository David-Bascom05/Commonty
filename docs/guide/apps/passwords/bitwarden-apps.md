---
title: Other Bitwarden apps
description: Connect Bitwarden's desktop app or command line on Linux, and sign any of them out.
---

These run on the same computer as Commonty, and need it running and unlocked. First do the [part in Commonty](browser.md#in-commonty) for the browser extension. It is the same for all.

## The desktop app

1. In Bitwarden, choose self-hosted as the server and paste the address from Commonty.
2. Choose to log in with SSO. The identifier is `commonty`.
3. In Commonty, click **Unlock**, after your PIN if it asks for one.

## The command line

1. In Commonty, in **Bitwarden apps**, click **Save certificate**. A message says where the file is.
2. Open a terminal and type these lines, with that place and your address in them.

```
export NODE_EXTRA_CA_CERTS=/the/place/of/authority.pem
bw config server https://your-address
bw login --sso
```

Then click **Unlock** in Commonty, after your PIN if it asks for one.

## What they can do that Commonty cannot

Make an empty folder, rename or delete a folder, show a login's older passwords, and change extra fields. A change on one side shows on the other, though an app may need to sync first.

When an app wants to be sure it is you, Commonty shows a **Bitwarden verification code**. Type it into the app within five minutes.

## Sign an app out

1. In Commonty, open **Passwords settings**, then **Bitwarden apps**.
2. Under **Signed in**, click **Sign out** beside the app.

All are signed out when Passwords closes.

## Stop using them

On the same page, click **Remove** beside **Remove from this device**, and confirm. Your passwords stay in Commonty, and Passwords closes. Setting it up again gives a new address.

## If something goes wrong

- Commonty names an app you did not open: click **Cancel** or **Deny**.
- Removing fails with a note that Firefox is open: close Firefox and click **Remove** again. If you left the page meanwhile, click **Set up** once more, then **Remove**.

## Related

- [Fill in passwords in your browser](browser.md)
