---
title: Fill in passwords in your browser
description: Connect Bitwarden's browser extension to Commonty on your computer.
---

You use Bitwarden's own extension, pointed at Commonty on this computer. Commonty must be running.

## Set up Commonty

1. Open **Passwords** and set it up if you have not.
2. Open the menu at the top right, then **Passwords settings**. Beside **Bitwarden apps**, click **Set up**.
3. Click **Open** beside **Bitwarden apps**.
4. Under **Trusted by**, if your browser is not **Trusted**, click **Trust**.
5. Copy the address under **Server address for this device**.

## Set up the extension

1. Install the Bitwarden extension from your browser's extension store.
2. On its sign-in screen, choose a self-hosted server and paste the address.
3. Choose to log in with SSO. If it asks for an identifier, type `commonty`.
4. Commonty comes forward. Click **Allow with PIN** and type your PIN.

The extension now fills your logins. It asks again after you log it out.

## If something goes wrong

- The extension cannot connect: check Commonty is running and the address is the one shown.
- A certificate warning: go back to **Trusted by** and click **Trust**, then restart the browser.
- No **Set up** button: the Bitwarden apps are not available on this device.

## Other Bitwarden apps

The desktop app uses the same address. For the command line, click **Save certificate** and set `NODE_EXTRA_CA_CERTS` to the saved file.

To stop, **Sign out** an app, or **Remove** under **This device**.
